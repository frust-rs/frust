// The launch screen's background: an iridescent fold on black. `launch.rs`
// hands it to `shader_view`, which compiles it after Frust's prelude; the
// prelude declares `frust_u` and `FrustVsOut`.
//
// A port of the design's GLSL ES 1.00 shader; every constant is the design's.
//
// - Uniforms: `u_res` is `frust_u.resolution`, `u_open` is
//   `frust_u.params[0].x`, and `u_time` is `frust_u.time + TIME_START`,
//   because the design's clock starts at 1.5 s.
// - `gl_FragCoord` has its origin at the bottom left and y pointing up;
//   `in.position` starts at the top left with y pointing down. The design
//   turned y over to make `p` grow downward, so here `p` is `position.xy` as it
//   is. Only the dither needs the GL coordinate, and turns y back for it.
// - `pow(x, 2.0)` in `waist` had a negative base left of the fold, which both
//   languages leave undefined: it is `x * x` here.
// - `x / vec2` and `mix(vec3, vec3, float)` mean the same in both. `smoothstep`
//   has its edges in rising order everywhere, as WGSL asks, and
//   `step(edge, x)` keeps its argument order.
// - `fract` is `x - floor(x)` in both languages, negative values included.
// - The source has no `mod`, `mat2` or `atan`.
// - `precision highp float` has no counterpart: `f32` is always 32 bits.
// - GLSL's reassigned locals are `var`, the rest `let`.
//
// The output is opaque, so straight and premultiplied colour agree.

const TIME_START: f32 = 1.5;

// The fold is the zero line of this field. Its S steepens, leans over and relaxes.
fn field(p: vec2<f32>, t: f32) -> f32 {
    let swing = 0.5 + 0.5 * sin(t * 0.42 - 0.9);
    let mid = 1.16 + 0.05 * sin(t * 0.31);
    let dy = p.y - mid;
    let x = p.x - mix(0.02, 0.15, swing) * sin(dy * 7.0) * exp(-dy * dy * 8.0)
        + 0.03 * sin(p.y * 3.0 + t * 0.5);
    let xc = 0.47 + 0.07 * sin(t * 0.27 + 1.0);
    let s = (x - xc) * mix(4.0, 8.5, swing);
    let ridge = mid - 0.165 * s / sqrt(1.0 + s * s) - 0.05 * sin(x * 3.6 + t * 0.35)
        - 0.05 * (x - 0.5);
    return p.y - ridge;
}

fn ramp4(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>, d: vec3<f32>, x: f32) -> vec3<f32> {
    var k = mix(a, b, smoothstep(0.0, 0.34, x));
    k = mix(k, c, smoothstep(0.30, 0.68, x));
    return mix(k, d, smoothstep(0.64, 1.0, x));
}

fn line(d: f32, at: f32, w: f32) -> f32 {
    let k = (d - at) / w;
    return exp(-k * k);
}

