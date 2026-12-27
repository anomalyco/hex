// First-run guide quads for the companion window (WGSL port of
// resources/icons/onboarding/guide.metal / guide.hlsl): a box's colored light (QUAD_HALO = 13)
// and the fire that eats an answered message (QUAD_BURN = 12). src/hud/shaders_wgsl.blood splices
// this into pkg/ui/linux/shaders.wgsl.inc ahead of quad_fs. Both kinds know what lies behind them,
// so they mix with it in sRGB the way the guide was designed. A faded group carries its fade in
// the alpha of fill.

fn hex_from_srgb(c: vec3<f32>) -> vec3<f32> {
    let hi = pow(max((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    let lo = c / 12.92;
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn hex_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let hi = 1.055 * pow(max(c, vec3<f32>(0.0031308)), vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    let lo = c * 12.92;
    return select(hi, lo, c <= vec3<f32>(0.0031308));
}

// How much of a rounded box, blurred by sigma, is left at p: exact along x and summed along y.
fn hex_blurred_box(p: vec2<f32>, half_sz: vec2<f32>, corner: f32, sigma: f32) -> f32 {
    let y_from = clamp(-3.0 * sigma, p.y - half_sz.y, p.y + half_sz.y);
    let gap = (clamp(3.0 * sigma, p.y - half_sz.y, p.y + half_sz.y) - y_from) / 8.0;
    var sum = 0.0;
    for (var i = 0u; i < 8u; i = i + 1u) {
        let y = y_from + gap * (f32(i) + 0.5);
        let past = min(half_sz.y - corner - abs(p.y - y), 0.0);
        let reach = half_sz.x - corner + sqrt(max(corner * corner - past * past, 0.0));
        let across = 0.5 * (poly_erf((p.x + reach) * 0.70710678 / sigma) - poly_erf((p.x - reach) * 0.70710678 / sigma));
        sum = sum + across * exp(-0.5 * y * y / (sigma * sigma)) * gap;
    }
    return sum / (2.5066283 * sigma);
}

// Light around a box, blurred like a shadow (onb_halo in src/onboarding/kit.blood).
//
//   radii        the box's corner radius, the blur, how far the quad reaches past the box
//   border       0, strength
//   fill         what the light falls on (premultiplied by group fade)
//   second_ink   its color (premultiplied by group fade)
fn hex_halo(q: QuadInst, p: vec2<f32>, half_sz: vec2<f32>, pixel: vec2<f32>, clip_cov: f32) -> vec4<f32> {
    let fill = f16x4(q.fill);
    let radii = f16x4(q.radii);
    let border = f16x4(q.border);
    let second_ink = f16x4(q.second_ink);
    let shown = fill.a;
    let t = hex_blurred_box(p, half_sz - vec2<f32>(radii.z), radii.x, max(radii.y * 0.5, 0.25)) * border.y;
    if (shown <= 0.002 || t <= 0.0005) {
        discard;
        return vec4<f32>(0.0);
    }
    let inv_shown = 1.0 / max(shown, 0.002);
    let on = fill.rgb * inv_shown;
    let to = hex_from_srgb(mix(hex_to_srgb(on), hex_to_srgb(second_ink.rgb * inv_shown), t));
    // More alpha than the mix needs leaves the dither room below it.
    let a = min(1.0 - pow(max(1.0 - min(t, 1.0), 0.0), 2.4) + 0.06 * smoothstep(0.0, 0.02, t), 1.0);
    let dither_step = max(
        2.27488 * pow(max(to, vec3<f32>(0.0031308)), vec3<f32>(7.0 / 12.0)),
        vec3<f32>(1.0 / 12.92),
    );
    let rgb = max(to + ign_dither(pixel) * dither_step - on * (1.0 - a), vec3<f32>(0.0));
    return vec4<f32>(rgb, a) * (clip_cov * shown);
}

// The fire (onb_burn in src/onboarding/game/fx.blood). It paints what is behind the card back over
// what has burned; the quad reaches 40 points past the card on every side.
//
//   radii        where the lightning hit the card (x, y), its corner radius, the scale it is drawn at
//   border       0, seconds it has burned, the seed's low ten bits, the rest of the seed
//   fill         what is behind the card (alpha = group fade)
//   second_ink   the hot core; alpha 1 on a dark page, 0 on a light one
//   shadow       the fire's glow; alpha is how much of it colors the soot

const HEX_BURN_EDGE: f32 = 0.04;
const HEX_BURN_SECS: f32 = 0.95;

fn hex_burn_hash(value: u32, salt: u32) -> f32 {
    var h = (value * 0x9E3779B1u) ^ (salt * 0x85EBCA77u);
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 12u);
    h = h * 0x297A2D39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

fn hex_burn_cell(cell: vec2<i32>, salt: u32) -> f32 {
    return hex_burn_hash(bitcast<u32>(cell.x) + bitcast<u32>(cell.y) * 0x27D4EB2Fu, salt);
}

fn hex_burn_noise(p: vec2<f32>, salt: u32) -> f32 {
    let c = floor(p);
    let f = p - c;
    let i = vec2<i32>(c);
    let wt = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let above = mix(hex_burn_cell(i, salt), hex_burn_cell(i + vec2<i32>(1, 0), salt), wt.x);
    let below = mix(hex_burn_cell(i + vec2<i32>(0, 1), salt), hex_burn_cell(i + vec2<i32>(1, 1), salt), wt.x);
    return mix(above, below, wt.y);
}

// When, in 0..1 of the burn, the fire reaches a point of the card.
fn hex_burn_field(at: vec2<f32>, size: vec2<f32>, hit: vec2<f32>, seed: u32) -> f32 {
    let far_dist = max(length(max(hit, size - hit)), 1.0);
    var q = at * 0.035;
    var sum = 0.0;
    var part = 0.5;
    for (var octave = 0u; octave < 4u; octave = octave + 1u) {
        sum = sum + hex_burn_noise(q, seed + octave) * part;
        q = q * 2.03 + vec2<f32>(17.0, 5.0);
        part = part * 0.5;
    }
    let noise = clamp((sum / 0.9375 - 0.2) / 0.6, 0.0, 1.0);
    return clamp(0.75 * length(at - hit) / far_dist + 0.25 * noise, 0.0, 1.0);
}

// Light is added on a dark page (alpha 0 under ONE / INV_SRC_ALPHA) and painted on a light one.
fn hex_burn_emit(light: vec3<f32>, dark: bool) -> vec4<f32> {
    if (dark) {
        return vec4<f32>(light, 0.0);
    }
    let peak = max(light.r, max(light.g, light.b));
    if (peak > 1e-5) {
        let a = clamp(peak * 1.6, 0.0, 1.0);
        return vec4<f32>(light / peak * 0.85 * a, a);
    }
    return vec4<f32>(0.0);
}

fn hex_burn(q: QuadInst, p: vec2<f32>, half_sz: vec2<f32>, aa: f32, clip_cov: f32) -> vec4<f32> {
    let fill = f16x4(q.fill);
    let radii = f16x4(q.radii);
    let border = f16x4(q.border);
    let second_ink = f16x4(q.second_ink);
    let shadow = f16x4(q.shadow);
    let shown = fill.a;
    if (shown <= 0.002) {
        discard;
        return vec4<f32>(0.0);
    }
    let inv_shown = 1.0 / max(shown, 0.002);
    let k = max(radii.w, 0.01);
    let size = half_sz * 2.0 / k - vec2<f32>(80.0);
    let at = p / k + size * 0.5;
    let hit = radii.xy / k;
    let seed = u32(max(border.z, 0.0) + 0.5) | (u32(max(border.w, 0.0) + 0.5) << 10u);
    let age = border.y;
    let dark = second_ink.w > 0.5 * shown;
    let core = second_ink.rgb * inv_shown;
    let corona = shadow.rgb;

    // 1-pixel finite difference replaces screen-space fwidth so hex_burn stays valid inside quad_fs's
    // non-uniform q.kind branch (2 * aa = 1 / max(u.scale, 1) pt per device pixel).
    let f = hex_burn_field(at, size, hit, seed);
    let px = (2.0 * aa) / k;
    let fx = hex_burn_field(at + vec2<f32>(px, 0.0), size, hit, seed);
    let fy = hex_burn_field(at + vec2<f32>(0.0, px), size, hit, seed);
    let soft = max(abs(fx - f) + abs(fy - f), 1e-4);
    let prog = clamp(age / HEX_BURN_SECS, 0.0, 1.0);
    let lead = f - ((1.0 - pow(max(1.0 - prog, 0.0), 1.35)) * (1.0 + 2.0 * HEX_BURN_EDGE) - HEX_BURN_EDGE);
    let keep = smoothstep(-soft, soft, lead);
    let rim = keep * (1.0 - smoothstep(0.0, HEX_BURN_EDGE, lead));
    let scorch = keep * (1.0 - smoothstep(HEX_BURN_EDGE, HEX_BURN_EDGE * 3.0, lead));

    // Soot and embers only lie on the card itself.
    let d = sdf_rrect(at - size * 0.5, size * 0.5, radii.z / k, true) * k;
    let on = clamp(0.5 - d / (2.0 * aa), 0.0, 1.0);
    let flicker = 0.75 + 0.5 * hex_burn_noise(at * 0.18 + vec2<f32>(age * 9.0, 0.0), 77u);
    let hot = rim * rim;
    let edge = mix(corona * 0.8, core * 1.2, hot * hot) * rim * 1.2;
    let ember = hex_burn_emit(edge * flicker * on, dark);
    let soot = 1.0 - pow(max(1.0 - 0.8 * max(scorch - rim, 0.0) * on, 0.0), 2.2);
    var rgb = corona * shadow.w * soot + ember.rgb;
    var a = max(soot, ember.a);

    // Where it has burned, the page shows again.
    rgb = rgb * keep + fill.rgb * inv_shown * (1.0 - keep);
    a = a * keep + (1.0 - keep);

    let outside = length(at - clamp(at, vec2<f32>(0.0), size));
    let near_glow = exp(-lead * lead / (HEX_BURN_EDGE * HEX_BURN_EDGE * 4.0)) * exp(-outside / 2.5);
    let live = 1.0 - smoothstep(HEX_BURN_SECS * 0.85, HEX_BURN_SECS * 1.1, age);
    let halo = hex_burn_emit(corona * near_glow * live * select(0.15, 0.3, dark), dark);
    rgb = halo.rgb + rgb * (1.0 - halo.a);
    a = halo.a + a * (1.0 - halo.a);
    return vec4<f32>(rgb, a) * (clip_cov * shown);
}
