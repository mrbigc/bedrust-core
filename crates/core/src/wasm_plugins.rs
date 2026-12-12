//! Sandboxed WebAssembly (`.wasm`) plugin loader for Bedrust.
//!
//! Scans `plugins/*.wasm` on startup and runs each plugin inside a fuel-metered
//! `wasmi` sandbox (pure safe Rust). A plugin's data folder (`plugins/<name>/`)
//! is created lazily only when the plugin actually writes a config or data file.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bedrust_api::player::GameMode;
use bedrust_api::{ActionQueue, CustomContentRegistry, PluginAction};
use bedrust_plugin::{EventOutcome, Plugin, PluginManager, ServerLifecycleEvent};
use wasmi::{Caller, Config, Engine, Instance, Linker, Module, Store};

use crate::logger;

const MAX_WASM_PLUGINS: usize = 64;
const MAX_WASM_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_GUEST_STR_LEN: usize = 64 * 1024;
const FUEL_PER_CALL: u64 = 1_000_000;

/// Read-only snapshot of live server/player state exposed to `.wasm` plugins.
#[derive(Debug, Clone, Default)]
pub struct WasmPlayerSnapshot {
    pub pos: [f32; 3],
    pub health: f32,
    pub hunger: u8,
    pub gamemode: i32,
    pub is_op: bool,
    pub world_name: String,
    pub tags: BTreeMap<String, String>,
}

#[derive(Debug, Default)]
pub struct WasmServerSnapshot {
    pub world_time: i32,
    pub tick_count: u64,
    pub players: HashMap<String, WasmPlayerSnapshot>,
    pub loaded_plugins: Vec<String>,
    pub worlds: Vec<String>,
}

/// Shared host bridge passed from `ServerEngine` to all loaded `.wasm` plugins.
#[derive(Clone)]
pub struct WasmHostBridge {
    pub actions: Arc<Mutex<ActionQueue>>,
    pub actions_pending: Arc<AtomicBool>,
    pub snapshot: Arc<Mutex<WasmServerSnapshot>>,
    pub registry: Arc<Mutex<CustomContentRegistry>>,
    pub next_entity_id: Arc<AtomicU64>,
    pub next_http_id: Arc<AtomicU32>,
}

impl WasmHostBridge {
    #[inline]
    fn enqueue(&self, action: PluginAction) {
        if let Ok(mut q) = self.actions.lock() {
            if q.push(action) {
                self.actions_pending.store(true, Ordering::Release);
            }
        }
    }
}

struct WasmHostState {
    plugin_name: String,
    plugin_version: String,
    data_dir: PathBuf,
    bridge: WasmHostBridge,
}

/// Pre-computed bitmask of exported Wasm hooks so missing hooks cost 1 branch and 0 lookups.
#[derive(Clone, Copy, Default)]
struct WasmHookMask(u16);

impl WasmHookMask {
    const JOIN: u16 = 1 << 0;
    const QUIT: u16 = 1 << 1;
    const CHAT: u16 = 1 << 2;
    const BLOCK_BREAK: u16 = 1 << 3;
    const BLOCK_PLACE: u16 = 1 << 4;
    const ATTACK: u16 = 1 << 5;
    const DEATH: u16 = 1 << 6;
    const RESPAWN: u16 = 1 << 7;
    const FORM_RESPONSE: u16 = 1 << 8;
    const COMMAND: u16 = 1 << 9;
    const RAW_PACKET: u16 = 1 << 10;
    const TICK: u16 = 1 << 11;
    const HTTP_RESPONSE: u16 = 1 << 12;

    #[inline]
    fn has(self, flag: u16) -> bool {
        (self.0 & flag) != 0
    }
}

/// A compiled `.wasm` plugin running inside a fuel-metered `wasmi` sandbox.
pub struct WasmPlugin {
    name: String,
    hooks: WasmHookMask,
    store: Store<WasmHostState>,
    instance: Instance,
}

impl WasmPlugin {
    /// Loads a single `.wasm` file and binds its lazy `plugins/<name>/` data directory.
    pub fn load(
        wasm_path: &Path,
        plugins_dir: &Path,
        bridge: WasmHostBridge,
    ) -> Result<Self, String> {
        let name = wasm_path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("unnamed")
            .to_string();
        Self::load_with_name(wasm_path, &name, plugins_dir, bridge)
    }

    /// Loads a `.wasm` binary under an explicit plugin `name`.
    pub fn load_with_name(
        wasm_path: &Path,
        plugin_name: &str,
        plugins_dir: &Path,
        bridge: WasmHostBridge,
    ) -> Result<Self, String> {
        let meta = fs::metadata(wasm_path)
            .map_err(|e| format!("cannot stat '{}': {}", wasm_path.display(), e))?;
        if meta.len() > MAX_WASM_FILE_BYTES {
            return Err(format!(
                "'{}' exceeds max size of {} MiB",
                wasm_path.display(),
                MAX_WASM_FILE_BYTES / (1024 * 1024)
            ));
        }

        let bytes = fs::read(wasm_path)
            .map_err(|e| format!("cannot read '{}': {}", wasm_path.display(), e))?;
        let name = plugin_name.to_string();

        let data_dir = plugins_dir.join(&name);

        let mut cfg = Config::default();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg);
        let module = Module::new(&engine, &bytes)
            .map_err(|e| format!("invalid wasm module '{}': {}", name, e))?;

        let host_state = WasmHostState {
            plugin_name: name.clone(),
            plugin_version: String::new(),
            data_dir,
            bridge,
        };
        let mut store = Store::new(&engine, host_state);
        store
            .set_fuel(FUEL_PER_CALL)
            .map_err(|e| format!("fuel init error: {}", e))?;

        let mut linker = Linker::<WasmHostState>::new(&engine);
        register_host_functions(&mut linker)?;

        let pre = linker
            .instantiate(&mut store, &module)
            .map_err(|e| format!("instantiate failed for '{}': {}", name, e))?;
        let instance = pre
            .start(&mut store)
            .map_err(|e| format!("start failed for '{}': {}", name, e))?;

        let mut mask = 0u16;
        if instance.get_export(&store, "bedrust_on_join").is_some() {
            mask |= WasmHookMask::JOIN;
        }
        if instance.get_export(&store, "bedrust_on_quit").is_some() {
            mask |= WasmHookMask::QUIT;
        }
        if instance.get_export(&store, "bedrust_on_chat").is_some() {
            mask |= WasmHookMask::CHAT;
        }
        if instance
            .get_export(&store, "bedrust_on_block_break")
            .is_some()
        {
            mask |= WasmHookMask::BLOCK_BREAK;
        }
        if instance
            .get_export(&store, "bedrust_on_block_place")
            .is_some()
        {
            mask |= WasmHookMask::BLOCK_PLACE;
        }
        if instance.get_export(&store, "bedrust_on_attack").is_some() {
            mask |= WasmHookMask::ATTACK;
        }
        if instance.get_export(&store, "bedrust_on_death").is_some() {
            mask |= WasmHookMask::DEATH;
        }
        if instance.get_export(&store, "bedrust_on_respawn").is_some() {
            mask |= WasmHookMask::RESPAWN;
        }
        if instance
            .get_export(&store, "bedrust_on_form_response")
            .is_some()
        {
            mask |= WasmHookMask::FORM_RESPONSE;
        }
        if instance.get_export(&store, "bedrust_on_command").is_some() {
            mask |= WasmHookMask::COMMAND;
        }
        if instance
            .get_export(&store, "bedrust_on_raw_packet")
            .is_some()
        {
            mask |= WasmHookMask::RAW_PACKET;
        }
        if instance
            .get_export(&store, "bedrust_on_http_response")
            .is_some()
        {
            mask |= WasmHookMask::HTTP_RESPONSE;
        }
        if instance.get_export(&store, "bedrust_on_tick").is_some() {
            mask |= WasmHookMask::TICK;
        }

