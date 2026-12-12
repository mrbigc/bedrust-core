use std::collections::VecDeque;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const MAX_IN_FLIGHT_HTTP: usize = 16;
const MAX_COMPLETED_QUEUE: usize = 64;
const MAX_RESPONSE_BYTES: usize = 65_536;

/// Result of a completed non-blocking HTTP request initiated by a plugin.
#[derive(Debug, Clone)]
pub struct HttpCompleted {
    pub plugin_name: String,
    pub request_id: u32,
    pub status: u16,
    pub body: String,
}

/// Bounded background HTTP client using the OS-provided `curl` (system TLS root store).
/// Never blocks the 20 TPS server tick loop.
#[derive(Clone, Default)]
pub struct HttpClientWorker {
    completed: Arc<Mutex<VecDeque<HttpCompleted>>>,
    in_flight: Arc<AtomicUsize>,
}

impl HttpClientWorker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn spawn_request(
        &self,
        plugin_name: String,
        request_id: u32,
        method: String,
        url: String,
        body: String,
        content_type: String,
    ) -> bool {
        let method_upper = method.trim().to_ascii_uppercase();
        if !matches!(
            method_upper.as_str(),
            "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD"
        ) {
            return false;
        }
        let clean_url = url.trim();
        if !(clean_url.starts_with("http://") || clean_url.starts_with("https://"))
            || clean_url
                .bytes()
                .any(|b| b == b'\r' || b == b'\n' || b == 0)
            || clean_url.len() > 2048
        {
            return false;
        }
        if content_type
            .bytes()
            .any(|b| b == b'\r' || b == b'\n' || b == 0)
        {
            return false;
        }

        // Bounded concurrency check.
        let prev = self.in_flight.fetch_add(1, Ordering::AcqRel);
        if prev >= MAX_IN_FLIGHT_HTTP {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return false;
        }

        let completed = Arc::clone(&self.completed);
        let in_flight = Arc::clone(&self.in_flight);
        let url_owned = clean_url.to_string();

        let spawn_res = thread::Builder::new()
            .name(format!("bedrust-http-{}", request_id))
            .spawn(move || {
                let (status, resp_body) =
                    execute_curl(&method_upper, &url_owned, &body, &content_type);
                if let Ok(mut q) = completed.lock() {
                    if q.len() >= MAX_COMPLETED_QUEUE {
                        q.pop_front();
                    }
                    q.push_back(HttpCompleted {
                        plugin_name,
                        request_id,
                        status,
                        body: resp_body,
                    });
                }
                in_flight.fetch_sub(1, Ordering::AcqRel);
            });

        if spawn_res.is_err() {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
            return false;
        }
        true
    }

    pub fn drain_completed(&self) -> Vec<HttpCompleted> {
        let Ok(mut q) = self.completed.lock() else {
            return Vec::new();
        };
        if q.is_empty() {
            return Vec::new();
        }
        q.drain(..).collect()
    }
}

fn execute_curl(method: &str, url: &str, body: &str, content_type: &str) -> (u16, String) {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "-L",
        "--max-redirs",
        "5",
        "--max-time",
        "10",
        "-X",
        method,
    ]);
    if !content_type.is_empty() {
        cmd.arg("-H").arg(format!("Content-Type: {}", content_type));
    }
    let has_body = !body.is_empty();
    if has_body {
        cmd.args(["--data-binary", "@-"]);
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.args(["-w", "\n%{http_code}", "--", url]);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let Ok(mut child) = cmd.spawn() else {
        return (0, "failed to launch curl".to_string());
    };
    if has_body {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(body.as_bytes());
        }
    }
    let Ok(output) = child.wait_with_output() else {
        return (0, "http request failed".to_string());
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    if let Some((resp_body, code_str)) = stdout.rsplit_once('\n') {
        let status = code_str.trim().parse::<u16>().unwrap_or(0);
        let truncated = if resp_body.len() > MAX_RESPONSE_BYTES {
            &resp_body[..resp_body.floor_char_boundary(MAX_RESPONSE_BYTES)]
        } else {
            resp_body
        };
        (status, truncated.to_string())
    } else {
        let status = stdout.trim().parse::<u16>().unwrap_or(0);
        let err_msg = if status == 0 {
            String::from_utf8_lossy(&output.stderr).trim().to_string()
        } else {
            String::new()
        };
        (status, err_msg)
    }
}
