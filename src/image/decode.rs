use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageFormat, ImageReader};
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::time::Duration;

/// A single composited RGBA8 frame (used for both static images and animations).
#[derive(Clone)]
pub struct DecodedFrame {
    pub rgba: Vec<u8>,
    pub delay: Duration,
}

/// Decoded image asset supporting both static images and looping GIF/WebP animations.
#[derive(Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<DecodedFrame>,
    pub byte_size: usize,
}

impl DecodedImage {
    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    pub fn from_single_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        let byte_size = rgba.len();
        Self {
            width,
            height,
            frames: vec![DecodedFrame {
                rgba,
                delay: Duration::from_millis(100),
            }],
            byte_size,
        }
    }

    /// Returns a 90-degree clockwise rotated copy of all frames.
    pub fn rotated_90_cw(&self) -> Self {
        let new_w = self.height;
        let new_h = self.width;
        let mut new_frames = Vec::with_capacity(self.frames.len());
        let mut total_bytes = 0usize;

        for frame in &self.frames {
            let mut dst = vec![0u8; (new_w as usize) * (new_h as usize) * 4];
            let w = self.width as usize;
            let h = self.height as usize;
            for y in 0..h {
                for x in 0..w {
                    let src_idx = (y * w + x) * 4;
                    let nx = h - 1 - y;
                    let ny = x;
                    let dst_idx = (ny * (new_w as usize) + nx) * 4;
                    dst[dst_idx..dst_idx + 4].copy_from_slice(&frame.rgba[src_idx..src_idx + 4]);
                }
            }
            total_bytes += dst.len();
            new_frames.push(DecodedFrame {
                rgba: dst,
                delay: frame.delay,
            });
        }

        Self {
            width: new_w,
            height: new_h,
            frames: new_frames,
            byte_size: total_bytes,
        }
    }
}

/// Decodes a static or animated image from disk, applying EXIF orientation automatically.
/// `max_animation_bytes` caps the total RAM used by an animation's decoded frames.
pub fn decode_image_file(path: &Path, max_animation_bytes: usize) -> Result<DecodedImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| format!("Failed to open {}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect format for {}: {e}", path.display()))?;

    let format = reader.format();

    // Handle animated GIF & animated WebP with looping frames
    if matches!(format, Some(ImageFormat::Gif)) {
        if let Ok(anim) = decode_gif_animation(path, max_animation_bytes) {
            return Ok(anim);
        }
    } else if matches!(format, Some(ImageFormat::WebP)) {
        if let Ok(Some(anim)) = decode_webp_animation(path, max_animation_bytes) {
            return Ok(anim);
        }
    }

    let orientation = read_exif_orientation(path);
    let dyn_img = reader
        .decode()
        .map_err(|e| format!("Failed to decode {}: {e}", path.display()))?;
    let oriented = apply_exif_orientation(dyn_img, orientation);
    let rgba = oriented.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(DecodedImage::from_single_rgba(width, height, rgba.into_raw()))
}

fn decode_gif_animation(path: &Path, max_bytes: usize) -> Result<DecodedImage, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    collect_animation_frames(decoder.into_frames(), max_bytes)
}

fn decode_webp_animation(path: &Path, max_bytes: usize) -> Result<Option<DecodedImage>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let decoder = WebPDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    if !decoder.has_animation() {
        return Ok(None);
    }
    collect_animation_frames(decoder.into_frames(), max_bytes).map(Some)
}

fn collect_animation_frames(
    frames_iter: image::Frames<'_>,
    max_bytes: usize,
) -> Result<DecodedImage, String> {
    let mut frames = Vec::new();
    let mut width = 0u32;
    let mut height = 0u32;
    let mut total_bytes = 0usize;

    for frame_res in frames_iter {
        let frame = frame_res.map_err(|e| format!("Animation frame decode error: {e}"))?;
        let delay = sanitize_frame_delay(frame.delay().into());
        let buf = frame.into_buffer();
        if width == 0 {
            width = buf.width();
            height = buf.height();
        }
        let raw = buf.into_raw();
        let frame_bytes = raw.len();

        // Always keep at least frame 0; stop adding frames if animation exceeds budget
        if !frames.is_empty() && total_bytes.saturating_add(frame_bytes) > max_bytes {
            log::debug!(
                "Capped animation at {} frames ({:.1} MB) to respect memory budget",
                frames.len(),
                total_bytes as f64 / (1024.0 * 1024.0)
            );
            break;
        }
        total_bytes += frame_bytes;
        frames.push(DecodedFrame { rgba: raw, delay });
    }

    if frames.is_empty() {
        return Err("Animated image contained no frames".to_string());
    }

    Ok(DecodedImage {
        width,
        height,
        frames,
        byte_size: total_bytes,
    })
}

/// Match browser/ImageGlass behavior for 0ms or ultra-tiny GIF/WebP frame delays.
fn sanitize_frame_delay(delay: Duration) -> Duration {
    if delay.as_millis() < 20 {
        Duration::from_millis(100)
    } else {
        delay
    }
}

fn read_exif_orientation(path: &Path) -> u32 {
    let Ok(file) = File::open(path) else {
        return 1;
    };
    let mut reader = BufReader::new(file);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) else {
        return 1;
    };
    exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1)
}

fn apply_exif_orientation(img: DynamicImage, orientation: u32) -> DynamicImage {
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}