        Ok(Self {
            name,
            hooks: WasmHookMask(mask),
            store,
            instance,
        })
    }

    fn reset_fuel(&mut self) {
        let _ = self.store.set_fuel(FUEL_PER_CALL);
    }

    fn alloc_guest_bytes(&mut self, data: &[u8]) -> Option<(i32, i32)> {
        if data.len() > MAX_GUEST_STR_LEN {
            return None;
        }
        let alloc = self
            .instance
            .get_typed_func::<i32, i32>(&self.store, "bedrust_alloc")
            .ok()?;
        let len = data.len() as i32;
        let ptr = alloc.call(&mut self.store, len).ok()?;
        if ptr < 0 {
            return None;
        }
        let mem = self.instance.get_memory(&self.store, "memory")?;
        mem.write(&mut self.store, ptr as usize, data).ok()?;
        Some((ptr, len))
    }

    fn dealloc_guest_bytes(&mut self, ptr: i32, len: i32) {
        if ptr <= 0 || len <= 0 {
            return;
        }
        if let Ok(dealloc) = self
            .instance
            .get_typed_func::<(i32, i32), ()>(&self.store, "bedrust_dealloc")
        {
            let _ = dealloc.call(&mut self.store, (ptr, len));
        }
    }

    fn call_void_str(&mut self, export: &str, text: &str) {
        let Ok(func) = self
            .instance
            .get_typed_func::<(i32, i32), ()>(&self.store, export)
        else {
            return;
        };
        self.reset_fuel();
        if let Some((ptr, len)) = self.alloc_guest_bytes(text.as_bytes()) {
            if let Err(e) = func.call(&mut self.store, (ptr, len)) {
                logger::warn(&format!("Plugin '{}' {} error: {}", self.name, export, e));
            }
            self.dealloc_guest_bytes(ptr, len);
        }
    }

    fn call_cancellable_two_strs(&mut self, export: &str, a: &str, b: &str) -> EventOutcome {
        let Ok(func) = self
            .instance
            .get_typed_func::<(i32, i32, i32, i32), i32>(&self.store, export)
        else {
            return EventOutcome::Allow;
        };
        self.reset_fuel();
        let Some((a_ptr, a_len)) = self.alloc_guest_bytes(a.as_bytes()) else {
            return EventOutcome::Allow;
        };
        let Some((b_ptr, b_len)) = self.alloc_guest_bytes(b.as_bytes()) else {
            self.dealloc_guest_bytes(a_ptr, a_len);
            return EventOutcome::Allow;
        };
        let res = func.call(&mut self.store, (a_ptr, a_len, b_ptr, b_len));
        self.dealloc_guest_bytes(b_ptr, b_len);
        self.dealloc_guest_bytes(a_ptr, a_len);
        match res {
            Ok(1) => EventOutcome::Cancel,
            Ok(_) => EventOutcome::Allow,
            Err(e) => {
                logger::warn(&format!("Plugin '{}' {} error: {}", self.name, export, e));
                EventOutcome::Allow
            }
        }
    }

    fn call_cancellable_block(
        &mut self,
        export: &str,
        player: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> EventOutcome {
        let Ok(func) = self
            .instance
            .get_typed_func::<(i32, i32, i32, i32, i32), i32>(&self.store, export)
        else {
            return EventOutcome::Allow;
        };
        self.reset_fuel();
        let Some((p_ptr, p_len)) = self.alloc_guest_bytes(player.as_bytes()) else {
            return EventOutcome::Allow;
        };
        let res = func.call(&mut self.store, (p_ptr, p_len, x, y, z));
        self.dealloc_guest_bytes(p_ptr, p_len);
        match res {
            Ok(1) => EventOutcome::Cancel,
            Ok(_) => EventOutcome::Allow,
            Err(e) => {
                logger::warn(&format!("Plugin '{}' {} error: {}", self.name, export, e));
                EventOutcome::Allow
            }
        }
    }
}

impl Plugin for WasmPlugin {
    fn name(&self) -> &str {
        &self.name
    }

    fn version(&self) -> &str {
        &self.store.data().plugin_version
    }

    fn on_enable(&mut self) {
        if let Ok(func) = self
            .instance
            .get_typed_func::<(), ()>(&self.store, "bedrust_on_enable")
        {
            self.reset_fuel();
            if let Err(e) = func.call(&mut self.store, ()) {
                logger::warn(&format!("Plugin '{}' on_enable error: {}", self.name, e));
            }
        }
    }

    fn on_disable(&mut self) {
        if let Ok(func) = self
            .instance
            .get_typed_func::<(), ()>(&self.store, "bedrust_on_disable")
        {
            self.reset_fuel();
            let _ = func.call(&mut self.store, ());
        }
    }

    fn on_tick(&mut self, tick: u64) {
        if !self.hooks.has(WasmHookMask::TICK) {
            return;
        }
        if let Ok(func) = self
            .instance
            .get_typed_func::<i64, ()>(&self.store, "bedrust_on_tick")
        {
            self.reset_fuel();
            if let Err(e) = func.call(&mut self.store, tick as i64) {
                logger::warn(&format!("Plugin '{}' on_tick error: {}", self.name, e));
            }
        }
    }

