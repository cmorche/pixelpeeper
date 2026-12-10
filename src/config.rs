use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Global configuration for PixelPeeper (~/.config/pixelpeeper/config.toml).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Hard global memory cap in megabytes across all open windows & caches.
    /// Default: 1536 MB (1.5 GB).
    pub max_memory_mb: usize,

    /// Number of images to pre-cache ahead of the active image.
    pub precache_ahead: usize,

    /// Number of images to keep warm behind the active image.
    pub precache_behind: usize,

    /// Maximum fraction of monitor work-area width/height used when fitting large images.
    pub max_screen_fraction: f64,

    /// Maximum decoded animation footprint (MB) to keep all frames cached in RAM.
    /// Larger animations stream frames through a small ring buffer to respect max_memory_mb.
    pub max_animation_cache_mb: usize,

    /// Horizontal pixel threshold for Chromium-style 2-finger trackpad swipe.
    pub swipe_threshold_px: f64,

    /// Minimum mouse drag distance (px) before a click becomes a pan instead of advancing.
    pub drag_threshold_px: f64,

    /// Zoom multiplier per mouse scrollwheel detent.
    pub wheel_zoom_step: f32,

    /// Slideshow advance interval in seconds (toggled via S or right-click menu).
    pub slideshow_interval_secs: f64,

    /// Preferred GPU power profile: "high_performance", "low_power", or "auto".
    pub gpu_preference: String,

    /// Share menu app names hidden by right-clicking them in the Share To submenu.
    pub hidden_share_apps: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            max_memory_mb: 1536, // 1.5 GB
            precache_ahead: 5,
            precache_behind: 1,
            max_screen_fraction: 0.90,
            max_animation_cache_mb: 128,
            swipe_threshold_px: 60.0,
            drag_threshold_px: 5.0,
            wheel_zoom_step: 1.15,
            slideshow_interval_secs: 3.0,
            gpu_preference: "high_performance".to_string(),
            hidden_share_apps: Vec::new(),
        }
    }
}

impl Config {
    pub fn max_memory_bytes(&self) -> usize {
        self.max_memory_mb.saturating_mul(1024 * 1024)
    }

    pub fn max_animation_cache_bytes(&self) -> usize {
        self.max_animation_cache_mb.saturating_mul(1024 * 1024)
    }

    pub fn config_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("pixelpeeper").join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Config>(&text) {
                Ok(cfg) => cfg,
                Err(e) => {
                    log::warn!("Failed to parse {}: {e}; using defaults", path.display());
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = toml::to_string_pretty(self) {
            let _ = fs::write(&path, text);
        }
    }
}