@fragment
fn fs_main(in: FrustVsOut) -> @location(0) vec4<f32> {
    // p.x runs 0..1 left to right, p.y grows downward in the same units.
    let res = frust_u.resolution;
    var p = in.position.xy / res.x;
    let t = frust_u.time + TIME_START;
    let h = res.y / res.x;
    p.y *= 2.164 / h;

    let f = field(p, t);
    let e = 0.004;
    let g = vec2<f32>(
        field(p + vec2<f32>(e, 0.0), t) - f,
        field(p + vec2<f32>(0.0, e), t) - f,
    ) / e;
    let d = f / max(length(g), 0.35);

    // Above the fold: a black pool drifting through indigo and violet.
    let q = p + 0.10 * vec2<f32>(sin(p.y * 2.6 + t * 0.37), sin(p.x * 3.4 - t * 0.29));
    let pool = vec2<f32>(0.46 + 0.10 * sin(t * 0.23), 0.80 + 0.12 * sin(t * 0.19 + 0.6));
    var u = length((q - pool) * vec2<f32>(1.05, 0.95));
    u += 0.20 * sin(q.x * 3.1 - q.y * 2.3 + t * 0.33) - 0.04;
    let up = ramp4(
        vec3<f32>(0.030, 0.024, 0.060),
        vec3<f32>(0.095, 0.060, 0.360),
        vec3<f32>(0.300, 0.130, 0.700),
        vec3<f32>(0.640, 0.230, 0.800),
        clamp((u - 0.14) / 0.98, 0.0, 1.0),
    );

    // Below the fold: yellow, orange, hot pink, violet, left to right.
    let l = p.x + 0.13 * sin(p.y * 2.7 - t * 0.41) + 0.10 * sin(p.y * 1.3 + t * 0.23 + 2.0)
        - 0.10 * (p.y - 1.6);
    var lo = ramp4(
        vec3<f32>(0.930, 0.760, 0.130),
        vec3<f32>(1.000, 0.480, 0.090),
        vec3<f32>(0.965, 0.130, 0.720),
        vec3<f32>(0.330, 0.140, 0.850),
        clamp((l + 0.20) / 1.24, 0.0, 1.0),
    );
    lo = mix(
        lo,
        vec3<f32>(0.99, 0.40, 0.80),
        0.55 * line(d, 0.20, 0.13) * smoothstep(0.25, 0.7, p.x),
    );

    // The fold: a tight run through the spectrum, thin on the left, opening to the right.
    let open = smoothstep(0.30, 1.05, p.x);
    let from_waist = (p.x - 0.42 - 0.06 * sin(t * 0.27)) / 0.20;
    let waist = exp(-from_waist * from_waist);
    let w = mix(0.085, 0.24, open) * (1.0 - 0.62 * waist);
    let glint = 0.55 + 0.45 * sin(p.x * 5.2 - t * 0.55 + 0.8);
    let s = d / w;
    var col = mix(up, lo, smoothstep(0.25, 1.25, s));
    var cool = mix(
        vec3<f32>(0.10, 0.82, 0.74),
        vec3<f32>(0.08, 0.42, 0.95),
        smoothstep(0.22, 0.50, s),
    );
    cool = mix(cool, vec3<f32>(0.30, 0.16, 0.86), smoothstep(0.50, 0.85, s));
    let warm = mix(
        vec3<f32>(1.0, 0.86, 0.50),
        vec3<f32>(1.0, 0.42, 0.12),
        smoothstep(0.25, 0.70, s),
    );
    let band = mix(warm, cool, smoothstep(0.22, 0.55, p.x));
    col = mix(col, band, smoothstep(0.0, 0.26, s) * (1.0 - smoothstep(0.36, 1.25, s)));

    // Highlight on the lip, and two fainter echoes above and below it.
    col = mix(
        col,
        vec3<f32>(0.93, 0.98, 1.0),
        mix(0.30, 0.95, max(waist, glint)) * line(d, 0.13 * w, 0.006 + 0.055 * w),
    );
    col = mix(
        col,
        vec3<f32>(0.86, 0.25, 0.82),
        mix(0.35, 0.85, glint)
            * line(d, -0.012 - 0.050 * (1.0 - waist), 0.007 + 0.022 * (1.0 - waist))
            * (1.0 - 0.6 * open),
    );
    col = mix(
        col,
        vec3<f32>(0.24, 0.10, 0.55),
        0.34 * line(d, 0.050 + 0.07 * (1.0 - waist), 0.012 + 0.016 * (1.0 - waist))
            * (1.0 - smoothstep(0.22, 0.58, p.x)) * smoothstep(-0.05, 0.22, p.x),
    );
    col += vec3<f32>(0.42, 0.12, 0.62) * exp(-abs(d + 0.02) * 16.0) * 0.45 * step(d, 0.0);

    // Launch: colour spreads outward from the fold.
    col *= smoothstep(0.0, 1.0, frust_u.params[0].x * 2.4 - abs(d) * 1.1);
    // Dither, so the dark gradients never band.
    let frag_coord = vec2<f32>(in.position.x, res.y - in.position.y);
    col += (fract(sin(dot(frag_coord, vec2<f32>(12.9898, 78.233))) * 43758.5453) - 0.5) / 160.0;
    return vec4<f32>(col, 1.0);
}