    fn on_event(&mut self, event: &ServerLifecycleEvent) -> EventOutcome {
        match event {
            ServerLifecycleEvent::PlayerJoin { player_name } => {
                if self.hooks.has(WasmHookMask::JOIN) {
                    self.call_void_str("bedrust_on_join", player_name);
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerQuit { player_name } => {
                if self.hooks.has(WasmHookMask::QUIT) {
                    self.call_void_str("bedrust_on_quit", player_name);
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerChat {
                player_name,
                message,
            } => {
                if !self.hooks.has(WasmHookMask::CHAT) {
                    return EventOutcome::Allow;
                }
                self.call_cancellable_two_strs("bedrust_on_chat", player_name, message)
            }
            ServerLifecycleEvent::BlockBreak {
                player_name,
                x,
                y,
                z,
            } => {
                if !self.hooks.has(WasmHookMask::BLOCK_BREAK) {
                    return EventOutcome::Allow;
                }
                self.call_cancellable_block("bedrust_on_block_break", player_name, *x, *y, *z)
            }
            ServerLifecycleEvent::BlockPlace {
                player_name,
                x,
                y,
                z,
            } => {
                if !self.hooks.has(WasmHookMask::BLOCK_PLACE) {
                    return EventOutcome::Allow;
                }
                self.call_cancellable_block("bedrust_on_block_place", player_name, *x, *y, *z)
            }
            ServerLifecycleEvent::PlayerAttack {
                attacker_name,
                target_name,
                damage_tenths,
            } => {
                if !self.hooks.has(WasmHookMask::ATTACK) {
                    return EventOutcome::Allow;
                }
                let Ok(func) = self
                    .instance
                    .get_typed_func::<(i32, i32, i32, i32, i32), i32>(
                        &self.store,
                        "bedrust_on_attack",
                    )
                else {
                    return EventOutcome::Allow;
                };
                self.reset_fuel();
                let Some((a_ptr, a_len)) = self.alloc_guest_bytes(attacker_name.as_bytes()) else {
                    return EventOutcome::Allow;
                };
                let Some((t_ptr, t_len)) = self.alloc_guest_bytes(target_name.as_bytes()) else {
                    return EventOutcome::Allow;
                };
                match func.call(
                    &mut self.store,
                    (a_ptr, a_len, t_ptr, t_len, *damage_tenths as i32),
                ) {
                    Ok(1) => EventOutcome::Cancel,
                    Ok(_) => EventOutcome::Allow,
                    Err(e) => {
                        logger::warn(&format!("Plugin '{}' on_attack error: {}", self.name, e));
                        EventOutcome::Allow
                    }
                }
            }
            ServerLifecycleEvent::PlayerDeath {
                player_name,
                killer_name,
            } => {
                if !self.hooks.has(WasmHookMask::DEATH) {
                    return EventOutcome::Allow;
                }
                if let Ok(func) = self
                    .instance
                    .get_typed_func::<(i32, i32, i32, i32), ()>(&self.store, "bedrust_on_death")
                {
                    self.reset_fuel();
                    if let Some((v_ptr, v_len)) = self.alloc_guest_bytes(player_name.as_bytes()) {
                        let k = killer_name.as_deref().unwrap_or("");
                        let (k_ptr, k_len) = if k.is_empty() {
                            (0, 0)
                        } else {
                            self.alloc_guest_bytes(k.as_bytes()).unwrap_or((0, 0))
                        };
                        let _ = func.call(&mut self.store, (v_ptr, v_len, k_ptr, k_len));
                    }
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::PlayerRespawn { player_name } => {
                if self.hooks.has(WasmHookMask::RESPAWN) {
                    self.call_void_str("bedrust_on_respawn", player_name);
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::CommandExecuted {
                player_name,
                command,
            } => {
                if !self.hooks.has(WasmHookMask::COMMAND) {
                    return EventOutcome::Allow;
                }
                self.call_cancellable_two_strs("bedrust_on_command", player_name, command)
            }
            ServerLifecycleEvent::FormResponse {
                player_name,
                form_id,
                response_json,
            } => {
                if !self.hooks.has(WasmHookMask::FORM_RESPONSE) {
                    return EventOutcome::Allow;
                }
                if let Ok(func) = self
                    .instance
                    .get_typed_func::<(i32, i32, i32, i32, i32), ()>(
                        &self.store,
                        "bedrust_on_form_response",
                    )
                {
                    self.reset_fuel();
                    if let Some((p_ptr, p_len)) = self.alloc_guest_bytes(player_name.as_bytes()) {
                        let json_str = response_json.as_deref().unwrap_or("");
                        let (j_ptr, j_len) = if json_str.is_empty() {
                            (0, 0)
                        } else {
                            self.alloc_guest_bytes(json_str.as_bytes())
                                .unwrap_or((0, 0))
                        };
                        if let Err(e) = func.call(
                            &mut self.store,
                            (p_ptr, p_len, *form_id as i32, j_ptr, j_len),
                        ) {
                            logger::warn(&format!(
                                "Plugin '{}' on_form_response error: {}",
                                self.name, e
                            ));
                        }
                    }
                }
                EventOutcome::Allow
            }
            ServerLifecycleEvent::RawPacketReceived {
                player_name,
                packet_id,
                payload,
            } => {
                if !self.hooks.has(WasmHookMask::RAW_PACKET) {
                    return EventOutcome::Allow;
                }
                let Ok(func) = self
                    .instance
                    .get_typed_func::<(i32, i32, i32, i32, i32), i32>(
                        &self.store,
                        "bedrust_on_raw_packet",
                    )
                else {
                    return EventOutcome::Allow;
                };
                self.reset_fuel();
                let Some((p_ptr, p_len)) = self.alloc_guest_bytes(player_name.as_bytes()) else {
                    return EventOutcome::Allow;
                };
                let (b_ptr, b_len) = if payload.is_empty() {
                    (0, 0)
                } else {
                    match self.alloc_guest_bytes(payload) {
                        Some(pair) => pair,
                        None => return EventOutcome::Allow,
                    }
                };
                match func.call(
                    &mut self.store,
                    (p_ptr, p_len, *packet_id as i32, b_ptr, b_len),
                ) {
                    Ok(1) => EventOutcome::Cancel,
                    _ => EventOutcome::Allow,
                }
            }
            ServerLifecycleEvent::HttpResponse {
                plugin_name,
                request_id,
                status,
                body,
            } => {
                if !self.hooks.has(WasmHookMask::HTTP_RESPONSE) || self.name != *plugin_name {
                    return EventOutcome::Allow;
                }
                if let Ok(func) = self.instance.get_typed_func::<(i32, i32, i32, i32), ()>(
                    &self.store,
                    "bedrust_on_http_response",
                ) {
                    self.reset_fuel();
                    let (b_ptr, b_len) = if body.is_empty() {
                        (0, 0)
                    } else {
                        self.alloc_guest_bytes(body.as_bytes()).unwrap_or((0, 0))
                    };
                    if let Err(e) = func.call(
                        &mut self.store,
                        (*request_id as i32, *status as i32, b_ptr, b_len),
                    ) {
                        logger::warn(&format!(
                            "Plugin '{}' on_http_response error: {}",
                            self.name, e
                        ));
                    }
                    self.dealloc_guest_bytes(b_ptr, b_len);
                }
                EventOutcome::Allow
            }
            _ => EventOutcome::Allow,
        }
    }
}

fn read_guest_str(caller: &mut Caller<'_, WasmHostState>, ptr: i32, len: i32) -> Option<String> {
    if ptr < 0 || len < 0 || (len as usize) > MAX_GUEST_STR_LEN {
        return None;
    }
    let mem = caller.get_export("memory")?.into_memory()?;
    let mut buf = vec![0u8; len as usize];
    mem.read(&*caller, ptr as usize, &mut buf).ok()?;
    String::from_utf8(buf).ok()
}

/// Resolves a relative file path strictly inside `data_dir`, rejecting any path traversal.
fn safe_data_path(data_dir: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        return None;
    }
    Some(data_dir.join(clean))
}

fn ensure_file_helper(path: &Path, content: &str) -> i32 {
    if path.is_file() {
        return 1;
    }
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return 0;
        }
    }
    if fs::write(path, content).is_ok() {
        1
    } else {
        0
    }
}

fn read_file_into_guest(
    caller: &mut Caller<'_, WasmHostState>,
    path: &Path,
    out_ptr: i32,
    out_cap: i32,
) -> i32 {
    if out_ptr < 0 || out_cap <= 0 {
        return -1;
    }
    let Ok(bytes) = fs::read(path) else {
        return -1;
    };
    let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
    let slice = &bytes[..bytes.len().min(cap)];
    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
        return -1;
    };
    if mem.write(&mut *caller, out_ptr as usize, slice).is_ok() {
        slice.len() as i32
    } else {
        -1
    }
}

fn write_file_helper(path: &Path, content: &str) -> i32 {
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return 0;
        }
    }
    if fs::write(path, content).is_ok() {
        1
    } else {
        0
    }
}

fn register_host_functions(linker: &mut Linker<WasmHostState>) -> Result<(), String> {
    linker
        .func_wrap(
            "bedrust",
            "set_version",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if let Some(ver) = read_guest_str(&mut caller, ptr, len) {
                    let trimmed = ver.trim();
                    if !trimmed.is_empty() && trimmed.len() <= 32 {
                        caller.data_mut().plugin_version = trimmed.to_string();
                    }
                }
            },
        )
        .map_err(|e| format!("host set_version bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "log_info",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if let Some(msg) = read_guest_str(&mut caller, ptr, len) {
                    let pname = caller.data().plugin_name.clone();
                    logger::info(&format!("[{}] {}", pname, msg));
                }
            },
        )
        .map_err(|e| format!("host log_info bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "log_warn",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if let Some(msg) = read_guest_str(&mut caller, ptr, len) {
                    let pname = caller.data().plugin_name.clone();
                    logger::warn(&format!("[{}] {}", pname, msg));
                }
            },
        )
        .map_err(|e| format!("host log_warn bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "log_error",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if let Some(msg) = read_guest_str(&mut caller, ptr, len) {
                    let pname = caller.data().plugin_name.clone();
                    logger::error(&format!("[{}] {}", pname, msg));
                }
            },
        )
        .map_err(|e| format!("host log_error bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "broadcast",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| {
                if let Some(message) = read_guest_str(&mut caller, ptr, len) {
                    caller
                        .data()
                        .bridge
                        .enqueue(PluginAction::Broadcast { message });
                }
            },
        )
        .map_err(|e| format!("host broadcast bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_message",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             m_ptr: i32,
             m_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(message) = read_guest_str(&mut caller, m_ptr, m_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SendMessage {
                    player_name,
                    message,
                });
            },
        )
        .map_err(|e| format!("host send_message bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_title",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             t_ptr: i32,
             t_len: i32,
             s_ptr: i32,
             s_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(title) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return;
                };
                let subtitle = if s_len > 0 {
                    read_guest_str(&mut caller, s_ptr, s_len)
                } else {
                    None
                };
                caller.data().bridge.enqueue(PluginAction::SendTitle {
                    player_name,
                    title,
                    subtitle,
                });
            },
        )
        .map_err(|e| format!("host send_title bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_actionbar",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             t_ptr: i32,
             t_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(text) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::SendActionBar { player_name, text });
            },
        )
        .map_err(|e| format!("host send_actionbar bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_form",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             form_id: i32,
             j_ptr: i32,
             j_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(form_json) = read_guest_str(&mut caller, j_ptr, j_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SendForm {
                    player_name,
                    form_id: form_id as u32,
                    form_json,
                });
            },
        )
        .map_err(|e| format!("host send_form bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_scoreboard",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             o_ptr: i32,
             o_len: i32,
             d_ptr: i32,
             d_len: i32,
             l_ptr: i32,
             l_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(objective) = read_guest_str(&mut caller, o_ptr, o_len) else {
                    return;
                };
                let Some(display_name) = read_guest_str(&mut caller, d_ptr, d_len) else {
                    return;
                };
                let lines_raw = read_guest_str(&mut caller, l_ptr, l_len).unwrap_or_default();
                let lines: Vec<String> =
                    lines_raw.lines().take(15).map(|s| s.to_string()).collect();
                caller.data().bridge.enqueue(PluginAction::SendScoreboard {
                    player_name,
                    objective,
                    display_name,
                    lines,
                });
            },
        )
        .map_err(|e| format!("host send_scoreboard bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "clear_scoreboard",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             o_ptr: i32,
             o_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(objective) = read_guest_str(&mut caller, o_ptr, o_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::ClearScoreboard {
                    player_name,
                    objective,
                });
            },
        )
        .map_err(|e| format!("host clear_scoreboard bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_bossbar",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             t_ptr: i32,
             t_len: i32,
             health_pct: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(title) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SendBossBar {
                    player_name,
                    title,
                    health_percentage: health_pct.clamp(0.0, 1.0),
                });
            },
        )
        .map_err(|e| format!("host send_bossbar bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "teleport",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             x: f32,
             y: f32,
             z: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return;
                }
                caller.data().bridge.enqueue(PluginAction::Teleport {
                    player_name,
                    x,
                    y,
                    z,
                });
            },
        )
        .map_err(|e| format!("host teleport bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_block",
            |caller: Caller<'_, WasmHostState>, x: i32, y: i32, z: i32, block_id: i32| {
                if block_id < 0 {
                    return;
                }
                caller.data().bridge.enqueue(PluginAction::SetBlock {
                    x,
                    y,
                    z,
                    block_id: block_id as u32,
                });
            },
        )
        .map_err(|e| format!("host set_block bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_weather",
            |caller: Caller<'_, WasmHostState>, kind: i32| {
                let weather = match kind {
                    1 => bedrust_world::WeatherKind::Rain,
                    2 => bedrust_world::WeatherKind::Thunder,
                    _ => bedrust_world::WeatherKind::Clear,
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::SetWeather { weather });
            },
        )
        .map_err(|e| format!("host set_weather bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "add_effect",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             effect_id: i32,
             amplifier: i32,
             duration_ticks: i32,
             particles: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::AddEffect {
                    player_name,
                    effect_id,
                    amplifier,
                    duration_ticks,
                    particles: particles != 0,
                });
            },
        )
        .map_err(|e| format!("host add_effect bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "damage_player",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32, amount: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if amount > 0.0 && amount.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::DamagePlayer {
                        player_name,
                        amount,
                    });
                }
            },
        )
        .map_err(|e| format!("host damage_player bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "kick_player",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             r_ptr: i32,
             r_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let reason = read_guest_str(&mut caller, r_ptr, r_len)
                    .unwrap_or_else(|| "Kicked by plugin".to_string());
                caller.data().bridge.enqueue(PluginAction::Kick {
                    player_name,
                    reason,
                });
            },
        )
        .map_err(|e| format!("host kick_player bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_gamemode",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32, mode: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let gamemode = match mode {
                    1 => GameMode::Creative,
                    2 => GameMode::Adventure,
                    6 => GameMode::Spectator,
                    _ => GameMode::Survival,
                };
                caller.data().bridge.enqueue(PluginAction::SetGameMode {
                    player_name,
                    gamemode,
                });
            },
        )
        .map_err(|e| format!("host set_gamemode bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_health",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32, health: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if health.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::SetHealth {
                        player_name,
                        health,
                    });
                }
            },
        )
        .map_err(|e| format!("host set_health bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_hunger",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32, hunger: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SetHunger {
                    player_name,
                    hunger: hunger.clamp(0, 20) as u8,
                });
            },
        )
        .map_err(|e| format!("host set_hunger bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_time",
            |caller: Caller<'_, WasmHostState>, time: i32| {
                caller.data().bridge.enqueue(PluginAction::SetTime { time });
            },
        )
        .map_err(|e| format!("host set_time bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "give_item",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             item_id: i32,
             count: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if item_id > 0 && count > 0 {
                    caller.data().bridge.enqueue(PluginAction::GiveItem {
                        player_name,
                        item_id: item_id as u32,
                        count: count.min(64) as u8,
                    });
                }
            },
        )
        .map_err(|e| format!("host give_item bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "clear_inventory",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::ClearInventory { player_name });
            },
        )
        .map_err(|e| format!("host clear_inventory bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "send_raw_packet",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             packet_id: i32,
             b_ptr: i32,
             b_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if packet_id < 0 || b_ptr < 0 || b_len < 0 || (b_len as usize) > MAX_GUEST_STR_LEN {
                    return;
                }
                let mut payload = vec![0u8; b_len as usize];
                if b_len > 0 {
                    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
                    else {
                        return;
                    };
                    if mem.read(&caller, b_ptr as usize, &mut payload).is_err() {
                        return;
                    }
                }
                caller.data().bridge.enqueue(PluginAction::SendRawPacket {
                    player_name,
                    packet_id: packet_id as u16,
                    payload,
                });
            },
        )
        .map_err(|e| format!("host send_raw_packet bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "broadcast_raw_packet",
            |caller: Caller<'_, WasmHostState>, packet_id: i32, b_ptr: i32, b_len: i32| {
                if packet_id < 0 || b_ptr < 0 || b_len < 0 || (b_len as usize) > MAX_GUEST_STR_LEN {
                    return;
                }
                let mut payload = vec![0u8; b_len as usize];
                if b_len > 0 {
                    let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory())
                    else {
                        return;
                    };
                    if mem.read(&caller, b_ptr as usize, &mut payload).is_err() {
                        return;
                    }
                }
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::BroadcastRawPacket {
                        packet_id: packet_id as u16,
                        payload,
                    });
            },
        )
        .map_err(|e| format!("host broadcast_raw_packet bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_pos",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             out_xyz_ptr: i32|
             -> i32 {
                if out_xyz_ptr < 0 {
                    return 0;
                }
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return 0;
                };
                let pos = caller.data().bridge.snapshot.lock().ok().and_then(|s| {
                    s.players
                        .get(&player_name.to_ascii_lowercase())
                        .map(|p| p.pos)
                });
                let Some([x, y, z]) = pos else {
                    return 0;
                };
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return 0;
                };
                let mut bytes = [0u8; 12];
                bytes[0..4].copy_from_slice(&x.to_le_bytes());
                bytes[4..8].copy_from_slice(&y.to_le_bytes());
                bytes[8..12].copy_from_slice(&z.to_le_bytes());
                if mem.write(&mut caller, out_xyz_ptr as usize, &bytes).is_ok() {
                    1
                } else {
                    0
                }
            },
        )
        .map_err(|e| format!("host get_player_pos bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_health",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32| -> f32 {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return -1.0;
                };
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .ok()
                    .and_then(|s| {
                        s.players
                            .get(&player_name.to_ascii_lowercase())
                            .map(|p| p.health)
                    })
                    .unwrap_or(-1.0)
            },
        )
        .map_err(|e| format!("host get_player_health bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "is_player_op",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32| -> i32 {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return 0;
                };
                let is_op = caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .ok()
                    .and_then(|s| {
                        s.players
                            .get(&player_name.to_ascii_lowercase())
                            .map(|p| p.is_op)
                    })
                    .unwrap_or(false);
                i32::from(is_op)
            },
        )
        .map_err(|e| format!("host is_player_op bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_online_count",
            |caller: Caller<'_, WasmHostState>| -> i32 {
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| s.players.len() as i32)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| format!("host get_online_count bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_world_time",
            |caller: Caller<'_, WasmHostState>| -> i32 {
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| s.world_time)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| format!("host get_world_time bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_tick",
            |caller: Caller<'_, WasmHostState>| -> i64 {
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| s.tick_count as i64)
                    .unwrap_or(0)
            },
        )
        .map_err(|e| format!("host get_tick bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "register_block",
            |mut caller: Caller<'_, WasmHostState>,
             id_ptr: i32,
             id_len: i32,
             hardness: f32,
             solid: i32|
             -> i32 {
                let Some(identifier) = read_guest_str(&mut caller, id_ptr, id_len) else {
                    return -1;
                };
                caller
                    .data()
                    .bridge
                    .registry
                    .lock()
                    .ok()
                    .and_then(|mut r| r.register_block(identifier, hardness, solid != 0))
                    .map(|id| id as i32)
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| format!("host register_block bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "register_item",
            |mut caller: Caller<'_, WasmHostState>,
             id_ptr: i32,
             id_len: i32,
             name_ptr: i32,
             name_len: i32,
             max_stack: i32|
             -> i32 {
                let Some(identifier) = read_guest_str(&mut caller, id_ptr, id_len) else {
                    return -1;
                };
                let display_name =
                    read_guest_str(&mut caller, name_ptr, name_len).unwrap_or_default();
                caller
                    .data()
                    .bridge
                    .registry
                    .lock()
                    .ok()
                    .and_then(|mut r| {
                        r.register_item(identifier, display_name, max_stack.clamp(1, 64) as u8)
                    })
                    .map(|id| id as i32)
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| format!("host register_item bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "register_command",
            |mut caller: Caller<'_, WasmHostState>,
             n_ptr: i32,
             n_len: i32,
             d_ptr: i32,
             d_len: i32,
             p_ptr: i32,
             p_len: i32|
             -> i32 {
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return 0;
                };
                let description = read_guest_str(&mut caller, d_ptr, d_len).unwrap_or_default();
                let permission = read_guest_str(&mut caller, p_ptr, p_len).unwrap_or_default();
                let owner = caller.data().plugin_name.clone();
                let ok = caller
                    .data()
                    .bridge
                    .registry
                    .lock()
                    .map(|mut r| r.register_command_owned(owner, name, description, permission))
                    .unwrap_or(false);
                i32::from(ok)
            },
        )
        .map_err(|e| format!("host register_command bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "register_command_subcommands",
            |mut caller: Caller<'_, WasmHostState>,
             n_ptr: i32,
             n_len: i32,
             s_ptr: i32,
             s_len: i32|
             -> i32 {
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return 0;
                };
                let Some(csv) = read_guest_str(&mut caller, s_ptr, s_len) else {
                    return 0;
                };
                let subs: Vec<String> = csv.split(',').map(|s| s.trim().to_string()).collect();
                let ok = caller
                    .data()
                    .bridge
                    .registry
                    .lock()
                    .map(|mut r| r.set_command_subcommands(&name, subs))
                    .unwrap_or(false);
                i32::from(ok)
            },
        )
        .map_err(|e| format!("host register_command_subcommands bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "register_command_targets",
            |mut caller: Caller<'_, WasmHostState>,
             n_ptr: i32,
             n_len: i32,
             t_ptr: i32,
             t_len: i32|
             -> i32 {
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return 0;
                };
                let Some(csv) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return 0;
                };
                let targets: Vec<String> = csv.split(',').map(|s| s.trim().to_string()).collect();
                let ok = caller
                    .data()
                    .bridge
                    .registry
                    .lock()
                    .map(|mut r| r.set_command_targets(&name, targets))
                    .unwrap_or(false);
                i32::from(ok)
            },
        )
        .map_err(|e| format!("host register_command_targets bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "play_sound",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             s_ptr: i32,
             s_len: i32,
             x: f32,
             y: f32,
             z: f32,
             volume: f32,
             pitch: f32| {
                let player_name = if p_len > 0 {
                    read_guest_str(&mut caller, p_ptr, p_len)
                } else {
                    None
                };
                let Some(sound) = read_guest_str(&mut caller, s_ptr, s_len) else {
                    return;
                };
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::PlaySound {
                        player_name,
                        sound,
                        x,
                        y,
                        z,
                        volume: volume.clamp(0.0, 10.0),
                        pitch: pitch.clamp(0.1, 4.0),
                    });
                }
            },
        )
        .map_err(|e| format!("host play_sound bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "spawn_particle",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             e_ptr: i32,
             e_len: i32,
             x: f32,
             y: f32,
             z: f32| {
                let player_name = if p_len > 0 {
                    read_guest_str(&mut caller, p_ptr, p_len)
                } else {
                    None
                };
                let Some(particle) = read_guest_str(&mut caller, e_ptr, e_len) else {
                    return;
                };
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::SpawnParticle {
                        player_name,
                        particle,
                        x,
                        y,
                        z,
                    });
                }
            },
        )
        .map_err(|e| format!("host spawn_particle bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "spawn_entity",
            |mut caller: Caller<'_, WasmHostState>,
             t_ptr: i32,
             t_len: i32,
             n_ptr: i32,
             n_len: i32,
             x: f32,
             y: f32,
             z: f32|
             -> i64 {
                let Some(entity_type) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return -1;
                };
                let nametag = if n_len > 0 {
                    read_guest_str(&mut caller, n_ptr, n_len).unwrap_or_default()
                } else {
                    String::new()
                };
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return -1;
                }
                let eid = caller
                    .data()
                    .bridge
                    .next_entity_id
                    .fetch_add(1, Ordering::Relaxed);
                let owner_plugin = caller.data().plugin_name.clone();
                caller.data().bridge.enqueue(PluginAction::SpawnEntity {
                    owner_plugin,
                    world_name: "world".to_string(),
                    entity_id: eid,
                    entity_type,
                    x,
                    y,
                    z,
                    yaw: 0.0,
                    pitch: 0.0,
                    nametag,
                    invisible: false,
                });
                eid as i64
            },
        )
        .map_err(|e| format!("host spawn_entity bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "spawn_hologram",
            |mut caller: Caller<'_, WasmHostState>,
             t_ptr: i32,
             t_len: i32,
             x: f32,
             y: f32,
             z: f32|
             -> i64 {
                let Some(nametag) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return -1;
                };
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return -1;
                }
                let eid = caller
                    .data()
                    .bridge
                    .next_entity_id
                    .fetch_add(1, Ordering::Relaxed);
                let owner_plugin = caller.data().plugin_name.clone();
                caller.data().bridge.enqueue(PluginAction::SpawnEntity {
                    owner_plugin,
                    world_name: "world".to_string(),
                    entity_id: eid,
                    entity_type: "minecraft:armor_stand".to_string(),
                    x,
                    y,
                    z,
                    yaw: 0.0,
                    pitch: 0.0,
                    nametag,
                    invisible: true,
                });
                eid as i64
            },
        )
        .map_err(|e| format!("host spawn_hologram bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "spawn_entity_in",
            |mut caller: Caller<'_, WasmHostState>,
             w_ptr: i32,
             w_len: i32,
             t_ptr: i32,
             t_len: i32,
             n_ptr: i32,
             n_len: i32,
             x: f32,
             y: f32,
             z: f32,
             invisible: i32|
             -> i64 {
                let world_name = if w_len > 0 {
                    read_guest_str(&mut caller, w_ptr, w_len).unwrap_or_else(|| "world".to_string())
                } else {
                    "world".to_string()
                };
                let Some(entity_type) = read_guest_str(&mut caller, t_ptr, t_len) else {
                    return -1;
                };
                let nametag = if n_len > 0 {
                    read_guest_str(&mut caller, n_ptr, n_len).unwrap_or_default()
                } else {
                    String::new()
                };
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return -1;
                }
                let eid = caller
                    .data()
                    .bridge
                    .next_entity_id
                    .fetch_add(1, Ordering::Relaxed);
                let owner_plugin = caller.data().plugin_name.clone();
                caller.data().bridge.enqueue(PluginAction::SpawnEntity {
                    owner_plugin,
                    world_name,
                    entity_id: eid,
                    entity_type,
                    x,
                    y,
                    z,
                    yaw: 0.0,
                    pitch: 0.0,
                    nametag,
                    invisible: invisible != 0,
                });
                eid as i64
            },
        )
        .map_err(|e| format!("host spawn_entity_in bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_entity_name",
            |mut caller: Caller<'_, WasmHostState>, entity_id: i64, n_ptr: i32, n_len: i32| {
                if entity_id <= 0 {
                    return;
                }
                let nametag = if n_len > 0 {
                    read_guest_str(&mut caller, n_ptr, n_len).unwrap_or_default()
                } else {
                    String::new()
                };
                caller.data().bridge.enqueue(PluginAction::SetEntityName {
                    entity_id: entity_id as u64,
                    nametag,
                });
            },
        )
        .map_err(|e| format!("host set_entity_name bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "http_request",
            |mut caller: Caller<'_, WasmHostState>,
             m_ptr: i32,
             m_len: i32,
             u_ptr: i32,
             u_len: i32,
             b_ptr: i32,
             b_len: i32,
             ct_ptr: i32,
             ct_len: i32|
             -> i32 {
                let Some(method) = read_guest_str(&mut caller, m_ptr, m_len) else {
                    return -1;
                };
                let Some(url) = read_guest_str(&mut caller, u_ptr, u_len) else {
                    return -1;
                };
                let body = if b_len > 0 {
                    read_guest_str(&mut caller, b_ptr, b_len).unwrap_or_default()
                } else {
                    String::new()
                };
                let content_type = if ct_len > 0 {
                    read_guest_str(&mut caller, ct_ptr, ct_len).unwrap_or_default()
                } else {
                    String::new()
                };
                let req_id = caller
                    .data()
                    .bridge
                    .next_http_id
                    .fetch_add(1, Ordering::Relaxed);
                let plugin_name = caller.data().plugin_name.clone();
                caller.data().bridge.enqueue(PluginAction::HttpRequest {
                    plugin_name,
                    request_id: req_id,
                    method,
                    url,
                    body,
                    content_type,
                });
                req_id as i32
            },
        )
        .map_err(|e| format!("host http_request bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "create_world",
            |mut caller: Caller<'_, WasmHostState>,
             n_ptr: i32,
             n_len: i32,
             g_ptr: i32,
             g_len: i32| {
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return;
                };
                let generator = if g_len > 0 {
                    read_guest_str(&mut caller, g_ptr, g_len).unwrap_or_else(|| "flat".to_string())
                } else {
                    "flat".to_string()
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::CreateWorld { name, generator });
            },
        )
        .map_err(|e| format!("host create_world bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "unload_world",
            |mut caller: Caller<'_, WasmHostState>, n_ptr: i32, n_len: i32| {
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::UnloadWorld { name });
            },
        )
        .map_err(|e| format!("host unload_world bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "teleport_world",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             w_ptr: i32,
             w_len: i32,
             x: f32,
             y: f32,
             z: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(world_name) = read_guest_str(&mut caller, w_ptr, w_len) else {
                    return;
                };
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::TeleportWorld {
                        player_name,
                        world_name,
                        x,
                        y,
                        z,
                    });
                }
            },
        )
        .map_err(|e| format!("host teleport_world bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_block_in",
            |mut caller: Caller<'_, WasmHostState>,
             w_ptr: i32,
             w_len: i32,
             x: i32,
             y: i32,
             z: i32,
             block_id: i32| {
                let Some(world_name) = read_guest_str(&mut caller, w_ptr, w_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SetBlockIn {
                    world_name,
                    x,
                    y,
                    z,
                    runtime_id: block_id.max(0) as u32,
                });
            },
        )
        .map_err(|e| format!("host set_block_in bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_world",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                if out_ptr < 0 || out_cap <= 0 {
                    return -1;
                }
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return -1;
                };
                let world = caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .ok()
                    .and_then(|s| {
                        s.players
                            .get(&player_name.to_ascii_lowercase())
                            .map(|p| p.world_name.clone())
                    })
                    .unwrap_or_default();
                let bytes = world.as_bytes();
                let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
                let slice = &bytes[..bytes.len().min(cap)];
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return -1;
                };
                if mem.write(&mut caller, out_ptr as usize, slice).is_ok() {
                    slice.len() as i32
                } else {
                    -1
                }
            },
        )
        .map_err(|e| format!("host get_player_world bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_worlds",
            |mut caller: Caller<'_, WasmHostState>, out_ptr: i32, out_cap: i32| -> i32 {
                if out_ptr < 0 || out_cap <= 0 {
                    return -1;
                }
                let joined = caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| s.worlds.join("\n"))
                    .unwrap_or_default();
                let bytes = joined.as_bytes();
                let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
                let slice = &bytes[..bytes.len().min(cap)];
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return -1;
                };
                if mem.write(&mut caller, out_ptr as usize, slice).is_ok() {
                    slice.len() as i32
                } else {
                    -1
                }
            },
        )
        .map_err(|e| format!("host get_worlds bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "move_entity",
            |caller: Caller<'_, WasmHostState>,
             entity_id: i64,
             x: f32,
             y: f32,
             z: f32,
             yaw: f32,
             pitch: f32| {
                if entity_id <= 0 || !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return;
                }
                caller.data().bridge.enqueue(PluginAction::MoveEntity {
                    entity_id: entity_id as u64,
                    x,
                    y,
                    z,
                    yaw,
                    pitch,
                });
            },
        )
        .map_err(|e| format!("host move_entity bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "remove_entity",
            |caller: Caller<'_, WasmHostState>, entity_id: i64| {
                if entity_id > 0 {
                    caller.data().bridge.enqueue(PluginAction::RemoveEntity {
                        entity_id: entity_id as u64,
                    });
                }
            },
        )
        .map_err(|e| format!("host remove_entity bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_player_tag",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             k_ptr: i32,
             k_len: i32,
             v_ptr: i32,
             v_len: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                let Some(key) = read_guest_str(&mut caller, k_ptr, k_len) else {
                    return;
                };
                let value = if v_len > 0 {
                    read_guest_str(&mut caller, v_ptr, v_len).unwrap_or_default()
                } else {
                    String::new()
                };
                caller.data().bridge.enqueue(PluginAction::SetPlayerTag {
                    player_name,
                    key,
                    value,
                });
            },
        )
        .map_err(|e| format!("host set_player_tag bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_tag",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             k_ptr: i32,
             k_len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                if out_ptr < 0 || out_cap <= 0 {
                    return -1;
                }
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return -1;
                };
                let Some(key) = read_guest_str(&mut caller, k_ptr, k_len) else {
                    return -1;
                };
                let val = caller.data().bridge.snapshot.lock().ok().and_then(|s| {
                    s.players
                        .get(&player_name.to_ascii_lowercase())
                        .and_then(|p| p.tags.get(&key).cloned())
                });
                let Some(val) = val else {
                    return -1;
                };
                let bytes = val.as_bytes();
                let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
                let slice = &bytes[..bytes.len().min(cap)];
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return -1;
                };
                if mem.write(&mut caller, out_ptr as usize, slice).is_ok() {
                    slice.len() as i32
                } else {
                    -1
                }
            },
        )
        .map_err(|e| format!("host get_player_tag bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "plugin_load",
            |mut caller: Caller<'_, WasmHostState>,
             r_ptr: i32,
             r_len: i32,
             n_ptr: i32,
             n_len: i32| {
                let requester = if r_len > 0 {
                    read_guest_str(&mut caller, r_ptr, r_len).unwrap_or_default()
                } else {
                    String::new()
                };
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::LoadPlugin { requester, name });
            },
        )
        .map_err(|e| format!("host plugin_load bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "plugin_unload",
            |mut caller: Caller<'_, WasmHostState>,
             r_ptr: i32,
             r_len: i32,
             n_ptr: i32,
             n_len: i32| {
                let requester = if r_len > 0 {
                    read_guest_str(&mut caller, r_ptr, r_len).unwrap_or_default()
                } else {
                    String::new()
                };
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::UnloadPlugin { requester, name });
            },
        )
        .map_err(|e| format!("host plugin_unload bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "plugin_reload",
            |mut caller: Caller<'_, WasmHostState>,
             r_ptr: i32,
             r_len: i32,
             n_ptr: i32,
             n_len: i32| {
                let requester = if r_len > 0 {
                    read_guest_str(&mut caller, r_ptr, r_len).unwrap_or_default()
                } else {
                    String::new()
                };
                let Some(name) = read_guest_str(&mut caller, n_ptr, n_len) else {
                    return;
                };
                caller
                    .data()
                    .bridge
                    .enqueue(PluginAction::ReloadPlugin { requester, name });
            },
        )
        .map_err(|e| format!("host plugin_reload bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "plugin_list",
            |mut caller: Caller<'_, WasmHostState>, out_ptr: i32, out_cap: i32| -> i32 {
                if out_ptr < 0 || out_cap <= 0 {
                    return -1;
                }
                let joined = caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| s.loaded_plugins.join("\n"))
                    .unwrap_or_default();
                let bytes = joined.as_bytes();
                let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
                let slice = &bytes[..bytes.len().min(cap)];
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return -1;
                };
                if mem.write(&mut caller, out_ptr as usize, slice).is_ok() {
                    slice.len() as i32
                } else {
                    -1
                }
            },
        )
        .map_err(|e| format!("host plugin_list bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_online_players",
            |mut caller: Caller<'_, WasmHostState>, out_ptr: i32, out_cap: i32| -> i32 {
                if out_ptr < 0 || out_cap <= 0 {
                    return -1;
                }
                let joined = caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .map(|s| {
                        let mut names: Vec<&str> = s.players.keys().map(String::as_str).collect();
                        names.sort_unstable();
                        names.join("\n")
                    })
                    .unwrap_or_default();
                let bytes = joined.as_bytes();
                let cap = (out_cap as usize).min(MAX_GUEST_STR_LEN);
                let slice = &bytes[..bytes.len().min(cap)];
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return -1;
                };
                if mem.write(&mut caller, out_ptr as usize, slice).is_ok() {
                    slice.len() as i32
                } else {
                    -1
                }
            },
        )
        .map_err(|e| format!("host get_online_players bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_hunger",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32| -> i32 {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return -1;
                };
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .ok()
                    .and_then(|s| {
                        s.players
                            .get(&player_name.to_ascii_lowercase())
                            .map(|p| p.hunger as i32)
                    })
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| format!("host get_player_hunger bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "get_player_gamemode",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32| -> i32 {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return -1;
                };
                caller
                    .data()
                    .bridge
                    .snapshot
                    .lock()
                    .ok()
                    .and_then(|s| {
                        s.players
                            .get(&player_name.to_ascii_lowercase())
                            .map(|p| p.gamemode)
                    })
                    .unwrap_or(-1)
            },
        )
        .map_err(|e| format!("host get_player_gamemode bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_velocity",
            |mut caller: Caller<'_, WasmHostState>,
             p_ptr: i32,
             p_len: i32,
             vx: f32,
             vy: f32,
             vz: f32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                if vx.is_finite() && vy.is_finite() && vz.is_finite() {
                    caller.data().bridge.enqueue(PluginAction::SetVelocity {
                        player_name,
                        vx,
                        vy,
                        vz,
                    });
                }
            },
        )
        .map_err(|e| format!("host set_velocity bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "set_player_op",
            |mut caller: Caller<'_, WasmHostState>, p_ptr: i32, p_len: i32, is_op: i32| {
                let Some(player_name) = read_guest_str(&mut caller, p_ptr, p_len) else {
                    return;
                };
                caller.data().bridge.enqueue(PluginAction::SetOp {
                    player_name,
                    is_op: is_op != 0,
                });
            },
        )
        .map_err(|e| format!("host set_player_op bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "config_ensure_default",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| -> i32 {
                let Some(default_toml) = read_guest_str(&mut caller, ptr, len) else {
                    return 0;
                };
                let path = caller.data().data_dir.join("config.toml");
                ensure_file_helper(&path, &default_toml)
            },
        )
        .map_err(|e| format!("host config_ensure_default bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "config_read",
            |mut caller: Caller<'_, WasmHostState>, out_ptr: i32, out_cap: i32| -> i32 {
                let path = caller.data().data_dir.join("config.toml");
                read_file_into_guest(&mut caller, &path, out_ptr, out_cap)
            },
        )
        .map_err(|e| format!("host config_read bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "config_write",
            |mut caller: Caller<'_, WasmHostState>, ptr: i32, len: i32| -> i32 {
                let Some(toml_text) = read_guest_str(&mut caller, ptr, len) else {
                    return 0;
                };
                let path = caller.data().data_dir.join("config.toml");
                write_file_helper(&path, &toml_text)
            },
        )
        .map_err(|e| format!("host config_write bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "data_ensure_file",
            |mut caller: Caller<'_, WasmHostState>,
             rel_ptr: i32,
             rel_len: i32,
             def_ptr: i32,
             def_len: i32|
             -> i32 {
                let Some(rel) = read_guest_str(&mut caller, rel_ptr, rel_len) else {
                    return 0;
                };
                let Some(default_content) = read_guest_str(&mut caller, def_ptr, def_len) else {
                    return 0;
                };
                let Some(path) = safe_data_path(&caller.data().data_dir, &rel) else {
                    return 0;
                };
                ensure_file_helper(&path, &default_content)
            },
        )
        .map_err(|e| format!("host data_ensure_file bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "data_read_file",
            |mut caller: Caller<'_, WasmHostState>,
             rel_ptr: i32,
             rel_len: i32,
             out_ptr: i32,
             out_cap: i32|
             -> i32 {
                let Some(rel) = read_guest_str(&mut caller, rel_ptr, rel_len) else {
                    return -1;
                };
                let Some(path) = safe_data_path(&caller.data().data_dir, &rel) else {
                    return -1;
                };
                read_file_into_guest(&mut caller, &path, out_ptr, out_cap)
            },
        )
        .map_err(|e| format!("host data_read_file bind failed: {}", e))?;

    linker
        .func_wrap(
            "bedrust",
            "data_write_file",
            |mut caller: Caller<'_, WasmHostState>,
             rel_ptr: i32,
             rel_len: i32,
             val_ptr: i32,
             val_len: i32|
             -> i32 {
                let Some(rel) = read_guest_str(&mut caller, rel_ptr, rel_len) else {
                    return 0;
                };
                let Some(content) = read_guest_str(&mut caller, val_ptr, val_len) else {
                    return 0;
                };
                let Some(path) = safe_data_path(&caller.data().data_dir, &rel) else {
                    return 0;
                };
                write_file_helper(&path, &content)
            },
        )
        .map_err(|e| format!("host data_write_file bind failed: {}", e))?;

    Ok(())
}

/// Validates a single plugin identifier (no path separators or traversal).
fn is_safe_plugin_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Resolves rustup's `cargo` binary (`~/.cargo/bin/cargo`) first so standalone MSI
/// installations without `wasm32-unknown-unknown` do not shadow rustup on Windows.
fn resolve_cargo_command() -> (PathBuf, Option<std::ffi::OsString>) {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    if let Some(home_dir) = home {
        let cargo_bin_dir = PathBuf::from(home_dir).join(".cargo").join("bin");
        let bin_name = if cfg!(windows) { "cargo.exe" } else { "cargo" };
        let rustup_cargo = cargo_bin_dir.join(bin_name);
        if rustup_cargo.is_file() {
            let mut new_path = std::ffi::OsString::from(&cargo_bin_dir);
            if let Some(existing) = std::env::var_os("PATH") {
                new_path.push(if cfg!(windows) { ";" } else { ":" });
                new_path.push(existing);
            }
            return (rustup_cargo, Some(new_path));
        }
    }
    (PathBuf::from("cargo"), None)
}

/// Builds a Rust source-folder plugin (`plugins/<name>/Cargo.toml` + `src/`) into `.wasm`
/// using `cargo build --target wasm32-unknown-unknown --release` and returns the `.wasm` path.
fn build_folder_plugin(folder_dir: &Path) -> Result<PathBuf, String> {
    let (cargo_bin, cargo_path) = resolve_cargo_command();
    let mut cmd = Command::new(&cargo_bin);
    cmd.args(["build", "--target", "wasm32-unknown-unknown", "--release"])
        .current_dir(folder_dir);
    if let Some(path_env) = cargo_path {
        cmd.env("PATH", path_env);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("failed to run cargo for '{}': {}", folder_dir.display(), e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let first_err = stderr
            .lines()
            .find(|l| l.contains("error"))
            .unwrap_or("cargo build failed");
        return Err(first_err.to_string());
    }
    let release_dir = folder_dir
        .join("target")
        .join("wasm32-unknown-unknown")
        .join("release");
    let entries = fs::read_dir(&release_dir)
        .map_err(|e| format!("missing wasm output dir '{}': {}", release_dir.display(), e))?;
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .find(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
        })
        .ok_or_else(|| format!("no .wasm artifact produced in '{}'", release_dir.display()))
}

/// Loads a single plugin by `name` from either:
/// 1. `plugins/<name>/Cargo.toml` (compiled on-demand to `.wasm`)
/// 2. `plugins/<name>.wasm`
/// 3. `plugins/<name>/<name>.wasm`
pub fn load_single_by_name(
    plugins_dir: &Path,
    name: &str,
    manager: &mut PluginManager,
    bridge: WasmHostBridge,
) -> Result<String, String> {
    if !is_safe_plugin_name(name) {
        return Err(format!("invalid plugin name '{}'", name));
    }
    if manager.is_loaded(name) {
        return Err(format!("plugin '{}' is already loaded", name));
    }

    let direct_wasm = plugins_dir.join(format!("{}.wasm", name));
    let folder_dir = plugins_dir.join(name);
    let folder_cargo = folder_dir.join("Cargo.toml");
    let nested_wasm = folder_dir.join(format!("{}.wasm", name));

    let wasm_path = if folder_cargo.is_file() {
        logger::info(&format!(
            "Building folder plugin 'plugins/{}/' -> wasm32...",
            name
        ));
        build_folder_plugin(&folder_dir)?
    } else if direct_wasm.is_file() {
        direct_wasm
    } else if nested_wasm.is_file() {
        nested_wasm
    } else {
        return Err(format!(
            "plugin '{}' not found (expected plugins/{}.wasm or plugins/{}/Cargo.toml)",
            name, name, name
        ));
    };

    let plugin = WasmPlugin::load_with_name(&wasm_path, name, plugins_dir, bridge)?;
    if manager.register(Box::new(plugin)) {
        logger::info(&format!("Loaded Wasm plugin '{}'", name));
        Ok(name.to_string())
    } else {
        Err("plugin registry is full".to_string())
    }
}

/// Scans `plugins/` for source-folder plugins (`plugins/<folder>/Cargo.toml`) and loads any
/// that are not already loaded. Returns the names of newly loaded folder plugins.
pub fn load_all_folder_plugins(
    plugins_dir: &Path,
    manager: &mut PluginManager,
    bridge: WasmHostBridge,
) -> Vec<String> {
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<String> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("Cargo.toml").is_file())
        .filter_map(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_string())
        })
        .collect();
    dirs.sort();

    let mut loaded = Vec::new();
    for name in dirs {
        if manager.is_loaded(&name) {
            continue;
        }
        match load_single_by_name(plugins_dir, &name, manager, bridge.clone()) {
            Ok(n) => loaded.push(n),
            Err(e) => logger::warn(&format!("Failed to load folder plugin '{}': {}", name, e)),
        }
    }
    loaded
}

