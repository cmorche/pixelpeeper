use crate::platform::share::{ShareMode, ShareTarget};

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

/// Self-contained, zero-dependency dark `16bit.io`-themed context menu rendered
/// into a crisp RGBA8 bitmap and composited on the GPU.
pub struct ContextMenu {
    pub open: bool,
    /// Top-left anchor in physical viewport pixels.
    pub pos: [f32; 2],
    pub width: u32,
    pub height: u32,
    pub hovered: Option<usize>,
    entries: Vec<MenuEntry>,
    row_rects: Vec<(u32, u32)>, // (y_start, y_end) in local menu pixels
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
                label: "Rotate 90 CW".into(),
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
                shortcut: "Ctrl+Sh+C".into(),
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
                shortcut: ">".into(),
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
                label: "< Back".into(),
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
                    ShareMode::CopyAndFocus => "Copy+Open",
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
        let width = (272.0 * s).round() as u32;
        let pad_y = (6.0 * s).round() as u32;
        let row_h = (28.0 * s).round() as u32;
        let sep_h = (9.0 * s).round() as u32;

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

        // Clamp inside viewport bounds so the menu never clips off-screen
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

    /// Rasterizes the menu into an RGBA8 buffer (`self.width × self.height`).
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
        let shortcut_fg = [122u8, 152, 178, 255];
        let danger_fg = [251u8, 113, 133, 255]; // #fb7185
        let sep_fg = [34u8, 54, 74, 255];

        // Fill rounded panel background + 1px border
        let r = 6i32;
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
                let px = if is_edge { border } else { bg };
                put_px(&mut buf, w, x, y, px);
            }
        }

        let font_scale = (scale_factor.round() as usize).clamp(1, 3) + 1; // 2x at 100%, 3x at 150-200%
        let glyph_w = 5 * font_scale;
        let glyph_h = 7 * font_scale;
        let step_x = 6 * font_scale;
        let pad_x = (14.0 * scale_factor.clamp(1.0, 2.5)) as usize;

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
                    let is_hovered = self.hovered == Some(i);
                    if is_hovered {
                        for y in y0..y1.min(h.saturating_sub(1)) {
                            for x in 4..(w.saturating_sub(4)) {
                                put_px(&mut buf, w, x, y, hover_bg);
                            }
                            for x in 4..7.min(w) {
                                put_px(&mut buf, w, x, y, if *danger { danger_fg } else { mint });
                            }
                        }
                    }

                    let text_y = y0 + (y1.saturating_sub(y0).saturating_sub(glyph_h)) / 2;

                    // Active mint dot indicator for toggled options (Fullscreen, Slideshow)
                    if *checked {
                        let dot_r = (font_scale + 1).min(4);
                        let cx = pad_x / 2 + 2;
                        let cy = (y0 + y1) / 2;
                        for dy in 0..=(dot_r * 2) {
                            for dx in 0..=(dot_r * 2) {
                                let ox = dx as isize - dot_r as isize;
                                let oy = dy as isize - dot_r as isize;
                                if ox * ox + oy * oy <= (dot_r * dot_r) as isize {
                                    let px_x = (cx as isize + ox).max(0) as usize;
                                    let px_y = (cy as isize + oy).max(0) as usize;
                                    if px_x < w && px_y < h {
                                        put_px(&mut buf, w, px_x, px_y, mint);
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
                    draw_text(&mut buf, w, h, pad_x + 6, text_y, label, font_scale, fg);

                    // Right-aligned shortcut hint
                    let sc_w = shortcut.len().saturating_mul(step_x).saturating_sub(font_scale);
                    if w > sc_w + pad_x + glyph_w {
                        let sc_x = w - pad_x - sc_w;
                        draw_text(&mut buf, w, h, sc_x, text_y, shortcut, font_scale, shortcut_fg);
                    }
                }
            }
        }

        buf
    }
}

fn put_px(buf: &mut [u8], w: usize, x: usize, y: usize, c: [u8; 4]) {
    let idx = (y * w + x) * 4;
    if idx + 3 < buf.len() {
        buf[idx..idx + 4].copy_from_slice(&c);
    }
}

fn draw_text(
    buf: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    scale: usize,
    color: [u8; 4],
) {
    let mut cx = x0;
    for ch in text.chars() {
        let rows = glyph_5x7(ch);
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = cx + rx * scale + sx;
                            let py = y0 + ry * scale + sy;
                            if px < w && py < h {
                                put_px(buf, w, px, py, color);
                            }
                        }
                    }
                }
            }
        }
        cx += 6 * scale;
    }
}

/// Compact 5x7 crisp bitmap font for menu labels & shortcut hints.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '%' => [0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '>' => [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08],
        _ => [0x00; 7],
    }
}
