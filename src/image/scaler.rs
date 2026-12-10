use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

/// Downscales (or resamples) an RGBA8 image using SIMD-accelerated Lanczos3.
///
/// `fast_image_resize` automatically selects the fastest instruction set supported
/// by the host CPU at runtime (AVX-512, AVX2, SSE4.1 on AMD/Intel x86_64; NEON on ARM64).
pub fn resize_lanczos3(
    src_rgba: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Option<Vec<u8>> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return None;
    }
    if src_w == dst_w && src_h == dst_h {
        return Some(src_rgba.to_vec());
    }

    let src_image = ImageRef::new(src_w, src_h, src_rgba, PixelType::U8x4).ok()?;
    let mut dst_image = Image::new(dst_w, dst_h, PixelType::U8x4);

    let mut resizer = Resizer::new();
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));

    resizer.resize(&src_image, &mut dst_image, &options).ok()?;
    Some(dst_image.into_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanczos3_downscales_cleanly() {
        let src = vec![128u8; 64 * 64 * 4];
        let dst = resize_lanczos3(&src, 64, 64, 16, 16).expect("resize should succeed");
        assert_eq!(dst.len(), 16 * 16 * 4);
        assert_eq!(dst[0], 128);
    }
}
