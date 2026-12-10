use crate::platform::share::{ShareMode, ShareTarget};
use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use std::path::PathBuf;
use std::sync::OnceLock;

/// Actions selectable from the right-click context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    ToggleFullscreen,
    ToggleSlideshow,
    ToggleFitActual,
    RotateCW,
    CopyStack,
    ClearStack,
    RevealInExplorer,
    OpenShareMenu,
    BackToMainMenu,
    ShareTo(usize),
    MoveToTrash,
    CloseWindow,
}

#[derive(Clone)]
enum MenuEntry {
    Item {
        action: MenuAction,
        label: String,
        shortcut: String,
        checked: bool,
        danger: bool,
    },
    Separator,
}

static SYSTEM_FONT: OnceLock<Option<FontVec>> = OnceLock::new();

fn load_system_font() -> Option<&'static FontVec> {
    SYSTEM_FONT
        .get_or_init(|| {
            let mut candidates: Vec<PathBuf> = Vec::new();

            #[cfg(target_os = "linux")]
            {
                if let Ok(out) = std::process::Command::new("fc-match")
                    .args(["--format=%{file}", "sans-serif"])
                    .output()
                {
                    if out.status.success() {
                        let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                        if !p.is_empty() {
                            candidates.push(PathBuf::from(p));
                        }
                    }
                }
                for p in [
                    "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
                    "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
                    "/usr/share/fonts/inter/Inter-Regular.otf",
                    "/usr/share/fonts/inter/Inter-Regular.ttf",
                    "/usr/share/fonts/cantarell/Cantarell-Regular.otf",
                    "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
                    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
                ] {
                    candidates.push(PathBuf::from(p));
                }
            }

            #[cfg(target_os = "windows")]
            {
                for p in [
                    r"C:\Windows\Fonts\segoeui.ttf",
                    r"C:\Windows\Fonts\arial.ttf",
                ] {
                    candidates.push(PathBuf::from(p));
                }
            }

            for path in candidates {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Ok(font) = FontVec::try_from_vec(bytes) {
                        log::debug!("Loaded context menu system font: {}", path.display());
                        return Some(font);
                    }
                }
            }
            None
        })
        .as_ref()
}

fn measure_text(font: &FontVec, scale: PxScale, text: &str) -> f32 {
    let sf = font.as_scaled(scale);
    let mut width = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            width += sf.kern(p, gid);
        }
        width += sf.h_advance(gid);
        prev = Some(gid);
    }
    width
}

/// Self-contained, dark `16bit.io`-themed context menu rendered with the OS's
/// native sans-serif TrueType font (Noto Sans / Segoe UI) and composited on the GPU.
pub struct ContextMenu {
    pub open: bool,
    /// Top-left anchor in physical viewport pixels.
    pub pos: [f32; 2],
    pub width: u32,
    pub height: u32,
    pub hovered: Option<usize>,
    entries: Vec<MenuEntry>,
    row_rects: Vec<(u32, u32)>,
    pub dirty: bool,
    last_anchor: [f32; 2],
    last_viewport: [f32; 2],
    last_scale: f64,
    last_state: (bool, bool, bool, usize),
}

impl ContextMenu {
    pub fn new() -> Self {
        Self {
            open: false,
            pos: [0.0, 0.0],
            width: 0,
            height: 0,
            hovered: None,
            entries: Vec::new(),
            row_rects: Vec::new(),
            dirty: false,
            last_anchor: [0.0, 0.0],
            last_viewport: [960.0, 640.0],
            last_scale: 1.0,
            last_state: (false, false, false, 0),
        }
    }

