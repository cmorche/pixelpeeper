pub mod ipc;

use crate::config::Config;
use crate::folder::meta::format_file_meta;
use crate::folder::{FolderListing, scan_folder_for_file};
use crate::image::cache::{DecodeReady, GlobalImageCache};
use crate::image::decode::DecodedImage;
use crate::image::scaler::resize_lanczos3;
use crate::input::ViewState;
use crate::input::swipe::{SwipeAction, SwipeRecognizer};
use crate::platform::clipboard::StackingClipboard;
use crate::platform::filemanager::{
    DeletedRecord, move_to_trash, restore_from_trash, reveal_in_file_manager,
};
use crate::platform::share::{ShareMode, ShareTarget, discover_share_targets, launch_share_target};
use crate::platform::wayland_pinch::{PinchListenerHandle, spawn_wayland_pinch_listener};
use crate::render::menu::{ConfirmDialog, ContextMenu, DialogOutcome, MenuAction};
use crate::render::{GpuContext, ShaderUniforms, compute_window_fit_physical};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
#[cfg(target_os = "linux")]
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Fullscreen, Icon, Window, WindowAttributes, WindowId};

fn load_embedded_window_icon() -> Option<Icon> {
    let svg_bytes = include_bytes!("../../assets/pixelpeeper.svg");
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opts).ok()?;
    let size = tree.size();
    let dim = 64u32;
    let sx = dim as f32 / size.width().max(1.0);
    let sy = dim as f32 / size.height().max(1.0);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(dim, dim)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(sx, sy),
        &mut pixmap.as_mut(),
    );
    Icon::from_rgba(pixmap.take(), dim, dim).ok()
}

#[derive(Debug)]
pub enum AppEvent {
    OpenPaths(Vec<PathBuf>),
    ImageDecoded(DecodeReady),
    PinchZoom(f32),
}

struct GpuSurfaceState {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: Option<wgpu::BindGroup>,
    img_texture: Option<wgpu::Texture>,
    menu_texture: wgpu::Texture,
    /// True if currently uploaded texture is Lanczos3-prescaled to viewport size.
    uploaded_is_prescaled: bool,
    uploaded_dims: (u32, u32),
}

struct ViewerWindow {
    // IMPORTANT: `gpu` MUST be declared before `window` so wgpu::Surface is dropped
    // before the Wayland wl_surface owned by winit::Window.
    gpu: GpuSurfaceState,
    window: Arc<Window>,
    folder: FolderListing,
    generation: Arc<AtomicU64>,
    current_image: Option<Arc<DecodedImage>>,
    frame_index: usize,
    next_frame_at: Option<Instant>,
    slideshow_next_at: Option<Instant>,
    lanczos_settle_at: Option<Instant>,
    context_menu: ContextMenu,
    confirm_dialog: ConfirmDialog,
    view: ViewState,
    swipe: SwipeRecognizer,
    focused: bool,
    status_flash: Option<(String, Instant)>,
    last_fitted_path: Option<PathBuf>,
}

impl ViewerWindow {
    fn current_path(&self) -> &PathBuf {
        &self.folder.files[self.folder.current_index]
    }

    fn viewport_f32(&self) -> [f32; 2] {
        [
            self.gpu.config.width.max(1) as f32,
            self.gpu.config.height.max(1) as f32,
        ]
    }

    fn image_size_f32(&self) -> [f32; 2] {
        if let Some(img) = &self.current_image {
            [img.width.max(1) as f32, img.height.max(1) as f32]
        } else {
            self.viewport_f32()
        }
    }

    fn update_title(&self, clipboard_count: usize) {
        let path = self.current_path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("PixelPeeper");
        let idx = self.folder.current_index + 1;
        let total = self.folder.files.len();
        let zoom_pct = (self.view.zoom * 100.0).round() as u32;

        let mut title = format!("{name} — [{idx}/{total}] — {zoom_pct}%");
        if let Some((size_str, mtime_str)) = format_file_meta(path) {
            if mtime_str.is_empty() {
                title.push_str(&format!(" — {size_str}"));
            } else {
                title.push_str(&format!(" — {size_str} — {mtime_str}"));
            }
        }
        if self.slideshow_next_at.is_some() {
            title.push_str("  •  [Slideshow]");
        }
        if let Some((msg, until)) = &self.status_flash {
            if Instant::now() < *until {
                title.push_str(&format!("  •  {msg}"));
            }
        } else if clipboard_count > 0 {
            title.push_str(&format!("  •  [Stacked: {clipboard_count}]"));
        }
        self.window.set_title(&title);
    }

