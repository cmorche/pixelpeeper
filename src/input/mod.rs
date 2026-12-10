pub mod swipe;

use winit::keyboard::ModifiersState;

/// Per-window camera & pointer state (zoom, pan, drag-vs-click detection).
pub struct ViewState {
    /// Current zoom factor relative to native image pixels (1.0 = 100%).
    pub zoom: f32,
    /// Fit-to-window zoom factor for the current viewport & image size.
    pub fit_zoom: f32,
    /// Pan offset in physical pixels from viewport center.
    pub pan: [f32; 2],
    /// Current cursor position in physical pixels.
    pub cursor_pos: [f32; 2],
    /// Left mouse button press origin for distinguishing quick-click vs click-drag pan.
    pub press_origin: Option<[f32; 2]>,
    pub last_drag_pos: Option<[f32; 2]>,
    pub dragged: bool,
    pub modifiers: ModifiersState,
}

impl ViewState {
    pub fn new() -> Self {
        Self {
            zoom: 1.0,
            fit_zoom: 1.0,
            pan: [0.0, 0.0],
            cursor_pos: [0.0, 0.0],
            press_origin: None,
            last_drag_pos: None,
            dragged: false,
            modifiers: ModifiersState::empty(),
        }
    }

    pub fn is_zoomed_in(&self) -> bool {
        self.zoom > self.fit_zoom * 1.02
    }

    pub fn reset_to_fit(&mut self, viewport: [f32; 2], image_size: [f32; 2]) {
        self.fit_zoom = compute_fit_zoom(viewport, image_size);
        self.zoom = self.fit_zoom;
        self.pan = [0.0, 0.0];
    }

    pub fn update_fit_zoom(&mut self, viewport: [f32; 2], image_size: [f32; 2]) {
        let was_at_fit = !self.is_zoomed_in();
        self.fit_zoom = compute_fit_zoom(viewport, image_size);
        if was_at_fit {
            self.zoom = self.fit_zoom;
            self.pan = [0.0, 0.0];
        } else {
            self.clamp_pan(viewport, image_size);
        }
    }

    /// Zooms by `factor` anchored at the current cursor position so the pixel
    /// under the cursor stays stationary.
    pub fn zoom_at_cursor(&mut self, factor: f32, viewport: [f32; 2], image_size: [f32; 2]) {
        let old_zoom = self.zoom;
        let min_zoom = (self.fit_zoom * 0.25).min(0.1);
        let max_zoom = 32.0;
        let new_zoom = (old_zoom * factor).clamp(min_zoom, max_zoom);
        if (new_zoom - old_zoom).abs() < 1e-5 {
            return;
        }

        let ratio = new_zoom / old_zoom;
        let vp_center = [viewport[0] * 0.5, viewport[1] * 0.5];
        let cursor_rel = [
            self.cursor_pos[0] - vp_center[0],
            self.cursor_pos[1] - vp_center[1],
        ];

        self.pan[0] = cursor_rel[0] - (cursor_rel[0] - self.pan[0]) * ratio;
        self.pan[1] = cursor_rel[1] - (cursor_rel[1] - self.pan[1]) * ratio;
        self.zoom = new_zoom;
        self.clamp_pan(viewport, image_size);
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32, viewport: [f32; 2], image_size: [f32; 2]) {
        self.pan[0] += dx;
        self.pan[1] += dy;
        self.clamp_pan(viewport, image_size);
    }

    pub fn clamp_pan(&mut self, viewport: [f32; 2], image_size: [f32; 2]) {
        let disp_w = image_size[0] * self.zoom;
        let disp_h = image_size[1] * self.zoom;

        if disp_w <= viewport[0] {
            self.pan[0] = 0.0;
        } else {
            let max_x = (disp_w - viewport[0]) * 0.5;
            self.pan[0] = self.pan[0].clamp(-max_x, max_x);
        }

        if disp_h <= viewport[1] {
            self.pan[1] = 0.0;
        } else {
            let max_y = (disp_h - viewport[1]) * 0.5;
            self.pan[1] = self.pan[1].clamp(-max_y, max_y);
        }
    }

    /// Selects GPU filter mode:
    /// 0 = bilinear (Lanczos3-prescaled or downscaled)
    /// 1 = Catmull-Rom bicubic (100% < zoom < 400%)
    /// 2 = nearest-neighbor pixel grid (>= 400% zoom)
    pub fn filter_mode(&self) -> u32 {
        if self.zoom >= 4.0 {
            2
        } else if self.zoom > 1.02 {
            1
        } else {
            0
        }
    }
}

pub fn compute_fit_zoom(viewport: [f32; 2], image_size: [f32; 2]) -> f32 {
    if image_size[0] <= 0.0 || image_size[1] <= 0.0 || viewport[0] <= 0.0 || viewport[1] <= 0.0 {
        return 1.0;
    }
    let sx = viewport[0] / image_size[0];
    let sy = viewport[1] / image_size[1];
    sx.min(sy).min(1.0)
}