    pub fn open_at(
        &mut self,
        cursor: [f32; 2],
        viewport: [f32; 2],
        scale_factor: f64,
        is_fullscreen: bool,
        is_slideshow: bool,
        is_zoomed_in: bool,
        clipboard_count: usize,
    ) {
        self.last_anchor = cursor;
        self.last_viewport = viewport;
        self.last_scale = scale_factor;
        self.last_state = (is_fullscreen, is_slideshow, is_zoomed_in, clipboard_count);

        self.entries = vec![
            MenuEntry::Item {
                action: MenuAction::ToggleFullscreen,
                label: "Fullscreen".into(),
                shortcut: "F11".into(),
                checked: is_fullscreen,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::ToggleSlideshow,
                label: "Slideshow (3s)".into(),
                shortcut: "S".into(),
                checked: is_slideshow,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::ToggleFitActual,
                label: if is_zoomed_in {
                    "Fit to Window".into()
                } else {
                    "Actual Size (100%)".into()
                },
                shortcut: "0".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::RotateCW,
                label: "Rotate 90° CW".into(),
                shortcut: "R".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                action: MenuAction::CopyStack,
                label: if clipboard_count == 0 {
                    "Copy Image".into()
                } else {
                    "Stack to Clipboard".into()
                },
                shortcut: "Ctrl+C".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::ClearStack,
                label: "Clear Clipboard Stack".into(),
                shortcut: "Ctrl+Shift+C".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::RevealInExplorer,
                label: "Reveal in File Manager".into(),
                shortcut: "L".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::OpenShareMenu,
                label: "Share To".into(),
                shortcut: "›".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Item {
                action: MenuAction::MoveToTrash,
                label: "Move to Trash".into(),
                shortcut: "Del".into(),
                checked: false,
                danger: true,
            },
            MenuEntry::Separator,
            MenuEntry::Item {
                action: MenuAction::CloseWindow,
                label: "Close Window".into(),
                shortcut: "Esc".into(),
                checked: false,
                danger: false,
            },
        ];

        self.layout(cursor, viewport, scale_factor);
    }

    pub fn open_share_submenu(&mut self, targets: &[ShareTarget]) {
        let mut entries = vec![
            MenuEntry::Item {
                action: MenuAction::BackToMainMenu,
                label: "‹ Back".into(),
                shortcut: "".into(),
                checked: false,
                danger: false,
            },
            MenuEntry::Separator,
        ];

        if targets.is_empty() {
            entries.push(MenuEntry::Item {
                action: MenuAction::CopyStack,
                label: "No share apps found".into(),
                shortcut: "Copy".into(),
                checked: false,
                danger: false,
            });
        } else {
            for (idx, t) in targets.iter().enumerate() {
                let hint = match t.mode {
                    ShareMode::DirectFile => "Send",
                    ShareMode::CopyAndFocus => "Copy + Open",
                };
                entries.push(MenuEntry::Item {
                    action: MenuAction::ShareTo(idx),
                    label: t.name.clone(),
                    shortcut: hint.into(),
                    checked: false,
                    danger: false,
                });
            }
        }

        self.entries = entries;
        self.layout(self.last_anchor, self.last_viewport, self.last_scale);
    }

    pub fn reopen_main(&mut self) {
        let (fs, ss, zoomed, clip) = self.last_state;
        self.open_at(
            self.last_anchor,
            self.last_viewport,
            self.last_scale,
            fs,
            ss,
            zoomed,
            clip,
        );
    }

    fn layout(&mut self, cursor: [f32; 2], viewport: [f32; 2], scale_factor: f64) {
        let s = (scale_factor.clamp(1.0, 2.5)) as f32;
        let font_px = 20.0 * s;
        let sc_px = 17.5 * s;
        let pad_left = 26.0 * s;
        let pad_right = 18.0 * s;
        let min_gap = 32.0 * s;

        let mut max_row_w = 220.0 * s;
        if let Some(font) = load_system_font() {
            let label_scale = PxScale::from(font_px);
            let sc_scale = PxScale::from(sc_px);
            for entry in &self.entries {
                if let MenuEntry::Item { label, shortcut, .. } = entry {
                    let lw = measure_text(font, label_scale, label);
                    let sw = if shortcut.is_empty() {
                        0.0
                    } else {
                        measure_text(font, sc_scale, shortcut) + min_gap
                    };
                    max_row_w = max_row_w.max(pad_left + lw + sw + pad_right);
                }
            }
        } else {
            max_row_w = 280.0 * s;
        }

        let width = (max_row_w.ceil() as u32).min((viewport[0] - 12.0).max(140.0) as u32);
        let pad_y = (7.0 * s).round() as u32;
        let row_h = (34.0 * s).round() as u32;
        let sep_h = (11.0 * s).round() as u32;

        self.row_rects.clear();
        let mut y = pad_y;
        for entry in &self.entries {
            match entry {
                MenuEntry::Item { .. } => {
                    self.row_rects.push((y, y + row_h));
                    y += row_h;
                }
                MenuEntry::Separator => {
                    self.row_rects.push((y, y + sep_h));
                    y += sep_h;
                }
            }
        }
        let height = y + pad_y;

        let max_x = (viewport[0] - width as f32 - 6.0).max(4.0);
        let max_y = (viewport[1] - height as f32 - 6.0).max(4.0);
        self.pos = [cursor[0].clamp(4.0, max_x), cursor[1].clamp(4.0, max_y)];
        self.width = width;
        self.height = height;
        self.hovered = None;
        self.open = true;
        self.dirty = true;
    }

    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            self.hovered = None;
            self.dirty = false;
        }
    }

    pub fn update_hover(&mut self, cursor: [f32; 2]) -> bool {
        if !self.open {
            return false;
        }
        let new_hover = self.hit_test_index(cursor);
        if new_hover != self.hovered {
            self.hovered = new_hover;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn click(&mut self, cursor: [f32; 2]) -> Option<MenuAction> {
        if !self.open {
            return None;
        }
        let idx = self.hit_test_index(cursor)?;
        let action = match self.entries.get(idx)? {
            MenuEntry::Item { action, .. } => Some(*action),
            MenuEntry::Separator => None,
        };
        if !matches!(action, Some(MenuAction::OpenShareMenu | MenuAction::BackToMainMenu)) {
            self.close();
        }
        action
    }

    pub fn contains(&self, cursor: [f32; 2]) -> bool {
        self.open
            && cursor[0] >= self.pos[0]
            && cursor[0] <= self.pos[0] + self.width as f32
            && cursor[1] >= self.pos[1]
            && cursor[1] <= self.pos[1] + self.height as f32
    }

    fn hit_test_index(&self, cursor: [f32; 2]) -> Option<usize> {
        if !self.contains(cursor) {
            return None;
        }
        let ly = (cursor[1] - self.pos[1]) as u32;
        for (i, (y0, y1)) in self.row_rects.iter().enumerate() {
            if ly >= *y0 && ly < *y1 {
                if matches!(self.entries[i], MenuEntry::Item { .. }) {
                    return Some(i);
                }
                return None;
            }
        }
        None
    }

    /// Rasterizes the menu into an anti-aliased RGBA8 buffer (`self.width × self.height`).
    pub fn rasterize(&mut self, scale_factor: f64) -> Vec<u8> {
        self.dirty = false;
        let w = self.width.max(1) as usize;
        let h = self.height.max(1) as usize;
        let mut buf = vec![0u8; w * h * 4];

        let bg = [15u8, 23, 36, 245]; // #0f1724
        let border = [42u8, 68, 93, 255]; // #2a445d
        let hover_bg = [26u8, 47, 68, 255]; // #1a2f44
        let mint = [62u8, 243, 194, 255]; // #3ef3c2
        let text_fg = [232u8, 241, 248, 255];
        let shortcut_fg = [126u8, 156, 182, 255];
        let danger_fg = [251u8, 113, 133, 255]; // #fb7185
        let sep_fg = [34u8, 54, 74, 255];

        let s = (scale_factor.clamp(1.0, 2.5)) as f32;
        let r = (7.0 * s).round() as i32;

        // Fill rounded panel background + crisp 1px border
        for y in 0..h {
            for x in 0..w {
                let dx = if (x as i32) < r {
                    r - x as i32
                } else if (x as i32) >= w as i32 - r {
                    x as i32 - (w as i32 - r - 1)
                } else {
                    0
                };
                let dy = if (y as i32) < r {
                    r - y as i32
                } else if (y as i32) >= h as i32 - r {
                    y as i32 - (h as i32 - r - 1)
                } else {
                    0
                };
                let dist_sq = dx * dx + dy * dy;
                if dist_sq > r * r {
                    continue;
                }
                let is_edge = x == 0
                    || y == 0
                    || x + 1 == w
                    || y + 1 == h
                    || dist_sq >= (r - 1) * (r - 1);
                put_px(&mut buf, w, x, y, if is_edge { border } else { bg });
            }
        }

        let font = load_system_font();
        let label_scale = PxScale::from(20.0 * s);
        let sc_scale = PxScale::from(17.5 * s);
        let pad_left = 26.0 * s;
        let pad_right = 18.0 * s;

        for (i, entry) in self.entries.iter().enumerate() {
            let (y0, y1) = self.row_rects[i];
            let y0 = y0 as usize;
            let y1 = y1 as usize;

            match entry {
                MenuEntry::Separator => {
                    let mid = (y0 + y1) / 2;
                    for x in 10..(w.saturating_sub(10)) {
                        put_px(&mut buf, w, x, mid, sep_fg);
                    }
                }
                MenuEntry::Item {
                    label,
                    shortcut,
                    checked,
                    danger,
                    ..
                } => {
                    if self.hovered == Some(i) {
                        for y in y0..y1.min(h.saturating_sub(1)) {
                            for x in 4..(w.saturating_sub(4)) {
                                put_px(&mut buf, w, x, y, hover_bg);
                            }
                            for x in 4..7.min(w) {
                                put_px(
                                    &mut buf,
                                    w,
                                    x,
                                    y,
                                    if *danger { danger_fg } else { mint },
                                );
                            }
                        }
                    }

                    // Active mint dot for toggled items (Fullscreen, Slideshow)
                    if *checked {
                        let dot_r = (3.0 * s).round() as isize;
                        let cx = (11.0 * s).round() as isize;
                        let cy = ((y0 + y1) / 2) as isize;
                        for dy in -dot_r..=dot_r {
                            for dx in -dot_r..=dot_r {
                                if dx * dx + dy * dy <= dot_r * dot_r {
                                    let px = cx + dx;
                                    let py = cy + dy;
                                    if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                                        put_px(&mut buf, w, px as usize, py as usize, mint);
                                    }
                                }
                            }
                        }
                    }

                    let fg = if *danger {
                        danger_fg
                    } else if *checked {
                        mint
                    } else {
                        text_fg
                    };

                    if let Some(f) = font {
                        let sf = f.as_scaled(label_scale);
                        let row_mid = (y0 + y1) as f32 * 0.5;
                        let baseline = row_mid + (sf.ascent() + sf.descent()) * 0.5 - 0.5;
                        draw_ttf_text(&mut buf, w, h, f, label_scale, pad_left, baseline, label, fg);

                        if !shortcut.is_empty() {
                            let sc_w = measure_text(f, sc_scale, shortcut);
                            let sc_sf = f.as_scaled(sc_scale);
                            let sc_baseline = row_mid + (sc_sf.ascent() + sc_sf.descent()) * 0.5 - 0.5;
                            let sc_x = (w as f32 - pad_right - sc_w).max(pad_left);
                            draw_ttf_text(
                                &mut buf,
                                w,
                                h,
                                f,
                                sc_scale,
                                sc_x,
                                sc_baseline,
                                shortcut,
                                shortcut_fg,
                            );
                        }
                    }
                }
            }
        }

        buf
    }
}

