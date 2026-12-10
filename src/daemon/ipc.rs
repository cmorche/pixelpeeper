use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::thread;

#[derive(Debug, Serialize, Deserialize)]
pub enum IpcMessage {
    Open(Vec<PathBuf>),
}

pub fn socket_path() -> PathBuf {
    if let Some(runtime_dir) = dirs::runtime_dir() {
        runtime_dir.join("pixelpeeper.sock")
    } else {
        PathBuf::from("/tmp/pixelpeeper.sock")
    }
}

/// Attempts to forward `paths` to an already-running PixelPeeper daemon (<2 ms).
/// Returns `true` if handled by an existing daemon, or `false` if this process should become the daemon.
pub fn try_send_open(paths: &[PathBuf]) -> bool {
    let sock = socket_path();
    let Ok(mut stream) = UnixStream::connect(&sock) else {
        // Stale socket cleanup if present
        let _ = std::fs::remove_file(&sock);
        return false;
    };

    let msg = IpcMessage::Open(paths.to_vec());
    let Ok(mut line) = serde_json::to_string(&msg) else {
        return false;
    };
    line.push('\n');

    stream.write_all(line.as_bytes()).is_ok()
}

/// Starts the daemon Unix domain socket listener on a background thread.
pub fn spawn_ipc_listener(on_open: impl Fn(Vec<PathBuf>) + Send + 'static) {
    let sock = socket_path();
    let _ = std::fs::remove_file(&sock);

    let Ok(listener) = UnixListener::bind(&sock) else {
        log::warn!("Failed to bind IPC socket at {}", sock.display());
        return;
    };

    let _ = thread::Builder::new()
        .name("pp-ipc".to_string())
        .spawn(move || {
            for conn in listener.incoming().flatten() {
                let reader = BufReader::new(conn);
                for line in reader.lines().flatten() {
                    if let Ok(IpcMessage::Open(paths)) = serde_json::from_str::<IpcMessage>(&line) {
                        if !paths.is_empty() {
                            on_open(paths);
                        }
                    }
                }
            }
        });
}

pub fn cleanup_socket() {
    let _ = std::fs::remove_file(socket_path());
}
