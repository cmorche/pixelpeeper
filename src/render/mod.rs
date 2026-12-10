pub mod menu;

use crate::config::Config;
use bytemuck::{Pod, Zeroable};
use std::sync::Arc;
use winit::window::Window;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct ShaderUniforms {
    pub viewport_size: [f32; 2],
    pub image_size: [f32; 2],
    pub pan_offset: [f32; 2],
    pub zoom: f32,
    pub filter_mode: u32,
    pub swipe_progress: f32,
    pub _pad: [f32; 3],
    pub menu_rect: [f32; 4],
}

/// Shared hardware-accelerated GPU context (Vulkan preferred, GL fallback)
/// supporting AMD (RADV), NVIDIA (Vulkan/NVK), and Intel (ANV) GPUs across all windows.
pub struct GpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub linear_sampler: wgpu::Sampler,
    pub nearest_sampler: wgpu::Sampler,
    pub shader_module: wgpu::ShaderModule,
    #[allow(dead_code)]
    pub adapter_summary: String,
}

impl GpuContext {
    pub fn new(config: &Config, first_window: Arc<Window>) -> Result<(Self, wgpu::Surface<'static>), String> {
        #[cfg(target_os = "windows")]
        let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::GL;
        #[cfg(not(target_os = "windows"))]
        let backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            // Enable Vulkan (AMD RADV, NVIDIA Vulkan/NVK, Intel ANV), DX12 on Windows, + OpenGL/GLES fallback
            backends,
            ..Default::default()
        });

        let surface = instance
            .create_surface(first_window)
            .map_err(|e| format!("Failed to create wgpu surface: {e}"))?;

        let power_preference = match config.gpu_preference.as_str() {
            "low_power" => wgpu::PowerPreference::LowPower,
            "auto" => wgpu::PowerPreference::None,
            _ => wgpu::PowerPreference::HighPerformance,
        };

        // Prefer real hardware GPU (AMD/NVIDIA/Intel); only fall back to software if none exists
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .or_else(|| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::None,
                compatible_surface: Some(&surface),
                force_fallback_adapter: true,
            }))
        })
        .ok_or_else(|| "No compatible Vulkan/GL GPU adapter found".to_string())?;

        let info = adapter.get_info();
        let adapter_summary = format!(
            "{} ({:?}, {:?})",
            info.name, info.device_type, info.backend
        );
        log::info!("PixelPeeper GPU adapter: {adapter_summary}");

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("pixelpeeper-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
            },
            None,
        ))
        .map_err(|e| format!("Failed to request GPU device: {e}"))?;

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pixelpeeper-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
            ],
        });

        let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pp-linear-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let nearest_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("pp-nearest-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let shader_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("pp-shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        Ok((
            Self {
                instance,
                adapter,
                device,
                queue,
                bind_group_layout,
                linear_sampler,
                nearest_sampler,
                shader_module,
                adapter_summary,
            },
            surface,
        ))
    }

    pub fn create_pipeline(&self, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
        let layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pp-pipeline-layout"),
                bind_group_layouts: &[&self.bind_group_layout],
                push_constant_ranges: &[],
            });

        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pp-render-pipeline"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &self.shader_module,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader_module,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
    }

    pub fn upload_rgba_texture(&self, width: u32, height: u32, rgba: &[u8]) -> wgpu::Texture {
        let max_dim = self.device.limits().max_texture_dimension_2d;
        let (w, h, owned_buf) = if width > max_dim || height > max_dim {
            let scale = (max_dim as f64 / width as f64).min(max_dim as f64 / height as f64);
            let nw = ((width as f64 * scale).floor() as u32).max(1);
            let nh = ((height as f64 * scale).floor() as u32).max(1);
            let resized = crate::image::scaler::resize_lanczos3(rgba, width, height, nw, nh)
                .unwrap_or_else(|| vec![0u8; (nw * nh * 4) as usize]);
            (nw, nh, Some(resized))
        } else {
            (width.max(1), height.max(1), None)
        };

        let bytes = owned_buf.as_deref().unwrap_or(rgba);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pp-image-tex"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * w),
                rows_per_image: Some(h),
            },
            size,
        );

        texture
    }
}

/// Computes ideal physical window dimensions for ImageGlass-style "Window Fit":
/// - Opens at exact 1:1 physical pixels if the image fits within `max_screen_fraction` of monitor.
/// - Otherwise scales proportionally to fit cleanly inside the usable monitor area,
///   preserving the exact image aspect ratio.
pub fn compute_window_fit_physical(
    img_w: u32,
    img_h: u32,
    monitor_w: u32,
    monitor_h: u32,
    max_screen_fraction: f64,
) -> (u32, u32, f32) {
    let max_w = ((monitor_w as f64) * max_screen_fraction).max(320.0);
    let max_h = ((monitor_h as f64) * max_screen_fraction).max(240.0);

    let iw = img_w.max(1) as f64;
    let ih = img_h.max(1) as f64;

    let scale = if iw <= max_w && ih <= max_h {
        1.0
    } else {
        (max_w / iw).min(max_h / ih)
    };

    let win_w = ((iw * scale).round() as u32).max(160);
    let win_h = ((ih * scale).round() as u32).max(120);
    (win_w, win_h, scale as f32)
}