    fn rebuild_bind_group(&mut self, gpu_ctx: &GpuContext) {
        let Some(img_tex) = &self.gpu.img_texture else {
            return;
        };
        let img_view = img_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let menu_view = self
            .gpu
            .menu_texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = gpu_ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pp-frame-bg"),
            layout: &gpu_ctx.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.gpu.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&img_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&gpu_ctx.linear_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&gpu_ctx.nearest_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&menu_view),
                },
            ],
        });
        self.gpu.bind_group = Some(bind_group);
    }

    fn sync_menu_texture(&mut self, gpu_ctx: &GpuContext) {
        if self.confirm_dialog.open && self.confirm_dialog.dirty {
            let rgba = self.confirm_dialog.rasterize(self.window.scale_factor());
            self.gpu.menu_texture = gpu_ctx.upload_rgba_texture(
                self.confirm_dialog.width,
                self.confirm_dialog.height,
                &rgba,
            );
            self.rebuild_bind_group(gpu_ctx);
        } else if self.context_menu.open && self.context_menu.dirty {
            let rgba = self.context_menu.rasterize(self.window.scale_factor());
            self.gpu.menu_texture =
                gpu_ctx.upload_rgba_texture(self.context_menu.width, self.context_menu.height, &rgba);
            self.rebuild_bind_group(gpu_ctx);
        }
    }

    fn upload_current_frame(&mut self, gpu_ctx: &GpuContext, force_full_res: bool) {
        let Some(img) = &self.current_image else {
            return;
        };
        let frame_idx = self.frame_index % img.frames.len();
        let frame = &img.frames[frame_idx];

        let vp = self.viewport_f32();
        let target_w = (img.width as f32 * self.view.zoom).round().max(1.0) as u32;
        let target_h = (img.height as f32 * self.view.zoom).round().max(1.0) as u32;

        // Use SIMD Lanczos3 downscaling for crisp static images displayed below 100%
        let use_lanczos = !force_full_res
            && !img.is_animated()
            && self.view.zoom < 0.99
            && target_w < img.width
            && target_h < img.height
            && target_w <= vp[0] as u32 + 4
            && target_h <= vp[1] as u32 + 4;

        let (tex, prescaled, dims) = if use_lanczos {
            if let Some(scaled) =
                resize_lanczos3(&frame.rgba, img.width, img.height, target_w, target_h)
            {
                (
                    gpu_ctx.upload_rgba_texture(target_w, target_h, &scaled),
                    true,
                    (target_w, target_h),
                )
            } else {
                (
                    gpu_ctx.upload_rgba_texture(img.width, img.height, &frame.rgba),
                    false,
                    (img.width, img.height),
                )
            }
        } else {
            (
                gpu_ctx.upload_rgba_texture(img.width, img.height, &frame.rgba),
                false,
                (img.width, img.height),
            )
        };

        self.gpu.img_texture = Some(tex);
        self.gpu.uploaded_is_prescaled = prescaled;
        self.gpu.uploaded_dims = dims;
        self.rebuild_bind_group(gpu_ctx);
    }

    fn apply_window_fit(&mut self, config: &Config) {
        let Some(img) = &self.current_image else {
            return;
        };

        if self.window.is_maximized() || self.window.fullscreen().is_some() {
            let vp = self.viewport_f32();
            self.view.reset_to_fit(vp, [img.width as f32, img.height as f32]);
            return;
        }

        let (mon_w, mon_h) = self
            .window
            .current_monitor()
            .or_else(|| self.window.primary_monitor())
            .or_else(|| self.window.available_monitors().next())
            .map(|m| {
                let s = m.size();
                (s.width, s.height)
            })
            .unwrap_or((1920, 1080));

        let (win_w, win_h, _fit_zoom) = compute_window_fit_physical(
            img.width,
            img.height,
            mon_w,
            mon_h,
            config.max_screen_fraction,
        );

        let _ = self
            .window
            .request_inner_size(PhysicalSize::new(win_w, win_h));
        // Fit against the actual current surface dimensions until Wayland sends Resized
        let vp = self.viewport_f32();
        self.view.reset_to_fit(vp, [img.width as f32, img.height as f32]);
    }

    fn render(&mut self, gpu_ctx: &GpuContext) {
        // Keep swapchain surface strictly synced with actual Wayland window size so KWin never stretches it
        let actual = self.window.inner_size();
        if actual.width > 0
            && actual.height > 0
            && (actual.width != self.gpu.config.width || actual.height != self.gpu.config.height)
        {
            self.gpu.config.width = actual.width;
            self.gpu.config.height = actual.height;
            self.gpu
                .surface
                .configure(&gpu_ctx.device, &self.gpu.config);
            let vp = self.viewport_f32();
            let img_sz = self.image_size_f32();
            self.view.update_fit_zoom(vp, img_sz);
            self.upload_current_frame(gpu_ctx, self.view.zoom >= 0.99);
        }

        self.sync_menu_texture(gpu_ctx);

        let Some(bind_group) = &self.gpu.bind_group else {
            return;
        };

        let menu_rect = if self.confirm_dialog.open {
            [
                self.confirm_dialog.pos[0],
                self.confirm_dialog.pos[1],
                self.confirm_dialog.width as f32,
                self.confirm_dialog.height as f32,
            ]
        } else if self.context_menu.open {
            [
                self.context_menu.pos[0],
                self.context_menu.pos[1],
                self.context_menu.width as f32,
                self.context_menu.height as f32,
            ]
        } else {
            [0.0; 4]
        };

        let uniforms = ShaderUniforms {
            viewport_size: self.viewport_f32(),
            image_size: self.image_size_f32(),
            pan_offset: self.view.pan,
            zoom: self.view.zoom,
            filter_mode: self.view.filter_mode(),
            swipe_progress: self.swipe.progress(),
            _pad: [0.0; 3],
            menu_rect,
        };
        gpu_ctx
            .queue
            .write_buffer(&self.gpu.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let frame = match self.gpu.surface.get_current_texture() {
            Ok(f) => f,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.gpu
                    .surface
                    .configure(&gpu_ctx.device, &self.gpu.config);
                return;
            }
            Err(wgpu::SurfaceError::OutOfMemory) => {
                log::error!("GPU surface out of memory");
                return;
            }
            Err(_) => return,
        };

        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = gpu_ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("pp-encoder"),
            });

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pp-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.09,
                            g: 0.09,
                            b: 0.10,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
            });
            rpass.set_pipeline(&self.gpu.pipeline);
            rpass.set_bind_group(0, bind_group, &[]);
            rpass.draw(0..3, 0..1);
        }

        gpu_ctx.queue.submit(std::iter::once(encoder.finish()));
        frame.present();
    }
}

pub struct PixelPeeperApp {
    config: Config,
    initial_paths: Vec<PathBuf>,
    // IMPORTANT: `windows` MUST be declared before `gpu` so surfaces drop before device/instance.
    windows: HashMap<WindowId, ViewerWindow>,
    gpu: Option<GpuContext>,
    cache: Arc<GlobalImageCache>,
    clipboard: StackingClipboard,
    share_targets: Vec<ShareTarget>,
    skip_delete_confirm: bool,
    undo_stack: Vec<DeletedRecord>,
    proxy: EventLoopProxy<AppEvent>,
    pinch_handle: Option<PinchListenerHandle>,
}

