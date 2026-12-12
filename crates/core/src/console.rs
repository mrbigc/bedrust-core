use std::io::{self, BufRead};
use std::sync::mpsc::{self, Receiver};
use std::thread;

/// Spawns a lightweight background thread that reads interactive console commands from stdin
/// without blocking the 20 TPS server tick loop.
pub fn spawn_console_reader() -> Receiver<String> {
    let (tx, rx) = mpsc::channel::<String>();
    let _ = thread::Builder::new()
        .name("bedrust-console".to_string())
        .spawn(move || {
            let stdin = io::stdin();
            let mut handle = stdin.lock();
            let mut line = String::new();
            loop {
                line.clear();
                match handle.read_line(&mut line) {
                    Ok(0) => break, // EOF (non-interactive daemon)
                    Ok(_) => {
                        let trimmed = line.trim().to_string();
                        if tx.send(trimmed).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
    rx
}
