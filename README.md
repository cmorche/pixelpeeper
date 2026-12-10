# PixelPeeper

A fast, minimalist, hardware-accelerated image viewer for **Fedora / Wayland** (KDE Plasma & Dolphin), inspired by ImageGlass.

## Features

- **Instant Launch & Low-Memory Multi-Window Daemon:** First invocation starts a lightweight daemon (`$XDG_RUNTIME_DIR/pixelpeeper.sock`); every subsequent image opens as an independent window in `<2 ms` sharing one GPU context and thread pool.
- **Hard Global Memory Budget:** Enforces a configurable **1.5 GB** LRU ceiling across all open windows (`~/.config/pixelpeeper/config.toml`), evicting lookahead caches and downsampling unfocused background windows before exceeding the cap.
- **Full Hardware Acceleration (AMD, NVIDIA, Intel):**
  - **GPU:** `wgpu` targeting **Vulkan** (`AMD RADV`, `NVIDIA Vulkan/NVK`, `Intel ANV`) with automatic **OpenGL/GLES** fallback.
  - **CPU SIMD:** Runtime-dispatched **AVX-512 / AVX2 / SSE4.1** Lanczos3 downscaling (`fast_image_resize`) and SIMD JPEG decoding (`zune-jpeg`).
- **Window Fit & High-Quality Scaling:** Opens images at exact `1:1` pixels when they fit on screen, or scales the window down proportionally with SIMD **Lanczos3** downscaling, **Catmull-Rom bicubic** upscaling (`100%–400%`), and crisp **nearest-neighbor** pixel inspection (`>=400%`).
- **5-Image Lookahead & Looping Animations:** Background worker pool pre-caches `[i+1..i+5]` and `[i-1]`, with looping animated **GIF** and **WebP** playback and automatic EXIF orientation.
- **Dolphin Folder Sort Integration:** Reads KDE Dolphin's active folder sort order (`user.kde.fm.viewproperties#1` xattr, `.directory`, and global Dolphin view properties) with natural-sort fallback.
- **Stacking `Ctrl+C` Clipboard:** Pressing `Ctrl+C` copies the image and stacks additional images on subsequent `Ctrl+C` presses (`text/uri-list` + `x-special/gnome-copied-files`, plus `image/png` for single PNG copies). Automatically resets when another application copies, or manually with `Ctrl+Shift+C`.

## Controls

| Input | Action |
| :--- | :--- |
| `Space` / `Right Arrow` / Click Right Half | Next image |
| `Left Arrow` / Click Left Half | Previous image |
| 2-Finger Left / Right Trackpad Swipe (at fit zoom) | Next / Previous image (Chromium-style hysteresis) |
| Mouse Scrollwheel / Trackpad Pinch / `Ctrl` + Scroll | Zoom toward cursor |
| Left-Click + Drag / 2-Finger Scroll (when zoomed in) | Pan image |
| `0` | Toggle fit-to-window / `100%` |
| `L` | Reveal current image selected in Dolphin (`FileManager1.ShowItems`) |
| `Ctrl+C` | Copy / stack image to Wayland clipboard |
| `Ctrl+Shift+C` | Clear clipboard stack |
| `Esc` | Close active window |

## Building & Installing (Fedora)

```bash
cargo build --release
mkdir -p ~/.local/bin ~/.local/share/applications
cp target/release/pixelpeeper ~/.local/bin/
cp pixelpeeper.desktop ~/.local/share/applications/
update-desktop-database ~/.local/share/applications
```

## Configuration

Optional configuration at `~/.config/pixelpeeper/config.toml`:

```toml
max_memory_mb = 1536
precache_ahead = 5
precache_behind = 1
max_screen_fraction = 0.90
max_animation_cache_mb = 128
swipe_threshold_px = 60.0
drag_threshold_px = 5.0
wheel_zoom_step = 1.15
gpu_preference = "high_performance" # "high_performance" | "low_power" | "auto"
```

## License

MIT
