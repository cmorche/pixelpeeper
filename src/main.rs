#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod config;
mod daemon;
mod folder;
mod image;
mod input;
mod platform;
mod render;

use crate::config::Config;
use crate::daemon::PixelPeeperApp;
use crate::daemon::ipc;
use std::path::PathBuf;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|p| p.exists())
        .map(|p| std::fs::canonicalize(&p).unwrap_or(p))
        .collect();

    if paths.is_empty() {
        eprintln!("Usage: pixelpeeper <image_path> [more_image_paths...]");
        std::process::exit(1);
    }

    // Fast path: if a PixelPeeper daemon is already running, forward via Unix socket (<2 ms)
    if ipc::try_send_open(&paths) {
        return;
    }

    let config = Config::load();
    if let Err(err) = PixelPeeperApp::run(config, paths) {
        log::error!("{err}");
        std::process::exit(1);
    }
}
