# PixelPeeper

A fast, minimalist, hardware-accelerated image viewer for **Linux (Fedora / Wayland / KDE Plasma)** and **Windows 10/11**, inspired by ImageGlass.

## Features

- **Instant Launch & Low-Memory Multi-Window Daemon:** First launch starts a lightweight daemon (`$XDG_RUNTIME_DIR/pixelpeeper.sock` on Linux, localhost loopback port on Windows); subsequent images open as independent windows in `<2 ms` sharing one GPU context and thread pool.
- **Hard Global Memory Budget:** Enforces a configurable **768 MB** LRU ceiling across all open windows (`~/.config/pixelpeeper/config.toml`), evicting lookahead caches and downsampling unfocused background windows before exceeding the cap.
- **Full Hardware Acceleration (AMD, NVIDIA, Intel):**
  - **GPU:** `wgpu` targeting **Vulkan** (Linux) and **DirectX 12 / Vulkan** (Windows) with automatic OpenGL/GLES fallback.
  - **CPU SIMD:** Runtime-dispatched **AVX-512 / AVX2 / SSE4.1** Lanczos3 downscaling (`fast_image_resize`) with 80 ms resize debounce, plus SIMD JPEG decoding (`zune-jpeg`).
- **Wide Format & Animation Support:** Pure-Rust decoding for **PNG, JPEG, WebP (static & looping animated), GIF (looping animated), AVIF, JPEG-XL (JXL), SVG, BMP, TIFF, ICO, and QOI** with automatic EXIF orientation.
- **Window Fit & Multi-Tier Scaling:** Opens images at exact `1:1` pixels when they fit on screen, or scales the window proportionally with SIMD **Lanczos3** downscaling, **Catmull-Rom bicubic** upscaling (`100%–400%`), and crisp **nearest-neighbor** pixel inspection (`>=400%`).
- **Dolphin Folder Sort Integration:** Reads KDE Plasma 6 Dolphin's active folder sort order (`user.kde.fm.viewproperties#1` xattr, `.directory`, and global view properties) with natural-sort fallback, and displays file size & modification date in the titlebar.
- **Right-Click GPU Context Menu & Share To:** Uses your system sans-serif font (**Noto Sans** / **Segoe UI**) with Fullscreen, Slideshow, Rotate 90° CW, Move to Trash (with confirmation modal + session checkbox + `Ctrl+Z` undo), and **Share To >** auto-detecting & launching installed apps (Signal, Telegram, LocalSend, Discord, Vesktop, KDE Connect, Slack, GIMP, Krita, browsers; right-click any app to hide it).
- **Stacking `Ctrl+C` Clipboard:** First `Ctrl+C` publishes pure `image/png` (compatible with strict Flatpak sandboxes like Signal); subsequent `Ctrl+C` presses stack `text/uri-list` + `x-special/gnome-copied-files` (`CF_HDROP` on Windows). Auto-resets when another app copies, or manually via `Ctrl+Shift+C`.

## Controls

| Input | Action |
| :--- | :--- |
| `Space` / `Right Arrow` / Click Right Half | Next image |
| `Left Arrow` / Click Left Half | Previous image |
| 2-Finger Left / Right Trackpad Swipe (at fit zoom) | Next / Previous image (Chromium-style hysteresis) |
| Pinch / 2-Finger Vertical Scroll / Scrollwheel / `Ctrl` + Scroll | Zoom toward cursor (native Wayland `zwp_pointer_gestures_v1` pinch) |
| Left-Click + Drag | Move window (at fit zoom) or 2D pan (when zoomed in) |
| Right-Click | Context menu (right-click an app in **Share To** to hide it) |
| `F11` or `F` / `S` / `R` / `0` | Fullscreen / Slideshow (3s) / Rotate 90° CW / Toggle Fit & `100%` |
| `L` | Reveal current image selected in Dolphin / Windows Explorer |
| `Ctrl+C` / `Ctrl+Shift+C` | Copy or stack image / Clear clipboard stack |
| `Del` / `Ctrl+Z` | Move to Trash (with confirmation) / Undo most recent delete |
| `Esc` | Close active dialog/menu, or close active window |

## Flatpak Sandboxing Notes (Signal Multi-Image Paste)

Single `Ctrl+C` (and **Share To → Signal**) streams raw `image/png` bytes directly over Wayland so it works inside strict Flatpak sandboxes without filesystem permissions. Pasting a **stack of 2+ images** uses `text/uri-list` (`file://` paths). Because Flatpak Signal defaults to `filesystems=/run/media;` only, grant read-only (`:ro`) access to your image folders and restart Signal to paste stacked batches:

```bash
# Option A: Pictures & Downloads only (most restrictive)
flatpak override --user --filesystem=xdg-pictures:ro --filesystem=xdg-download:ro org.signal.Signal && flatpak kill org.signal.Signal

# Option B: Any folder in your home directory (read-only)
flatpak override --user --filesystem=home:ro org.signal.Signal && flatpak kill org.signal.Signal
```

## Building & Installing (Fedora / Linux)

```bash
cargo build --release
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor/scalable/apps
cp target/release/pixelpeeper ~/.local/bin/
cp pixelpeeper.desktop ~/.local/share/applications/
cp assets/pixelpeeper.svg ~/.local/share/icons/hicolor/scalable/apps/
update-desktop-database ~/.local/share/applications
xdg-mime default pixelpeeper.desktop image/png image/jpeg image/webp image/gif image/bmp image/tiff image/avif image/jxl image/svg+xml
```

## Configuration

Optional configuration at `~/.config/pixelpeeper/config.toml` (Linux) or `%APPDATA%\pixelpeeper\config.toml` (Windows):

```toml
max_memory_mb = 768
precache_ahead = 5
precache_behind = 1
max_screen_fraction = 0.90
max_animation_cache_mb = 128
swipe_threshold_px = 60.0
drag_threshold_px = 5.0
wheel_zoom_step = 1.15
slideshow_interval_secs = 3.0
gpu_preference = "high_performance" # "high_performance" | "low_power" | "auto"
hidden_share_apps = []
```

## License

MIT
