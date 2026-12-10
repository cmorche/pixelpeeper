use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::thread;

#[derive(Debug, Serialize, Deserialize)]
pub enum IpcMessage {
    Open(Vec<PathBuf>),
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};

    pub fn socket_path() -> PathBuf {
        if let Some(runtime_dir) = dirs::runtime_dir() {
            runtime_dir.join("pixelpeeper.sock")
        } else {
            PathBuf::from("/tmp/pixelpeeper.sock")
        }
    }

    pub fn try_send_open(paths: &[PathBuf]) -> bool {
        let sock = socket_path();
        let Ok(mut stream) = UnixStream::connect(&sock) else {
            let _ = std::fs::remove_file(&sock);
            return false;
        };
        let Ok(mut line) = serde_json::to_string(&IpcMessage::Open(paths.to_vec())) else {
            return false;
        };
        line.push('\n');
        stream.write_all(line.as_bytes()).is_ok()
    }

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
                        if let Ok(IpcMessage::Open(paths)) =
                            serde_json::from_str::<IpcMessage>(&line)
                        {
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
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::net::{TcpListener, TcpStream};

    fn port_file() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("pixelpeeper")
            .join("daemon.port")
    }

    pub fn try_send_open(paths: &[PathBuf]) -> bool {
        let pf = port_file();
        let Ok(port_str) = std::fs::read_to_string(&pf) else {
            return false;
        };
        let Ok(port) = port_str.trim().parse::<u16>() else {
            let _ = std::fs::remove_file(&pf);
            return false;
        };
        let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
            let _ = std::fs::remove_file(&pf);
            return false;
        };
        let Ok(mut line) = serde_json::to_string(&IpcMessage::Open(paths.to_vec())) else {
            return false;
        };
        line.push('\n');
        stream.write_all(line.as_bytes()).is_ok()
    }

    pub fn spawn_ipc_listener(on_open: impl Fn(Vec<PathBuf>) + Send + 'static) {
        let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else {
            log::warn!("Failed to bind Windows loopback IPC listener");
            return;
        };
        let Ok(addr) = listener.local_addr() else {
            return;
        };
        let pf = port_file();
        if let Some(parent) = pf.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&pf, addr.port().to_string());

        let _ = thread::Builder::new()
            .name("pp-ipc".to_string())
            .spawn(move || {
                for conn in listener.incoming().flatten() {
                    let reader = BufReader::new(conn);
                    for line in reader.lines().flatten() {
                        if let Ok(IpcMessage::Open(paths)) =
                            serde_json::from_str::<IpcMessage>(&line)
                        {
                            if !paths.is_empty() {
                                on_open(paths);
                            }
                        }
                    }
                }
            });
    }

    pub fn cleanup_socket() {
        let _ = std::fs::remove_file(port_file());
    }
}

pub use imp::{cleanup_socket, spawn_ipc_listener, try_send_open};
