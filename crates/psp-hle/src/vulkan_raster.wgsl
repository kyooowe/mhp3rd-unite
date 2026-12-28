struct VertexInput {
    @location(0) position: vec4<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) flags: u32,
    @location(4) alpha_test: u32,
}

struct FragmentInput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(linear) color: vec4<f32>,
    @location(2) @interpolate(flat) flags: u32,
    @location(3) @interpolate(flat) alpha_test: u32,
}

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;
@group(1) @binding(0) var<uniform> blend: vec4<f32>;

@vertex
fn vertex_main(v: VertexInput) -> FragmentInput {
    return FragmentInput(v.position, v.uv, v.color, v.flags, v.alpha_test);
}

@vertex
fn vertex_interpolated(
    v: VertexInput,
    @location(5) next_position: vec4<f32>,
    @location(6) next_uv: vec2<f32>,
    @location(7) next_color: vec4<f32>,
) -> FragmentInput {
    let start = v.position.xyz / v.position.w;
    let w = 1.0 / mix(1.0 / v.position.w, next_position.w, blend.x);
    let position = vec4(mix(start, next_position.xyz, blend.x) * w, w);
    return FragmentInput(position, mix(v.uv, next_uv, blend.x), mix(v.color, next_color, blend.x), v.flags, v.alpha_test);
}

fn alpha_pass(alpha: u32, reference: u32, condition: u32) -> bool {
    switch condition {
        case 0u: { return false; }
        case 1u: { return true; }
        case 2u: { return alpha == reference; }
        case 3u: { return alpha != reference; }
        case 4u: { return alpha < reference; }
        case 5u: { return alpha <= reference; }
        case 6u: { return alpha > reference; }
        default: { return alpha >= reference; }
    }
}

fn sample_bicubic_rgb(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, size: vec2<f32>) -> vec3<f32> {
    // Fast 5-tap Catmull-Rom cross filter using explicit gradients so hardware
    // Repeat/Clamp addressing stays seamless across tile edges.
    let inv_size = 1.0 / size;
    let tc = uv * size - 0.5;
    let f = fract(tc);
    let f2 = f * f;
    let f3 = f2 * f;

    let w0 = f2 - 0.5 * (f3 + f);
    let w1 = 1.5 * f3 - 2.5 * f2 + 1.0;
    let w3 = 0.5 * (f3 - f2);
    let w2 = 1.0 - w0 - w1 - w3;

    let w12 = w1 + w2;
    let offset12 = w2 / max(w12, vec2<f32>(1e-5));
    let tc0 = (tc - f - 0.5) * inv_size;
    let tc3 = (tc - f + 2.5) * inv_size;
    let tc12 = (tc - f + 0.5 + offset12) * inv_size;

    let s_c = textureSampleGrad(image, image_sampler, tc12, dx, dy).rgb;
    let s_l = textureSampleGrad(image, image_sampler, vec2<f32>(tc0.x, tc12.y), dx, dy).rgb;
    let s_r = textureSampleGrad(image, image_sampler, vec2<f32>(tc3.x, tc12.y), dx, dy).rgb;
    let s_u = textureSampleGrad(image, image_sampler, vec2<f32>(tc12.x, tc0.y), dx, dy).rgb;
    let s_d = textureSampleGrad(image, image_sampler, vec2<f32>(tc12.x, tc3.y), dx, dy).rgb;

    let wc = w12.x * w12.y;
    let wl = w0.x * w12.y;
    let wr = w3.x * w12.y;
    let wu = w12.x * w0.y;
    let wd = w12.x * w3.y;
    let wsum = wc + wl + wr + wu + wd;
    let filtered = (s_c * wc + s_l * wl + s_r * wr + s_u * wu + s_d * wd) / wsum;
    // Clamp gently to the 4-neighbor envelope to keep silhouettes halo-free.
    let lo = min(s_c, min(min(s_l, s_r), min(s_u, s_d)));
    let hi = max(s_c, max(max(s_l, s_r), max(s_u, s_d)));
    return clamp(filtered, lo, hi);
}

fn shade(input: FragmentInput) -> vec4<f32> {
    // Derivatives must be evaluated before texture-dependent control flow.
    let dx = dpdx(input.uv);
    let dy = dpdy(input.uv);
    var color = input.color;
    if (input.flags & 1u) != 0u {
        var texel: vec4<f32>;
        if (input.flags & 16u) != 0u {
            // Use anti-ringing 5-tap Catmull-Rom filtering on close surfaces and
            // smoothly fade back to hardware anisotropic mipmaps at distance.
            let size = vec2<f32>(textureDimensions(image, 0));
            let footprint = max(length(dx * size), length(dy * size));
            texel = textureSampleGrad(image, image_sampler, input.uv, dx, dy);
            if footprint < 1.0 {
                let sharp = sample_bicubic_rgb(input.uv, dx, dy, size);
                let blend_w = 1.0 - smoothstep(0.35, 1.0, footprint);
                texel = vec4(mix(texel.rgb, sharp, blend_w), texel.a);
            }
        } else {
            // Screen-space glyphs, HUD atlases and menus must stay on level zero.
            texel = textureSampleLevel(image, image_sampler, input.uv, 0.0);
        }
        if (input.flags & 2u) != 0u {
            color = texel;
        } else {
            color *= vec4(texel.rgb, select(1.0, texel.a, (input.flags & 4u) != 0u));
        }
    }
    let mask = (input.alpha_test >> 16u) & 255u;
    let reference = (input.alpha_test >> 8u) & mask;
    if !alpha_pass(u32(round(clamp(color.a, 0.0, 1.0) * 255.0)) & mask, reference, input.alpha_test & 7u) {
        discard;
    }
    // The PSP clamps twice the final source alpha before scaling RGB.
    // Preserve alpha for the destination factor and the alpha blend equation.
    if (input.flags & 8u) != 0u {
        color = vec4(color.rgb * min(2.0 * color.a, 1.0), color.a);
    }
    return color;
}

@fragment
fn fragment_main(input: FragmentInput) -> @location(0) vec4<f32> {
    return shade(input);
}

struct ReplayOutput {
    @location(0) color: vec4<f32>,
    @location(1) coverage: f32,
}

@fragment
fn fragment_replay(input: FragmentInput) -> ReplayOutput {
    // Discarded fragments and failed depth tests leave coverage untouched.
    return ReplayOutput(shade(input), 1.0);
}
