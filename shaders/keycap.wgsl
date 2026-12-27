// Orthographic, 22 degrees off the normal (WGSL port of shaders/keycap.metal / keycap.hlsl).
// Coordinates are in points, +Z out of the keyboard. Each cap has its own projection,
// independent of chord width.
//   fill.rgb       resin color (linear RGB)
//   second_ink.rgb bounce color (linear RGB, pal.accent)
//   border         (travel_pt, cap_scale, lamp_x, lamp_y)
//   shadow.y       warmth (press when blood_theme, else 0)

const K_KEY_SIN: f32 = 0.375;
const K_KEY_COS: f32 = 0.927025;

fn key_footprint(xy: vec2<f32>, half_size: vec2<f32>) -> f32 {
    let r = 10.0;
    let d = abs(xy) - half_size + vec2<f32>(r);
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0) - r;
}

// Draft the wall inward towards a rolled shoulder. Cut a shallow cylindrical
// dish through the top, with a gentler curve under the legend front to back.
fn key_field(p: vec3<f32>, half_size: vec2<f32>, top: f32) -> f32 {
    let uv = p.xy / half_size;
    let dish = 0.86 * max(0.0, 1.0 - dot(uv * uv, vec2<f32>(0.77, 0.23)));
    let taper = 0.125 * (p.z - top);
    let side = key_footprint(p.xy, half_size - vec2<f32>(1.1 + taper));
    let bevel = min(2.35, 0.48 * top);
    let d = vec2<f32>(side, max(p.z - top + dish, -p.z - 1.15)) + vec2<f32>(bevel);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - bevel;
}

fn key_normal(p: vec3<f32>, size: vec2<f32>, top: f32) -> vec3<f32> {
    let e = vec3<f32>(0.035, 0.0, 0.0);
    return normalize(vec3<f32>(
        key_field(p + e, size, top) - key_field(p - e, size, top),
        key_field(p + e.yxz, size, top) - key_field(p - e.yxz, size, top),
        key_field(p + e.zyx, size, top) - key_field(p - e.zyx, size, top),
    ));
}

fn key_lobe(reflected: vec3<f32>, axis: vec3<f32>, sharpness: f32) -> f32 {
    return exp2(sharpness * (dot(reflected, normalize(axis)) - 1.0));
}

fn key_sample(
    pixel_in: vec2<f32>, size: vec2<f32>, resin: vec3<f32>, bounce: vec3<f32>,
    travel: f32, lamp: vec2<f32>, warmth: f32,
) -> vec4<f32> {
    // Travel is the projected motion of the legend in points.
    let top = 10.5 - travel / K_KEY_SIN;
    let pixel = vec2<f32>(pixel_in.x, pixel_in.y - 2.0);
    let floor_xy = vec2<f32>(pixel.x, pixel.y / K_KEY_COS);
    let footprint = key_footprint(floor_xy, size);
    let cast_d = key_footprint(floor_xy - vec2<f32>(0.07, 0.15) * top, size);
    let shade = 0.38 * exp2(-max(0.0, footprint) * 1.48)
              + 0.36 * exp2(-max(0.0, cast_d) / (0.42 + top * 0.16));
    var out_col = vec4<f32>(bounce * warmth * 0.14 * shade, shade);

    if (footprint <= 4.6) {
        let view_dir = vec3<f32>(0.0, K_KEY_SIN, K_KEY_COS);
        var p = vec3<f32>(floor_xy, 0.0) + view_dir * ((top + 0.1) / K_KEY_COS);
        var missed = false;
        for (var i = 0; i < 22; i = i + 1) {
            let step_size = key_field(p, size, top);
            if (step_size < 0.014) {
                break;
            }
            p = p - step_size * 0.93 * view_dir;
            if (p.z < 0.0) {
                missed = true;
                break;
            }
        }
        if (!missed && key_field(p, size, top) <= 0.025) {
            let n = key_normal(p, size, top);
            let refl = reflect(-view_dir, n);
            let uv = p.xy / size;
            let light = normalize(vec3<f32>(-0.42, -0.77, 0.82));
            let v = clamp(dot(n, view_dir), 0.0, 1.0);
            let diffuse = 0.30 + 0.66 * clamp(dot(n, light), 0.0, 1.0) + 0.12 * clamp(n.z, 0.0, 1.0);
            let ao = smoothstep(-1.2, 3.7, p.z);
            let base = resin * diffuse * (0.42 + 0.58 * ao);
            let panel = vec3<f32>(-0.38 + lamp.x, -0.85 + lamp.y, 0.68);
            // Broad, diffused overhead source and a narrow pearl strip. Reflection
            // position follows the pointer while the switch stays mechanically fixed.
            let satin = key_lobe(refl, panel, 5.0);
            let strip = vec3<f32>(-0.33 + lamp.x, -0.94, 0.12 + lamp.y);
            let spec = key_lobe(refl, strip, 23.0);
            let rim = key_lobe(refl, vec3<f32>(0.92, -0.60, 0.10), 18.0);
            let grazing = (1.0 - v) * (1.0 - v);
            var c = base * (1.0 - 0.088 * uv.y - 0.085 * travel)
                  + vec3<f32>((0.010 + 0.018 * satin) * clamp(n.z, 0.0, 1.0))
                  + vec3<f32>(0.164 * spec + 0.053 * rim + 0.075 * grazing * ao);
            c = c + vec3<f32>(0.006 * smoothstep(0.12, 0.95, n.y) * ao);
            c = c + bounce * warmth * (0.08 + 0.39 * clamp(n.y, 0.0, 1.0) * ao);
            out_col = vec4<f32>(c, 1.0);
        }
    }
    return out_col;
}

fn hex_keycap(q: QuadInst, p: vec2<f32>, pixel_size: f32) -> vec4<f32> {
    let params = f16x4(q.border);
    let resin = f16x4(q.fill).rgb;
    let bounce = f16x4(q.second_ink).rgb;
    let warmth = f16x4(q.shadow).y;
    let cap_scale = max(params.y, 1e-4);
    var size = q.rect.zw * (0.5 / cap_scale) - vec2<f32>(12.0);
    size.y = (size.y - 2.0) / K_KEY_COS;
    size = max(size, vec2<f32>(1.0));
    var result = vec4<f32>(0.0);
    // A rotated grid keeps the bevel stable during sub-point key travel.
    for (var i = 0; i < 4; i = i + 1) {
        var offset = vec2<f32>(0.125, 0.375);
        if (i == 1) { offset = vec2<f32>(-0.375, 0.125); }
        if (i == 2) { offset = vec2<f32>(-0.125, -0.375); }
        if (i == 3) { offset = vec2<f32>(0.375, -0.125); }
        result = result + key_sample((p + pixel_size * offset) / cap_scale, size, resin,
                                     bounce, params.x, params.zw, warmth);
    }
    result = result * 0.25;
    let rgb = max(result.rgb + vec3<f32>(ign_dither(p / pixel_size) * 0.42 * result.a), vec3<f32>(0.0));
    return vec4<f32>(rgb, result.a);
}
