use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";

// Official Rust-inspired warm ANSI 256-color palette (Ferris Orange / Terracotta / Amber)
const RUST_DEEP: &str = "\x1b[38;5;202m";
const RUST_ORANGE: &str = "\x1b[38;5;208m";
const RUST_AMBER: &str = "\x1b[38;5;214m";
const RUST_SOFT: &str = "\x1b[38;5;216m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const RED: &str = "\x1b[31m";

static LOCAL_OFFSET_SECS: OnceLock<i64> = OnceLock::new();

/// Detects the computer's local UTC offset in seconds once at startup (pure safe Rust, zero deps).
fn local_offset_secs() -> i64 {
    *LOCAL_OFFSET_SECS.get_or_init(detect_local_offset_secs)
}

#[cfg(windows)]
fn detect_local_offset_secs() -> i64 {
    // Windows stores ActiveTimeBias = (UTC - Local) in minutes (signed 32-bit hex, e.g. 0xfffffe5c = -420 for UTC+7).
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
            "/v",
            "ActiveTimeBias",
        ])
        .output();
    if let Ok(out) = output {
        let text = String::from_utf8_lossy(&out.stdout);
        for token in text.split_whitespace() {
            if let Some(hex) = token
                .strip_prefix("0x")
                .or_else(|| token.strip_prefix("0X"))
            {
                if let Ok(raw) = u32::from_str_radix(hex, 16) {
                    let bias_minutes = raw as i32;
                    return -(i64::from(bias_minutes) * 60);
                }
            }
        }
    }
    0
}

#[cfg(not(windows))]
fn detect_local_offset_secs() -> i64 {
    let output = std::process::Command::new("date").arg("+%z").output();
    if let Ok(out) = output {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.len() == 5 {
            let sign = if s.starts_with('-') { -1i64 } else { 1i64 };
            if let (Ok(hh), Ok(mm)) = (s[1..3].parse::<i64>(), s[3..5].parse::<i64>()) {
                return sign * (hh * 3600 + mm * 60);
            }
        }
    }
    0
}

/// Formats the computer's local wall-clock time as `HH:MM:SS`.
fn timestamp_hms() -> String {
    let utc_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let local_day_secs = (utc_secs + local_offset_secs()).rem_euclid(86_400);
    let h = local_day_secs / 3_600;
    let m = (local_day_secs % 3_600) / 60;
    let s = local_day_secs % 60;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

pub fn info(msg: &str) {
    println!(
        "{DIM}[{ts}]{RESET} {RUST_ORANGE}{BOLD}INFO {RESET} {msg}",
        ts = timestamp_hms()
    );
}

pub fn warn(msg: &str) {
    eprintln!(
        "{DIM}[{ts}]{RESET} {YELLOW}{BOLD}WARN {RESET} {msg}",
        ts = timestamp_hms()
    );
}

pub fn error(msg: &str) {
    eprintln!(
        "{DIM}[{ts}]{RESET} {RED}{BOLD}ERROR{RESET} {msg}",
        ts = timestamp_hms()
    );
}

#[allow(dead_code)]
pub fn debug(scope: &str, msg: &str) {
    eprintln!(
        "{DIM}[{ts}]{RESET} {RUST_SOFT}DEBUG{RESET} {DIM}[{scope}]{RESET} {msg}",
        ts = timestamp_hms()
    );
}

pub struct StartupSummary<'a> {
    pub version: &'a str,
    pub game_version: &'a str,
    pub protocol_version: u32,
    pub transport_label: &'a str,
    pub world_dir: &'a str,
    pub pack_count: usize,
    pub worker_threads: usize,
    pub auth_label: &'a str,
    pub api_version: &'a str,
    pub boot_ms: u128,
}

pub fn print_startup_banner(s: &StartupSummary<'_>) {
    // Warm up local timezone cache before printing
    let _ = local_offset_secs();
    println!();
    println!(" {RUST_DEEP}{BOLD} ____  _____ ____  ____  _   _ ____ _____ {RESET}");
    println!(" {RUST_DEEP}{BOLD}| __ )| ____|  _ \\|  _ \\| | | / ___|_   _|{RESET}");
    println!(" {RUST_ORANGE}{BOLD}|  _ \\|  _| | | | | |_) | | | \\___ \\ | |  {RESET}");
    println!(" {RUST_ORANGE}{BOLD}| |_) | |___| |_| |  _ <| |_| |___) || |  {RESET}");
    println!(
        " {RUST_AMBER}{BOLD}|____/|_____|____/|_| \\_\\\\___/|____/ |_|  {RESET} {RUST_AMBER}{BOLD}v{ver}{RESET}",
        ver = s.version
    );
    println!();
    println!(" {RUST_DEEP}┌──────────────────────────────────────────────────────────┐{RESET}");
    print_row(
        "Bedrock",
        &format!("{} (Protocol {})", s.game_version, s.protocol_version),
    );
    print_row("Transport", s.transport_label);
    print_row("World", s.world_dir);
    print_row("Packs", &format!("{} resource pack(s)", s.pack_count));
    print_row("Workers", &format!("{} CPU thread(s)", s.worker_threads));
    print_row("Auth", s.auth_label);
    print_row("Plugin API", &format!("bedrust-api v{}", s.api_version));
    println!(" {RUST_DEEP}└──────────────────────────────────────────────────────────┘{RESET}");
    println!();
    println!(
        "{DIM}[{ts}]{RESET} {GREEN}{BOLD}READY{RESET} Done in {RUST_AMBER}{ms}ms{RESET}. Listening for connections.",
        ts = timestamp_hms(),
        ms = s.boot_ms
    );
}

fn print_row(label: &str, value: &str) {
    let trimmed: String = if value.chars().count() > 42 {
        let mut s: String = value.chars().take(39).collect();
        s.push_str("...");
        s
    } else {
        value.to_string()
    };
    println!(
        " {RUST_DEEP}│{RESET}  {RUST_ORANGE}{BOLD}{:<11}{RESET} {:<44}{RUST_DEEP}│{RESET}",
        label, trimmed
    );
}