/// Scans `plugins_dir` for `*.wasm` files (sorted alphabetically) and registers
/// each valid plugin into `manager`. Returns the number of loaded plugins.
pub fn load_from_dir(
    plugins_dir: &Path,
    manager: &mut PluginManager,
    bridge: WasmHostBridge,
) -> usize {
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return 0;
    };
    let mut wasm_files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("wasm"))
        })
        .collect();
    wasm_files.sort();
    wasm_files.truncate(MAX_WASM_PLUGINS);

    let mut loaded = 0usize;
    for path in wasm_files {
        match WasmPlugin::load(&path, plugins_dir, bridge.clone()) {
            Ok(plugin) => {
                let pname = plugin.name().to_string();
                if manager.register(Box::new(plugin)) {
                    logger::info(&format!("Loaded Wasm plugin '{}'", pname));
                    loaded += 1;
                } else {
                    logger::warn(&format!(
                        "Skipped Wasm plugin '{}': plugin registry is full",
                        pname
                    ));
                }
            }
            Err(e) => {
                logger::warn(&format!("Failed to load '{}': {}", path.display(), e));
            }
        }
    }
    loaded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Minimal valid WebAssembly binary that:
    /// - Imports `bedrust.config_ensure_default(i32, i32) -> i32`
    /// - Exports `memory` (1 page) with `"welcome = \"hello\"\n"` at offset 0
    /// - Exports `bedrust_alloc(len) -> i32` returning offset 1024
    /// - Exports `bedrust_on_enable()` calling `config_ensure_default(0, 18)`
    /// - Exports `bedrust_on_chat(p, pl, m, ml) -> i32` returning `1` (Cancel)
    fn build_test_wasm_module() -> Vec<u8> {
        let toml_bytes = b"welcome = \"hello\"\n";
        let mut out = vec![0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00]; // magic + v1

        // Helper to push a section
        let push_section = |buf: &mut Vec<u8>, id: u8, payload: &[u8]| {
            buf.push(id);
            buf.push(payload.len() as u8);
            buf.extend_from_slice(payload);
        };

        // Section 1: Type section (4 types)
        // type 0: (i32, i32) -> i32
        // type 1: (i32) -> i32
        // type 2: () -> ()
        // type 3: (i32, i32, i32, i32) -> i32
        let type_sec = [
            4, // count
            0x60, 2, 0x7F, 0x7F, 1, 0x7F, // type 0
            0x60, 1, 0x7F, 1, 0x7F, // type 1
            0x60, 0, 0, // type 2
            0x60, 4, 0x7F, 0x7F, 0x7F, 0x7F, 1, 0x7F, // type 3
        ];
        push_section(&mut out, 1, &type_sec);

        // Section 2: Import section (1 import: bedrust.config_ensure_default : type 0)
        let mut import_sec = vec![1u8];
        let mod_name = b"bedrust";
        let fn_name = b"config_ensure_default";
        import_sec.push(mod_name.len() as u8);
        import_sec.extend_from_slice(mod_name);
        import_sec.push(fn_name.len() as u8);
        import_sec.extend_from_slice(fn_name);
        import_sec.push(0x00); // func
        import_sec.push(0x00); // type 0
        push_section(&mut out, 2, &import_sec);

        // Section 3: Function section (3 local functions: func 1=type1, func 2=type2, func 3=type3)
        push_section(&mut out, 3, &[3, 1, 2, 3]);

        // Section 5: Memory section (1 memory, min=1 page)
        push_section(&mut out, 5, &[1, 0x00, 1]);

        // Section 7: Export section (4 exports)
        let mut export_sec = vec![4u8];
        let add_export = |buf: &mut Vec<u8>, name: &[u8], kind: u8, idx: u8| {
            buf.push(name.len() as u8);
            buf.extend_from_slice(name);
            buf.push(kind);
            buf.push(idx);
        };
        add_export(&mut export_sec, b"memory", 0x02, 0);
        add_export(&mut export_sec, b"bedrust_alloc", 0x00, 1);
        add_export(&mut export_sec, b"bedrust_on_enable", 0x00, 2);
        add_export(&mut export_sec, b"bedrust_on_chat", 0x00, 3);
        push_section(&mut out, 7, &export_sec);

        // Section 10: Code section (3 bodies)
        // func 1 (bedrust_alloc): i32.const 1024; end
        let body1 = [0x00, 0x41, 0x80, 0x08, 0x0B];
        // func 2 (bedrust_on_enable): i32.const 0; i32.const 18; call 0; drop; end
        let body2 = [
            0x00,
            0x41,
            0x00,
            0x41,
            toml_bytes.len() as u8,
            0x10,
            0x00,
            0x1A,
            0x0B,
        ];
        // func 3 (bedrust_on_chat): i32.const 1; end
        let body3 = [0x00, 0x41, 0x01, 0x0B];

        let mut code_sec = vec![3u8];
        for body in [&body1[..], &body2[..], &body3[..]] {
            code_sec.push(body.len() as u8);
            code_sec.extend_from_slice(body);
        }
        push_section(&mut out, 10, &code_sec);

        // Section 11: Data section (1 active segment at memory 0, offset 0)
        let mut data_sec = vec![1u8, 0x00, 0x41, 0x00, 0x0B, toml_bytes.len() as u8];
        data_sec.extend_from_slice(toml_bytes);
        push_section(&mut out, 11, &data_sec);

        out
    }

    #[test]
    fn loads_wasm_plugin_creates_config_toml_and_cancels_chat() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("bedrust_wasm_test_{}", nanos));
        fs::create_dir_all(&dir).expect("create temp plugins dir");

        let wasm_path = dir.join("ssplugin.wasm");
        fs::write(&wasm_path, build_test_wasm_module()).expect("write test wasm");

        let bridge = WasmHostBridge {
            actions: Arc::new(Mutex::new(ActionQueue::new(64))),
            actions_pending: Arc::new(AtomicBool::new(false)),
            snapshot: Arc::new(Mutex::new(WasmServerSnapshot::default())),
            registry: Arc::new(Mutex::new(CustomContentRegistry::default())),
            next_entity_id: Arc::new(AtomicU64::new(100_000)),
            next_http_id: Arc::new(AtomicU32::new(1)),
        };
        let mut mgr = PluginManager::new(16);
        let count = load_from_dir(&dir, &mut mgr, bridge);
        assert_eq!(count, 1);
        assert_eq!(mgr.plugin_list(), vec![("ssplugin", "")]);

        // Verify plugins/ssplugin/config.toml was created by the Wasm plugin!
        let cfg_path = dir.join("ssplugin").join("config.toml");
        let cfg_text = fs::read_to_string(&cfg_path).expect("config.toml should exist");
        assert_eq!(cfg_text, "welcome = \"hello\"\n");

        // Verify chat event is intercepted and cancelled by Wasm plugin
        let outcome = mgr.dispatch(&ServerLifecycleEvent::PlayerChat {
            player_name: "Steve".to_string(),
            message: "test".to_string(),
        });
        assert_eq!(outcome, EventOutcome::Cancel);

        mgr.shutdown_all();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_data_path_blocks_traversal_and_allows_nested_files() {
        let base = Path::new("plugins").join("myplugin");
        assert_eq!(
            safe_data_path(&base, "config.toml"),
            Some(base.join("config.toml"))
        );
        assert_eq!(
            safe_data_path(&base, "locales/th.toml"),
            Some(base.join("locales").join("th.toml"))
        );
        assert_eq!(safe_data_path(&base, "../other/secret.toml"), None);
        assert_eq!(safe_data_path(&base, "/etc/passwd"), None);
        assert_eq!(safe_data_path(&base, ""), None);
    }

    #[test]
    fn minimal_wasm_plugin_without_config_does_not_create_empty_folder() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("bedrust_wasm_nocfg_{}", nanos));
        fs::create_dir_all(&dir).expect("create temp plugins dir");

        // Valid empty WebAssembly module (magic + v1)
        let minimal_wasm = [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];
        fs::write(dir.join("lightweight.wasm"), minimal_wasm).expect("write minimal wasm");

        let bridge = WasmHostBridge {
            actions: Arc::new(Mutex::new(ActionQueue::new(16))),
            actions_pending: Arc::new(AtomicBool::new(false)),
            snapshot: Arc::new(Mutex::new(WasmServerSnapshot::default())),
            registry: Arc::new(Mutex::new(CustomContentRegistry::default())),
            next_entity_id: Arc::new(AtomicU64::new(100_000)),
            next_http_id: Arc::new(AtomicU32::new(1)),
        };
        let mut mgr = PluginManager::new(16);
        assert_eq!(load_from_dir(&dir, &mut mgr, bridge), 1);
        assert!(!dir.join("lightweight").exists());

        mgr.shutdown_all();
        let _ = fs::remove_dir_all(&dir);
    }
}