impl PixelPeeperApp {
    pub fn run(config: Config, initial_paths: Vec<PathBuf>) -> Result<(), String> {
        let event_loop = EventLoop::<AppEvent>::with_user_event()
            .build()
            .map_err(|e| format!("Failed to create Wayland event loop: {e}"))?;
        let proxy = event_loop.create_proxy();

        let decode_proxy = proxy.clone();
        let cache = Arc::new(GlobalImageCache::new(
            config.max_memory_bytes(),
            config.max_animation_cache_bytes(),
            move |ready| {
                let _ = decode_proxy.send_event(AppEvent::ImageDecoded(ready));
            },
        ));

        let ipc_proxy = proxy.clone();
        ipc::spawn_ipc_listener(move |paths| {
            let _ = ipc_proxy.send_event(AppEvent::OpenPaths(paths));
        });

        let share_targets = discover_share_targets(&config.hidden_share_apps);
        let mut app = Self {
            config,
            initial_paths,
            gpu: None,
            cache,
            clipboard: StackingClipboard::new(),
            windows: HashMap::new(),
            share_targets,
            skip_delete_confirm: false,
            undo_stack: Vec::new(),
            proxy,
            pinch_handle: None,
        };

        let res = event_loop
            .run_app(&mut app)
            .map_err(|e| format!("Event loop error: {e}"));
        ipc::cleanup_socket();
        res
    }

