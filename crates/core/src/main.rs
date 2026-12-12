mod admin;
mod console;
mod dropped_items;
mod engine;
mod http_worker;
mod logger;
mod parallel;
mod resource_packs;
mod wasm_plugins;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::thread;
use std::time::{Duration, Instant};

use bedrust_api::API_VERSION;
use bedrust_auth::AuthMode;
use bedrust_config::ServerConfig;
use bedrust_net::UdpTransport;
use bedrust_storage::{load_vanilla_level_dat, FileChunkStore, PlayerAndWorldStore};

use crate::engine::ServerEngine;
use crate::resource_packs::ResourcePackManager;

fn print_help() {
    println!(
        "Bedrust v{} (Bedrock Edition Server)\n\
         Usage: bedrust-core [OPTIONS]\n\n\
         Options:\n\
           --offline-dev       Disable Xbox Live authentication for local dev\n\
           --world-dir <PATH>  World data directory (default: worlds/<world-name>)\n\
           --workers <N>       Parallel CPU worker threads (default: auto-detect)\n\
           --verbose           Print transport and protocol diagnostics\n\
           --check-config      Validate bedrust.conf and exit\n\
           -h, --help          Show this help message",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() {
    let boot_start = Instant::now();
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return;
    }

    let check_only = args.iter().any(|a| a == "--check-config");
    let offline_dev = args.iter().any(|a| a == "--offline-dev");
    let force_online = args.iter().any(|a| a == "--online");
    let cli_verbose = args.iter().any(|a| a == "--verbose");
    let custom_world_dir = args
        .windows(2)
        .find(|w| w[0] == "--world-dir")
        .map(|w| PathBuf::from(&w[1]));
    let custom_workers = args
        .windows(2)
        .find(|w| w[0] == "--workers")
        .and_then(|w| w[1].parse::<usize>().ok());

    // Zero-config experience: auto-create default bedrust.conf on first run
    let config = if let Ok(contents) = fs::read_to_string("bedrust.conf") {
        match ServerConfig::from_kv_str(&contents) {
            Ok(cfg) => cfg,
            Err(e) => {
                eprintln!("[bedrust-core] failed to load bedrust.conf: {}", e);
                process::exit(1);
            }
        }
    } else {
        let cfg = ServerConfig::default();
        if !check_only && !Path::new("bedrust.conf").exists() {
            let _ = fs::write("bedrust.conf", cfg.to_kv_str());
        }
        cfg
    };

    let bind_addr = match config.validate() {
        Ok(addr) => addr,
        Err(e) => {
            eprintln!("[bedrust-core] invalid server configuration: {}", e);
            process::exit(1);
        }
    };

    let auth_mode = if offline_dev {
        AuthMode::OfflineDev
    } else if force_online || config.online_mode {
        AuthMode::XboxLiveVerified
    } else {
        AuthMode::OfflineDev
    };
    let verbose = cli_verbose || config.verbose;

    if check_only {
        logger::info(&format!(
            "Configuration valid: name='{}' bind={} bedrock={} (proto {}) auth={:?}",
            config.server_name, bind_addr, config.game_version, config.protocol_version, auth_mode
        ));
        return;
    }

    let transport = match UdpTransport::bind(bind_addr) {
        Ok(t) => t,
        Err(e) => {
            logger::error(&format!("Failed to bind UDP {}: {}", bind_addr, e));
            process::exit(1);
        }
    };

    let mut engine = match ServerEngine::new(transport, config.clone(), auth_mode) {
        Ok(s) => s,
        Err(e) => {
            logger::error(&format!("Failed to initialize server engine: {}", e));
            process::exit(1);
        }
    };

    // Resolve world directory under `worlds/`:
    // 1. Explicit `--world-dir <PATH>` wins.
    // 2. Otherwise check `worlds/<world-name>`, or auto-detect a Vanilla Bedrock world
    //    folder containing `level.dat` inside `worlds/`.
    let world_dir_path: PathBuf = if let Some(custom) = custom_world_dir {
        custom
    } else {
        let worlds_root = Path::new("worlds");
        let _ = fs::create_dir_all(worlds_root);
        let named = worlds_root.join(&config.world_name);
        if named.join("level.dat").is_file() || named.join("chunks").is_dir() {
            named
        } else {
            fs::read_dir(worlds_root)
                .ok()
                .and_then(|entries| {
                    entries
                        .filter_map(|e| e.ok())
                        .map(|e| e.path())
                        .find(|p| p.is_dir() && p.join("level.dat").is_file())
                })
                .unwrap_or(named)
        }
    };
    let _ = fs::create_dir_all(&world_dir_path);
    let world_dir = world_dir_path.to_string_lossy().into_owned();

    if let Ok(Some(vanilla)) = load_vanilla_level_dat(&world_dir_path) {
        logger::info(&format!(
            "Detected Vanilla world '{}' (v{}, spawn=({},{},{}), leveldb={})",
            vanilla.level_name,
            vanilla.storage_version,
            vanilla.spawn_x,
            vanilla.spawn_y,
            vanilla.spawn_z,
            vanilla.has_leveldb_dir
        ));
    }

    if let Some(workers) = custom_workers {
        engine.set_worker_threads(workers);
    }
    if let Ok(store) = FileChunkStore::open(&world_dir_path) {
        engine.set_storage(store);
    }
    if let Ok(pstore) = PlayerAndWorldStore::open(&world_dir_path) {
        engine.set_player_store(pstore);
    }
    let packs_dir = Path::new("resource_packs");
    let _ = fs::create_dir_all(packs_dir);
    let plugins_dir = Path::new("plugins");
    let _ = fs::create_dir_all(plugins_dir);
    let packs = ResourcePackManager::load_from_dir(packs_dir);
    let pack_count = packs.len();
    engine.set_resource_packs(packs);
    engine.set_admin_store(admin::AdminStore::open(Path::new(".")));
    engine.set_verbose(verbose);

    let actual_addr = engine.local_addr().unwrap_or(bind_addr);
    let workers = engine.worker_threads();
    let transport_label = if let Some(nn_addr) = engine.nethernet_local_addr() {
        format!("NetherNet + RakNet ({})", nn_addr)
    } else {
        format!("RakNet UDP ({})", actual_addr)
    };
    let auth_label = match auth_mode {
        AuthMode::OfflineDev => "OfflineDev (local)",
        AuthMode::XboxLiveVerified => "Xbox Live Verified",
    };
    logger::print_startup_banner(&logger::StartupSummary {
        version: env!("CARGO_PKG_VERSION"),
        game_version: &config.game_version,
        protocol_version: config.protocol_version,
        transport_label: &transport_label,
        world_dir: &world_dir,
        pack_count,
        worker_threads: workers,
        auth_label,
        api_version: API_VERSION,
        boot_ms: boot_start.elapsed().as_millis(),
    });

    let wasm_bridge = engine.wasm_host_bridge();
    let _loaded_wasm = wasm_plugins::load_from_dir(plugins_dir, engine.plugins_mut(), wasm_bridge);
    engine.sync_wasm_snapshot();

    if auth_mode == AuthMode::XboxLiveVerified {
        thread::spawn(move || {
            let keys = bedrust_auth::oidc::get_mojang_jwks(false);
            if keys.is_empty() {
                logger::warn("Could not fetch Mojang OIDC keys (check internet access to authorization.franchise.minecraft-services.net).");
            } else if verbose {
                logger::debug(
                    "auth",
                    &format!(
                        "Loaded {} Mojang OIDC key(s) for Xbox Live auth.",
                        keys.len()
                    ),
                );
            }
        });
    }

    let console_rx = console::spawn_console_reader();

    loop {
        while let Ok(cmd) = console_rx.try_recv() {
            if engine.execute_console_command(&cmd) {
                return;
            }
        }
        match engine.tick_once() {
            Ok(true) => {}
            Ok(false) => thread::sleep(Duration::from_micros(500)),
            Err(e) => logger::error(&format!("Engine tick error: {}", e)),
        }
    }
}
