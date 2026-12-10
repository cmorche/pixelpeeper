struct Uniforms {
    viewport_size: vec2<f32>,
    image_size: vec2<f32>,
    pan_offset: vec2<f32>,
    zoom: f32,
    // 0 = bilinear (used for Lanczos3-prescaled & smooth live downscale)
    // 1 = Catmull-Rom bicubic (used for upscaling 100%..400%)
    // 2 = nearest-neighbor pixel grid (used for >= 400% zoom)
    filter_mode: u32,
    // -1.0..1.0 normalized 2-finger horizontal swipe progress for subtle edge chevron
    swipe_progress: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
    // Context menu rectangle in physical screen pixels: (x, y, width, height); width == 0 when closed
    menu_rect: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var img_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var nearest_sampler: sampler;
@group(0) @binding(4) var menu_tex: texture_2d<f32>;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) screen_px: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    // Full-screen triangle
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    let ndc = positions[vid];
    var out: VertexOut;
    out.pos = vec4<f32>(ndc, 0.0, 1.0);
    // Convert NDC (-1..1, Y up) to top-left screen pixels (0..viewport_size, Y down)
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    out.screen_px = uv * u.viewport_size;
    return out;
}

fn cubic_weight(x: f32) -> f32 {
    // Catmull-Rom spline (B = 0, C = 0.5)
    let ax = abs(x);
    if ax <= 1.0 {
        return (1.5 * ax - 2.5) * ax * ax + 1.0;
    } else if ax < 2.0 {
        return ((-0.5 * ax + 2.5) * ax - 4.0) * ax + 2.0;
    }
    return 0.0;
}

fn sample_bicubic(uv: vec2<f32>, tex_size: vec2<f32>) -> vec4<f32> {
    let coord = uv * tex_size - vec2<f32>(0.5, 0.5);
    let base = floor(coord);
    let frac = coord - base;

    var color = vec4<f32>(0.0);
    var weight_sum = 0.0;

    for (var j: i32 = -1; j <= 2; j = j + 1) {
        let wy = cubic_weight(f32(j) - frac.y);
        for (var i: i32 = -1; i <= 2; i = i + 1) {
            let wx = cubic_weight(f32(i) - frac.x);
            let w = wx * wy;
            let sample_uv = clamp(
                (base + vec2<f32>(f32(i) + 0.5, f32(j) + 0.5)) / tex_size,
                vec2<f32>(0.0),
                vec2<f32>(1.0)
            );
            color += textureSampleLevel(img_tex, nearest_sampler, sample_uv, 0.0) * w;
            weight_sum += w;
        }
    }
    return clamp(color / max(weight_sum, 0.0001), vec4<f32>(0.0), vec4<f32>(1.0));
}

fn checkerboard(screen_px: vec2<f32>) -> vec3<f32> {
    let cell = vec2<i32>(floor(screen_px / 10.0));
    let even = ((cell.x + cell.y) & 1) == 0;
    if even {
        return vec3<f32>(0.15, 0.15, 0.16);
    }
    return vec3<f32>(0.11, 0.11, 0.12);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let bg = vec3<f32>(0.09, 0.09, 0.10);

    // Map screen pixel to image UV centered in viewport + pan_offset
    let center = u.viewport_size * 0.5 + u.pan_offset;
    let display_size = u.image_size * u.zoom;
    let img_px = in.screen_px - (center - display_size * 0.5);
    let uv = img_px / display_size;

    var out_rgb = bg;

    if uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 {
        let tex_dims = vec2<f32>(textureDimensions(img_tex, 0));
        var texel: vec4<f32>;
        if u.filter_mode == 2u {
            texel = textureSampleLevel(img_tex, nearest_sampler, uv, 0.0);
        } else if u.filter_mode == 1u {
            texel = sample_bicubic(uv, tex_dims);
        } else {
            texel = textureSampleLevel(img_tex, linear_sampler, uv, 0.0);
        }

        // Subtle dark checkerboard behind transparent images
        let checker = checkerboard(in.screen_px);
        out_rgb = mix(checker, texel.rgb, texel.a);
    }

    // Subtle Chromium-style translucent edge pill when swiping with 2 fingers
    let sp = u.swipe_progress;
    if abs(sp) > 0.06 {
        let strength = clamp(abs(sp), 0.0, 1.0);
        let pill_r = 24.0;
        var pill_center = vec2<f32>(0.0, u.viewport_size.y * 0.5);
        if sp > 0.0 {
            // Swiping right -> Previous (left edge pill)
            pill_center.x = mix(-pill_r, 34.0, strength);
        } else {
            // Swiping left -> Next (right edge pill)
            pill_center.x = mix(u.viewport_size.x + pill_r, u.viewport_size.x - 34.0, strength);
        }
        let d = distance(in.screen_px, pill_center);
        if d < pill_r {
            let alpha = 0.65 * strength * smoothstep(pill_r, pill_r - 2.0, d);
            out_rgb = mix(out_rgb, vec3<f32>(0.95, 0.95, 0.98), alpha * 0.35);
        }
    }

    // Composite right-click context menu overlay when open
    if u.menu_rect.z > 0.5 && u.menu_rect.w > 0.5 {
        let m_uv = (in.screen_px - u.menu_rect.xy) / u.menu_rect.zw;
        if m_uv.x >= 0.0 && m_uv.x <= 1.0 && m_uv.y >= 0.0 && m_uv.y <= 1.0 {
            let m = textureSampleLevel(menu_tex, nearest_sampler, m_uv, 0.0);
            out_rgb = mix(out_rgb, m.rgb, m.a);
        }
    }

    return vec4<f32>(out_rgb, 1.0);
}