    fn open_window(&mut self, event_loop: &ActiveEventLoop, path: PathBuf) {
        let folder = scan_folder_for_file(&path);

        // Probe image header (<0.2 ms) so the window spawns at the exact aspect ratio on Frame 0
        let (mon_w, mon_h) = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .map(|m| {
                let s = m.size();
                (s.width, s.height)
            })
            .unwrap_or((1920, 1080));

        let init_size = if let Ok((iw, ih)) = ::image::image_dimensions(&path) {
            let (w, h, _) = compute_window_fit_physical(
                iw,
                ih,
                mon_w,
                mon_h,
                self.config.max_screen_fraction,
            );
            PhysicalSize::new(w, h)
        } else {
            PhysicalSize::new(960u32, 640u32)
        };

        let mut attrs = WindowAttributes::default()
            .with_title("PixelPeeper")
            .with_inner_size(init_size)
            .with_window_icon(load_embedded_window_icon());

        #[cfg(target_os = "linux")]
        {
            // Match pixelpeeper.desktop so KWin/Wayland shows the PixelPeeper icon in titlebar & taskbar
            attrs = attrs.with_name("pixelpeeper", "pixelpeeper");
        }

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                log::error!("Failed to create window: {e}");
                return;
            }
        };

        if self.pinch_handle.is_none() {
            let pinch_proxy = self.proxy.clone();
            self.pinch_handle = spawn_wayland_pinch_listener(&window, move |factor| {
                let _ = pinch_proxy.send_event(AppEvent::PinchZoom(factor));
            });
        }

        let surface = if let Some(gpu) = &self.gpu {
            match gpu.instance.create_surface(Arc::clone(&window)) {
                Ok(s) => s,
                Err(e) => {
                    log::error!("Failed to create surface: {e}");
                    return;
                }
            }
        } else {
            match GpuContext::new(&self.config, Arc::clone(&window)) {
                Ok((ctx, surf)) => {
                    self.gpu = Some(ctx);
                    surf
                }
                Err(e) => {
                    log::error!("GPU initialization failed: {e}");
                    return;
                }
            }
        };

        let gpu_ctx = self.gpu.as_ref().unwrap();
        let size = window.inner_size();
        let caps = surface.get_capabilities(&gpu_ctx.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else {
            wgpu::PresentMode::Fifo
        };

        let surf_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&gpu_ctx.device, &surf_config);

        let pipeline = gpu_ctx.create_pipeline(format);
        let init_uniforms = ShaderUniforms {
            viewport_size: [surf_config.width as f32, surf_config.height as f32],
            image_size: [1.0, 1.0],
            pan_offset: [0.0, 0.0],
            zoom: 1.0,
            filter_mode: 0,
            swipe_progress: 0.0,
            _pad: [0.0; 3],
            menu_rect: [0.0; 4],
        };
        let uniform_buf = gpu_ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pp-uniform-buf"),
                contents: bytemuck::bytes_of(&init_uniforms),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let menu_texture = gpu_ctx.upload_rgba_texture(1, 1, &[0, 0, 0, 0]);

        let win_id = window.id();
        let viewer = ViewerWindow {
            window,
            gpu: GpuSurfaceState {
                surface,
                config: surf_config,
                pipeline,
                uniform_buf,
                bind_group: None,
                img_texture: None,
                menu_texture,
                uploaded_is_prescaled: false,
                uploaded_dims: (0, 0),
            },
            folder,
            generation: Arc::new(AtomicU64::new(1)),
            current_image: None,
            frame_index: 0,
            next_frame_at: None,
            slideshow_next_at: None,
            lanczos_settle_at: None,
            context_menu: ContextMenu::new(),
            confirm_dialog: ConfirmDialog::new(),
            view: ViewState::new(),
            swipe: SwipeRecognizer::new(self.config.swipe_threshold_px),
            focused: true,
            status_flash: None,
            last_fitted_path: None,
        };

        self.windows.insert(win_id, viewer);
        self.load_and_precache(win_id);
    }

    fn load_and_precache(&mut self, win_id: WindowId) {
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };

        let generation = win.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let current_path = win.current_path().clone();
        let len = win.folder.files.len();
        let idx = win.folder.current_index;

        // Immediately display if already in cache
        if let Some(img) = self.cache.get(&current_path) {
            let needs_full = self.cache.needs_full_res(&current_path);
            self.bind_image_to_window(win_id, current_path.clone(), img);
            if needs_full {
                if let Some(w) = self.windows.get(&win_id) {
                    self.cache.request_decode(
                        current_path.clone(),
                        generation,
                        Arc::clone(&w.generation),
                        true,
                    );
                }
            }
        } else if let Some(w) = self.windows.get(&win_id) {
            self.cache.request_decode(
                current_path.clone(),
                generation,
                Arc::clone(&w.generation),
                true,
            );
            w.update_title(self.clipboard.len());
        }

        // Schedule priority lookahead: i+1, i+2, i-1, i+3, i+4, i+5
        if len > 1 {
            let mut offsets: Vec<isize> = Vec::new();
            let ahead = self.config.precache_ahead as isize;
            let behind = self.config.precache_behind as isize;
            if ahead >= 1 {
                offsets.push(1);
            }
            if ahead >= 2 {
                offsets.push(2);
            }
            for b in 1..=behind {
                offsets.push(-b);
            }
            for a in 3..=ahead {
                offsets.push(a);
            }

            if let Some(w) = self.windows.get(&win_id) {
                let mut seen = HashSet::new();
                seen.insert(idx);
                for off in offsets {
                    let target_idx = ((idx as isize + off).rem_euclid(len as isize)) as usize;
                    if seen.insert(target_idx) {
                        let p = w.folder.files[target_idx].clone();
                        self.cache
                            .request_decode(p, generation, Arc::clone(&w.generation), false);
                    }
                }
            }
        }

        self.sync_cache_pins();
    }

    fn bind_image_to_window(&mut self, win_id: WindowId, path: PathBuf, img: Arc<DecodedImage>) {
        let Some(gpu_ctx) = &self.gpu else {
            return;
        };
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };

        let is_new_file = win.last_fitted_path.as_ref() != Some(&path);
        win.current_image = Some(Arc::clone(&img));
        win.frame_index = 0;

        if img.is_animated() {
            win.next_frame_at = Some(Instant::now() + img.frames[0].delay);
        } else {
            win.next_frame_at = None;
        }

        if is_new_file {
            win.last_fitted_path = Some(path);
            win.apply_window_fit(&self.config);
        }

        win.upload_current_frame(gpu_ctx, false);
        win.update_title(self.clipboard.len());
        win.window.request_redraw();
    }

    fn step_image(&mut self, win_id: WindowId, delta: isize) {
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };
        let len = win.folder.files.len();
        if len <= 1 {
            return;
        }
        win.folder.current_index =
            ((win.folder.current_index as isize + delta).rem_euclid(len as isize)) as usize;
        self.load_and_precache(win_id);
    }

    fn sync_cache_pins(&self) {
        let mut active = HashSet::new();
        let mut unfocused = HashMap::new();
        for win in self.windows.values() {
            let p = win.current_path().clone();
            if win.focused {
                active.insert(p);
            } else {
                unfocused.insert(p, (win.gpu.config.width, win.gpu.config.height));
            }
        }
        self.cache.update_pins(active, unfocused);
    }

    fn ensure_full_res_if_zoomed(&mut self, win_id: WindowId) {
        let Some(gpu_ctx) = &self.gpu else {
            return;
        };
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };
        if win.gpu.uploaded_is_prescaled && win.view.zoom >= 0.99 {
            win.upload_current_frame(gpu_ctx, true);
        }
    }

    fn execute_menu_action(
        &mut self,
        event_loop: &ActiveEventLoop,
        win_id: WindowId,
        action: MenuAction,
    ) {
        match action {
            MenuAction::ToggleFullscreen => {
                if let Some(win) = self.windows.get_mut(&win_id) {
                    if win.window.fullscreen().is_some() {
                        win.window.set_fullscreen(None);
                    } else {
                        win.window
                            .set_fullscreen(Some(Fullscreen::Borderless(None)));
                    }
                    win.window.request_redraw();
                }
            }
            MenuAction::ToggleSlideshow => {
                let interval = Duration::from_secs_f64(self.config.slideshow_interval_secs.max(0.5));
                if let Some(win) = self.windows.get_mut(&win_id) {
                    if win.slideshow_next_at.is_some() {
                        win.slideshow_next_at = None;
                        win.status_flash = Some((
                            "Slideshow stopped".to_string(),
                            Instant::now() + Duration::from_millis(1200),
                        ));
                    } else {
                        win.slideshow_next_at = Some(Instant::now() + interval);
                        win.status_flash = Some((
                            format!("Slideshow started ({:.0}s)", interval.as_secs_f64()),
                            Instant::now() + Duration::from_millis(1200),
                        ));
                    }
                    win.update_title(self.clipboard.len());
                    win.window.request_redraw();
                }
            }
            MenuAction::ToggleFitActual => {
                if let Some(win) = self.windows.get_mut(&win_id) {
                    let vp = win.viewport_f32();
                    let img_sz = win.image_size_f32();
                    if win.view.is_zoomed_in() {
                        win.view.reset_to_fit(vp, img_sz);
                    } else {
                        win.view.zoom = 1.0;
                        win.view.pan = [0.0, 0.0];
                    }
                    win.update_title(self.clipboard.len());
                    win.window.request_redraw();
                }
                self.ensure_full_res_if_zoomed(win_id);
            }
            MenuAction::RotateCW => {
                if let (Some(gpu_ctx), Some(win)) = (&self.gpu, self.windows.get_mut(&win_id)) {
                    if let Some(img) = &win.current_image {
                        let rotated = Arc::new(img.rotated_90_cw());
                        win.current_image = Some(rotated);
                        win.apply_window_fit(&self.config);
                        win.upload_current_frame(gpu_ctx, false);
                        win.update_title(self.clipboard.len());
                        win.window.request_redraw();
                    }
                }
            }
            MenuAction::CopyStack => {
                let path = self.windows.get(&win_id).map(|w| w.current_path().clone());
                if let Some(p) = path {
                    match self.clipboard.push_and_copy(&p) {
                        Ok(count) => {
                            let msg = if count == 1 {
                                "Copied (1 image)".to_string()
                            } else {
                                format!("Stacked {count} images")
                            };
                            if let Some(win) = self.windows.get_mut(&win_id) {
                                win.status_flash = Some((
                                    msg,
                                    Instant::now() + Duration::from_millis(1500),
                                ));
                                win.update_title(count);
                                win.window.request_redraw();
                            }
                        }
                        Err(e) => log::warn!("{e}"),
                    }
                }
            }
            MenuAction::ClearStack => {
                self.clipboard.clear();
                if let Some(win) = self.windows.get_mut(&win_id) {
                    win.status_flash = Some((
                        "Clipboard stack cleared".to_string(),
                        Instant::now() + Duration::from_millis(1400),
                    ));
                    win.update_title(0);
                    win.window.request_redraw();
                }
            }
            MenuAction::RevealInExplorer => {
                if let Some(win) = self.windows.get(&win_id) {
                    reveal_in_file_manager(win.current_path().clone());
                }
            }
            MenuAction::OpenShareMenu => {
                if let Some(win) = self.windows.get_mut(&win_id) {
                    win.context_menu.open_share_submenu(&self.share_targets);
                    win.window.request_redraw();
                }
            }
            MenuAction::BackToMainMenu => {
                if let Some(win) = self.windows.get_mut(&win_id) {
                    win.context_menu.reopen_main();
                    win.window.request_redraw();
                }
            }
            MenuAction::ShareTo(idx) => {
                if let Some(target) = self.share_targets.get(idx).cloned() {
                    let path_opt = self.windows.get(&win_id).map(|w| w.current_path().clone());
                    if let Some(path) = path_opt {
                        let status_msg = if target.mode == ShareMode::CopyAndFocus {
                            let _ = self.clipboard.push_and_copy(&path);
                            format!("Copied for {} — press Ctrl+V", target.name)
                        } else {
                            format!("Sharing to {}", target.name)
                        };
                        launch_share_target(target, path);
                        if let Some(win) = self.windows.get_mut(&win_id) {
                            win.status_flash = Some((
                                status_msg,
                                Instant::now() + Duration::from_millis(2400),
                            ));
                            win.update_title(self.clipboard.len());
                            win.window.request_redraw();
                        }
                    }
                }
            }
            MenuAction::MoveToTrash => {
                if self.skip_delete_confirm {
                    self.perform_trash(event_loop, win_id);
                } else if let Some(win) = self.windows.get_mut(&win_id) {
                    let fname = win
                        .current_path()
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("this image")
                        .to_string();
                    let vp = win.viewport_f32();
                    let scale = win.window.scale_factor();
                    win.context_menu.close();
                    win.confirm_dialog.open_for(fname, vp, scale);
                    win.window.request_redraw();
                }
            }
            MenuAction::UndoDelete => {
                let Some(record) = self.undo_stack.pop() else {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        win.status_flash = Some((
                            "Nothing to undo".to_string(),
                            Instant::now() + Duration::from_millis(1200),
                        ));
                        win.update_title(self.clipboard.len());
                    }
                    return;
                };
                match restore_from_trash(&record) {
                    Ok(()) => {
                        let name = record
                            .original_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image")
                            .to_string();
                        let mut reload = false;
                        if let Some(win) = self.windows.get_mut(&win_id) {
                            let same_dir = win
                                .current_path()
                                .parent()
                                .map(|p| Some(p) == record.original_path.parent())
                                .unwrap_or(false);
                            if same_dir {
                                if !win.folder.files.contains(&record.original_path) {
                                    let pos = record.original_index.min(win.folder.files.len());
                                    win.folder.files.insert(pos, record.original_path.clone());
                                    win.folder.current_index = pos;
                                } else if let Some(pos) = win
                                    .folder
                                    .files
                                    .iter()
                                    .position(|p| *p == record.original_path)
                                {
                                    win.folder.current_index = pos;
                                }
                                reload = true;
                            }
                            win.status_flash = Some((
                                format!("Restored {name}"),
                                Instant::now() + Duration::from_millis(1800),
                            ));
                            win.update_title(self.clipboard.len());
                        }
                        if reload {
                            self.load_and_precache(win_id);
                        }
                    }
                    Err(e) => {
                        log::warn!("Undo delete failed: {e}");
                        self.undo_stack.push(record);
                        if let Some(win) = self.windows.get_mut(&win_id) {
                            win.status_flash = Some((
                                "Undo restore failed".to_string(),
                                Instant::now() + Duration::from_millis(1600),
                            ));
                            win.update_title(self.clipboard.len());
                        }
                    }
                }
            }
            MenuAction::CloseWindow => {
                self.windows.remove(&win_id);
                self.sync_cache_pins();
                if self.windows.is_empty() {
                    if let Some(mut h) = self.pinch_handle.take() {
                        h.stop();
                    }
                    self.gpu = None;
                    event_loop.exit();
                }
            }
        }
    }

    fn perform_trash(&mut self, event_loop: &ActiveEventLoop, win_id: WindowId) {
        let info = self
            .windows
            .get(&win_id)
            .map(|w| (w.current_path().clone(), w.folder.current_index));
        let Some((path, orig_idx)) = info else {
            return;
        };

        match move_to_trash(&path, orig_idx) {
            Ok(record) => {
                self.undo_stack.push(record);
                let should_close = if let Some(win) = self.windows.get_mut(&win_id) {
                    win.folder.files.remove(win.folder.current_index);
                    if win.folder.files.is_empty() {
                        true
                    } else {
                        if win.folder.current_index >= win.folder.files.len() {
                            win.folder.current_index = 0;
                        }
                        win.status_flash = Some((
                            "Moved to Trash (Ctrl+Z to undo)".to_string(),
                            Instant::now() + Duration::from_millis(2000),
                        ));
                        false
                    }
                } else {
                    false
                };
                if should_close {
                    self.windows.remove(&win_id);
                    self.sync_cache_pins();
                    if self.windows.is_empty() {
                        self.gpu = None;
                        event_loop.exit();
                    }
                } else {
                    self.load_and_precache(win_id);
                }
            }
            Err(e) => {
                log::warn!("{e}");
                if let Some(win) = self.windows.get_mut(&win_id) {
                    win.status_flash = Some((
                        "Trash failed".to_string(),
                        Instant::now() + Duration::from_millis(1500),
                    ));
                    win.update_title(self.clipboard.len());
                }
            }
        }
    }
}