fn draw_ttf_text(
    buf: &mut [u8],
    w: usize,
    h: usize,
    font: &FontVec,
    scale: PxScale,
    x0: f32,
    baseline_y: f32,
    text: &str,
    color: [u8; 4],
) {
    let sf = font.as_scaled(scale);
    let mut cursor_x = x0;
    let mut prev = None;

    for ch in text.chars() {
        let gid = font.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += sf.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, ab_glyph::point(cursor_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as usize) < w && (py as usize) < h {
                    blend_px(buf, w, px as usize, py as usize, color, cov);
                }
            });
        }
        cursor_x += sf.h_advance(gid);
        prev = Some(gid);
    }
}

fn put_px(buf: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 4]) {
    let idx = (y * w + x) * 4;
    if idx + 3 < buf.len() {
        buf[idx..idx + 4].copy_from_slice(&c);
    }
}

fn blend_px(buf: &mut [u8], w: usize, x: usize, y: usize, fg: [u8; 4], cov: f32) {
    let a = (cov.clamp(0.0, 1.0) * (fg[3] as f32 / 255.0)).clamp(0.0, 1.0);
    if a <= 0.001 {
        return;
    }
    let idx = (y * w + x) * 4;
    if idx + 3 >= buf.len() {
        return;
    }
    let inv = 1.0 - a;
    buf[idx] = (fg[0] as f32 * a + buf[idx] as f32 * inv).round() as u8;
    buf[idx + 1] = (fg[1] as f32 * a + buf[idx + 1] as f32 * inv).round() as u8;
    buf[idx + 2] = (fg[2] as f32 * a + buf[idx + 2] as f32 * inv).round() as u8;
    buf[idx + 3] = ((a + (buf[idx + 3] as f32 / 255.0) * inv).min(1.0) * 255.0).round() as u8;
}