impl ApplicationHandler<AppEvent> for PixelPeeperApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty() && !self.initial_paths.is_empty() {
            let paths = std::mem::take(&mut self.initial_paths);
            for p in paths {
                self.open_window(event_loop, p);
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::OpenPaths(paths) => {
                for p in paths {
                    self.open_window(event_loop, p);
                }
            }
            AppEvent::PinchZoom(factor) => {
                let target_id = self
                    .windows
                    .iter()
                    .find(|(_, w)| w.focused)
                    .or_else(|| self.windows.iter().next())
                    .map(|(id, _)| *id);
                if let Some(win_id) = target_id {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        let vp = win.viewport_f32();
                        let img_sz = win.image_size_f32();
                        win.view.zoom_at_cursor(factor, vp, img_sz);
                        win.update_title(self.clipboard.len());
                        win.window.request_redraw();
                    }
                    self.ensure_full_res_if_zoomed(win_id);
                }
            }
            AppEvent::ImageDecoded(ready) => {
                if let Some(err) = ready.error {
                    log::warn!("Image decode error for {}: {err}", ready.path.display());
                    return;
                }
                let matching_windows: Vec<WindowId> = self
                    .windows
                    .iter()
                    .filter(|(_, w)| *w.current_path() == ready.path)
                    .map(|(id, _)| *id)
                    .collect();

                if !matching_windows.is_empty() {
                    if let Some(img) = self.cache.get(&ready.path) {
                        for win_id in matching_windows {
                            self.bind_image_to_window(win_id, ready.path.clone(), Arc::clone(&img));
                        }
                    }
                }
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.windows.remove(&window_id);
                self.sync_cache_pins();
                if self.windows.is_empty() {
                    if let Some(mut h) = self.pinch_handle.take() {
                        h.stop();
                    }
                    self.gpu = None;
                    event_loop.exit();
                }
            }

            WindowEvent::Focused(is_focused) => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.focused = is_focused;
                    if is_focused {
                        if let Some(img) = &win.current_image {
                            if img.is_animated() {
                                win.next_frame_at = Some(
                                    Instant::now()
                                        + img.frames[win.frame_index % img.frames.len()].delay,
                                );
                            }
                        }
                        // If full-res was downsampled while unfocused, restore it
                        let p = win.current_path().clone();
                        if self.cache.needs_full_res(&p) {
                            let generation = win.generation.load(Ordering::Relaxed);
                            self.cache
                                .request_decode(p, generation, Arc::clone(&win.generation), true);
                        }
                    }
                }
                self.sync_cache_pins();
            }

            WindowEvent::Resized(new_size) => {
                if new_size.width == 0 || new_size.height == 0 {
                    return;
                }
                if let (Some(gpu_ctx), Some(win)) =
                    (&self.gpu, self.windows.get_mut(&window_id))
                {
                    win.gpu.config.width = new_size.width;
                    win.gpu.config.height = new_size.height;
                    win.gpu
                        .surface
                        .configure(&gpu_ctx.device, &win.gpu.config);
                    let vp = win.viewport_f32();
                    let img_sz = win.image_size_f32();
                    win.view.update_fit_zoom(vp, img_sz);
                    // Debounce CPU Lanczos3 by 80 ms so manual window border drags stay at 120 fps
                    win.lanczos_settle_at = Some(Instant::now() + Duration::from_millis(80));
                    win.update_title(self.clipboard.len());
                    win.window.request_redraw();
                }
            }

            WindowEvent::ModifiersChanged(mods) => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    win.view.modifiers = mods.state();
                }
            }

            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                let ctrl = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.view.modifiers.control_key())
                    .unwrap_or(false);
                let shift = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.view.modifiers.shift_key())
                    .unwrap_or(false);

                // If delete confirmation modal is open, handle Enter / Esc exclusively
                let dialog_open = self
                    .windows
                    .get(&window_id)
                    .map(|w| w.confirm_dialog.open)
                    .unwrap_or(false);
                if dialog_open {
                    match event.logical_key.as_ref() {
                        Key::Named(NamedKey::Escape) => {
                            if let Some(win) = self.windows.get_mut(&window_id) {
                                win.confirm_dialog.close();
                                win.window.request_redraw();
                            }
                        }
                        Key::Named(NamedKey::Enter) => {
                            let skip = if let Some(win) = self.windows.get_mut(&window_id) {
                                let s = win.confirm_dialog.dont_ask_again;
                                win.confirm_dialog.close();
                                win.window.request_redraw();
                                s
                            } else {
                                false
                            };
                            if skip {
                                self.skip_delete_confirm = true;
                            }
                            self.perform_trash(event_loop, window_id);
                        }
                        _ => {}
                    }
                    return;
                }

                match event.logical_key.as_ref() {
                    Key::Named(NamedKey::Escape) => {
                        let closed_menu = if let Some(win) = self.windows.get_mut(&window_id) {
                            if win.context_menu.open {
                                win.context_menu.close();
                                win.window.request_redraw();
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };
                        if !closed_menu {
                            self.execute_menu_action(event_loop, window_id, MenuAction::CloseWindow);
                        }
                    }
                    Key::Character("z") | Key::Character("Z") if ctrl => {
                        self.execute_menu_action(event_loop, window_id, MenuAction::UndoDelete);
                    }
                    Key::Named(NamedKey::F11) => {
                        self.execute_menu_action(
                            event_loop,
                            window_id,
                            MenuAction::ToggleFullscreen,
                        );
                    }
                    Key::Character("f") | Key::Character("F") if !ctrl => {
                        self.execute_menu_action(
                            event_loop,
                            window_id,
                            MenuAction::ToggleFullscreen,
                        );
                    }
                    Key::Character("s") | Key::Character("S") if !ctrl => {
                        self.execute_menu_action(
                            event_loop,
                            window_id,
                            MenuAction::ToggleSlideshow,
                        );
                    }
                    Key::Character("r") | Key::Character("R") if !ctrl => {
                        self.execute_menu_action(event_loop, window_id, MenuAction::RotateCW);
                    }
                    Key::Named(NamedKey::Delete) => {
                        self.execute_menu_action(event_loop, window_id, MenuAction::MoveToTrash);
                    }
                    Key::Named(NamedKey::Space) | Key::Named(NamedKey::ArrowRight) => {
                        self.step_image(window_id, 1);
                    }
                    Key::Named(NamedKey::ArrowLeft) => {
                        self.step_image(window_id, -1);
                    }
                    Key::Character("l") | Key::Character("L") if !ctrl => {
                        self.execute_menu_action(
                            event_loop,
                            window_id,
                            MenuAction::RevealInExplorer,
                        );
                    }
                    Key::Character("c") | Key::Character("C") if ctrl && shift => {
                        self.execute_menu_action(event_loop, window_id, MenuAction::ClearStack);
                    }
                    Key::Character("c") | Key::Character("C") if ctrl => {
                        self.execute_menu_action(event_loop, window_id, MenuAction::CopyStack);
                    }
                    Key::Character("0") => {
                        self.execute_menu_action(
                            event_loop,
                            window_id,
                            MenuAction::ToggleFitActual,
                        );
                    }
                    _ => {}
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let pos = [position.x as f32, position.y as f32];
                    win.view.cursor_pos = pos;

                    if win.confirm_dialog.open {
                        if win.confirm_dialog.update_hover(pos) {
                            win.window.request_redraw();
                        }
                        return;
                    }

                    if win.context_menu.open {
                        if win.context_menu.update_hover(pos) {
                            win.window.request_redraw();
                        }
                        return;
                    }

                    if let Some(origin) = win.view.press_origin {
                        let dx = pos[0] - origin[0];
                        let dy = pos[1] - origin[1];
                        if (dx * dx + dy * dy).sqrt() >= self.config.drag_threshold_px as f32 {
                            win.view.dragged = true;
                        }
                        if win.view.dragged {
                            if win.view.is_zoomed_in() {
                                if let Some(prev) = win.view.last_drag_pos {
                                    let vp = win.viewport_f32();
                                    let img_sz = win.image_size_f32();
                                    win.view.pan_by(pos[0] - prev[0], pos[1] - prev[1], vp, img_sz);
                                    win.window.request_redraw();
                                }
                            } else {
                                // Click-and-drag anywhere in the image render relocates the window
                                win.view.press_origin = None;
                                win.view.last_drag_pos = None;
                                win.view.dragged = false;
                                let _ = win.window.drag_window();
                                return;
                            }
                        }
                        win.view.last_drag_pos = Some(pos);
                    }
                }
            }

            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                // Right-clicking an app inside the Share To submenu removes & persists it as hidden
                let remove_share_idx = self.windows.get(&window_id).and_then(|w| {
                    if w.context_menu.open {
                        w.context_menu.right_click_share_index(w.view.cursor_pos)
                    } else {
                        None
                    }
                });
                if let Some(idx) = remove_share_idx {
                    if idx < self.share_targets.len() {
                        let removed = self.share_targets.remove(idx);
                        if !self
                            .config
                            .hidden_share_apps
                            .iter()
                            .any(|h| h.eq_ignore_ascii_case(&removed.name))
                        {
                            self.config.hidden_share_apps.push(removed.name.clone());
                            self.config.save();
                        }
                        if let Some(win) = self.windows.get_mut(&window_id) {
                            win.context_menu.open_share_submenu(&self.share_targets);
                            win.status_flash = Some((
                                format!("Removed {} from Share menu", removed.name),
                                Instant::now() + Duration::from_millis(1800),
                            ));
                            win.update_title(self.clipboard.len());
                            win.window.request_redraw();
                        }
                    }
                    return;
                }

                if let Some(win) = self.windows.get_mut(&window_id) {
                    if win.confirm_dialog.open {
                        return;
                    }
                    let vp = win.viewport_f32();
                    let scale = win.window.scale_factor();
                    let is_fs = win.window.fullscreen().is_some();
                    let is_ss = win.slideshow_next_at.is_some();
                    let is_zoomed = win.view.is_zoomed_in();
                    win.context_menu.open_at(
                        win.view.cursor_pos,
                        vp,
                        scale,
                        is_fs,
                        is_ss,
                        is_zoomed,
                        self.clipboard.len(),
                        !self.undo_stack.is_empty(),
                    );
                    win.view.press_origin = None;
                    win.view.dragged = false;
                    win.window.request_redraw();
                }
            }

            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                let mut click_step: isize = 0;
                let mut menu_action: Option<MenuAction> = None;
                let mut dialog_outcome = DialogOutcome::None;

                if let Some(win) = self.windows.get_mut(&window_id) {
                    if win.confirm_dialog.open {
                        if state == ElementState::Pressed {
                            dialog_outcome = win.confirm_dialog.click(win.view.cursor_pos);
                            win.window.request_redraw();
                        }
                        win.view.press_origin = None;
                        win.view.last_drag_pos = None;
                        win.view.dragged = false;
                    } else if win.context_menu.open {
                        if state == ElementState::Pressed {
                            if win.context_menu.contains(win.view.cursor_pos) {
                                menu_action = win.context_menu.click(win.view.cursor_pos);
                            } else {
                                win.context_menu.close();
                            }
                            win.window.request_redraw();
                        }
                        win.view.press_origin = None;
                        win.view.last_drag_pos = None;
                        win.view.dragged = false;
                    } else {
                        match state {
                            ElementState::Pressed => {
                                win.view.press_origin = Some(win.view.cursor_pos);
                                win.view.last_drag_pos = Some(win.view.cursor_pos);
                                win.view.dragged = false;
                            }
                            ElementState::Released => {
                                if win.view.press_origin.is_some() && !win.view.dragged {
                                    let vp_w = win.viewport_f32()[0];
                                    // Left half click -> previous image; right half click -> next image
                                    click_step = if win.view.cursor_pos[0] < vp_w * 0.5 {
                                        -1
                                    } else {
                                        1
                                    };
                                }
                                win.view.press_origin = None;
                                win.view.last_drag_pos = None;
                                win.view.dragged = false;
                            }
                        }
                    }
                }
                match dialog_outcome {
                    DialogOutcome::Confirmed { dont_ask_again } => {
                        if dont_ask_again {
                            self.skip_delete_confirm = true;
                        }
                        self.perform_trash(event_loop, window_id);
                    }
                    DialogOutcome::Cancelled | DialogOutcome::None => {}
                }
                if let Some(action) = menu_action {
                    self.execute_menu_action(event_loop, window_id, action);
                } else if click_step != 0 {
                    self.step_image(window_id, click_step);
                }
            }

            WindowEvent::PinchGesture { delta, .. } => {
                let factor = (1.0 + delta as f32).clamp(0.5, 2.0);
                if let Some(win) = self.windows.get_mut(&window_id) {
                    let vp = win.viewport_f32();
                    let img_sz = win.image_size_f32();
                    win.view.zoom_at_cursor(factor, vp, img_sz);
                    win.update_title(self.clipboard.len());
                    win.window.request_redraw();
                }
                self.ensure_full_res_if_zoomed(window_id);
            }

            WindowEvent::MouseWheel { delta, phase, .. } => {
                let mut swipe_step: isize = 0;
                let mut did_zoom = false;

                if let Some(win) = self.windows.get_mut(&window_id) {
                    let vp = win.viewport_f32();
                    let img_sz = win.image_size_f32();
                    let ctrl = win.view.modifiers.control_key();

                    match delta {
                        // Discrete mouse scrollwheel -> always zoom toward cursor
                        MouseScrollDelta::LineDelta(_x, y) => {
                            if y.abs() > 0.0 {
                                let factor = self.config.wheel_zoom_step.powf(y);
                                win.view.zoom_at_cursor(factor, vp, img_sz);
                                win.update_title(self.clipboard.len());
                                win.window.request_redraw();
                                did_zoom = true;
                            }
                        }
                        // Trackpad 2-finger smooth scroll:
                        // - Ctrl + scroll -> zoom
                        // - At fit zoom & horizontal -> Chromium-style 2-finger swipe prev/next
                        // - Vertical scroll (any zoom level) -> smooth zoom toward cursor
                        //   (click-and-drag pans when zoomed in)
                        MouseScrollDelta::PixelDelta(pos) => {
                            if ctrl {
                                let factor = (1.0 + (pos.y as f32) * 0.008).clamp(0.7, 1.4);
                                win.view.zoom_at_cursor(factor, vp, img_sz);
                                win.update_title(self.clipboard.len());
                                win.window.request_redraw();
                                did_zoom = true;
                            } else if !win.view.is_zoomed_in()
                                && (pos.x.abs() > pos.y.abs() * 1.4 || win.swipe.progress().abs() > 0.01)
                            {
                                match win.swipe.feed(pos.x, pos.y, phase) {
                                    SwipeAction::Next => swipe_step = 1,
                                    SwipeAction::Prev => swipe_step = -1,
                                    SwipeAction::None => {}
                                }
                                win.window.request_redraw();
                            } else if pos.y.abs() > 0.0 {
                                win.swipe.reset();
                                let factor = (1.0 + (pos.y as f32) * 0.008).clamp(0.75, 1.35);
                                win.view.zoom_at_cursor(factor, vp, img_sz);
                                win.update_title(self.clipboard.len());
                                win.window.request_redraw();
                                did_zoom = true;
                            } else if phase == winit::event::TouchPhase::Ended
                                || phase == winit::event::TouchPhase::Cancelled
                            {
                                win.swipe.reset();
                            }
                        }
                    }
                }

                if did_zoom {
                    self.ensure_full_res_if_zoomed(window_id);
                }
                if swipe_step != 0 {
                    self.step_image(window_id, swipe_step);
                }
            }

            WindowEvent::RedrawRequested => {
                if let (Some(gpu_ctx), Some(win)) =
                    (&self.gpu, self.windows.get_mut(&window_id))
                {
                    win.render(gpu_ctx);
                }
            }

            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut earliest_wake: Option<Instant> = None;
        let mut slideshow_advance: Vec<WindowId> = Vec::new();
        let slideshow_interval =
            Duration::from_secs_f64(self.config.slideshow_interval_secs.max(0.5));

        for (&win_id, win) in self.windows.iter_mut() {
            // Clear expired transient status flash in titlebar
            if let Some((_, until)) = &win.status_flash {
                if now >= *until {
                    win.status_flash = None;
                    win.update_title(self.clipboard.len());
                } else {
                    earliest_wake = Some(match earliest_wake {
                        Some(e) => e.min(*until),
                        None => *until,
                    });
                }
            }

            // Snap to crisp SIMD Lanczos3 texture 80 ms after manual window resize settles
            if let Some(settle_at) = win.lanczos_settle_at {
                if now >= settle_at {
                    win.lanczos_settle_at = None;
                    if let Some(gpu_ctx) = &self.gpu {
                        win.upload_current_frame(gpu_ctx, win.view.zoom >= 0.99);
                    }
                    win.window.request_redraw();
                } else {
                    earliest_wake = Some(match earliest_wake {
                        Some(e) => e.min(settle_at),
                        None => settle_at,
                    });
                }
            }

            // Advance slideshow timer if enabled
            if let Some(next_slide) = win.slideshow_next_at {
                if now >= next_slide {
                    let next = now + slideshow_interval;
                    win.slideshow_next_at = Some(next);
                    slideshow_advance.push(win_id);
                    earliest_wake = Some(match earliest_wake {
                        Some(e) => e.min(next),
                        None => next,
                    });
                } else {
                    earliest_wake = Some(match earliest_wake {
                        Some(e) => e.min(next_slide),
                        None => next_slide,
                    });
                }
            }

            // Advance looping GIF/WebP animation frames for focused windows
            if win.focused {
                if let (Some(img), Some(next_at)) = (&win.current_image, win.next_frame_at) {
                    if img.is_animated() {
                        if now >= next_at {
                            win.frame_index = (win.frame_index + 1) % img.frames.len();
                            let delay = img.frames[win.frame_index].delay;
                            let next = now + delay;
                            win.next_frame_at = Some(next);
                            if let Some(gpu_ctx) = &self.gpu {
                                win.upload_current_frame(gpu_ctx, true);
                            }
                            win.window.request_redraw();
                            earliest_wake = Some(match earliest_wake {
                                Some(e) => e.min(next),
                                None => next,
                            });
                        } else {
                            earliest_wake = Some(match earliest_wake {
                                Some(e) => e.min(next_at),
                                None => next_at,
                            });
                        }
                    }
                }
            }
        }

        for win_id in slideshow_advance {
            self.step_image(win_id, 1);
        }

        if let Some(wake) = earliest_wake {
            event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut h) = self.pinch_handle.take() {
            h.stop();
        }
        // Destroy all wgpu surfaces and the GPU instance (Vulkan/EGL) BEFORE winit tears down
        // the Wayland wl_display, preventing SIGSEGV in Mesa's dri2_teardown_wayland/eglTerminate.
        self.windows.clear();
        self.gpu = None;
    }
}
