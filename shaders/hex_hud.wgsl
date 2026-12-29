// Blood Hex custom WGSL optics (wgpu-native v29 port of shaders/hex_hud.metal / hex_hud.hlsl):
//   - QUAD_SIRI_CAUSTIC (6): unused legacy lab kind; discarded so it never falls through to a rect.
//   - QUAD_INSET_GLASS  (7): Liquid Glass rim and orb optics.
//       shadow = (alpha, strength, material, voice)
//       border = (phase, pulse, zoom, dock_t)
//       fill   = (reveal, cancel_hover, lock_hover + flash^2, tilt) hover control light
//       second_ink.rgb = rim ink (linear RGB)
//     Active materials in src/: 5 (GLASS_OBSIDIAN_CLEAN), 27 (Pearl), 49 (Sanguine), 46..50,
//     and 60 (GLASS_ACTIONS). Also keeps 0 (single sheen), glass_look 1..7/10/13/14/15, and
//     orb_wrap_optics 26..31. Unreferenced lab materials (8, 9, 11, 12, 20..25, 44, 45) and
//     QUAD_SIRI_CAUSTIC waves are intentionally omitted, matching shaders/hex_hud.hlsl.
//   - glyph_vs / glyph_fs  : continuous-field convex loupe for Live Words, triggered without ABI
//     changes when ClipRect.rect.w is in (26.004, 26.26).
// Spliced into pkg/ui/linux/shaders.wgsl.inc by src/hud/shaders_wgsl.blood. Output is premultiplied
// linear RGBA for BGRA8UnormSrgb / RGBA8UnormSrgb under ONE / ONE_MINUS_SRC_ALPHA blending.

const QUAD_SIRI_CAUSTIC: u32 = 6u;
const QUAD_INSET_GLASS: u32  = 7u;

fn bell(x: f32) -> f32 {
    return exp(-x * x);
}

// ---------------------------------------------------------------------------------------------
// Liquid Glass rim materials
// ---------------------------------------------------------------------------------------------

struct GlassLook {
    line_s: f32,  // crisp directional Fresnel catchlight
    line_w: f32,  // catchlight width (pt at zoom 1)
    glow: f32,    // internal Fresnel rim glow (light trapped in the curved wall)
    glow_w: f32,  // glow reach (pt at zoom 1)
    bevel: f32,   // thick crystal bevel band strength
    bevel_w: f32, // bevel band width (pt at zoom 1)
    men: f32,     // top meniscus reflection
    chroma: f32,  // micro-chromatic dispersion at the shoulders
    irid: f32,    // voice-reactive iridescent rim sheen
    hair: f32,    // dark outer contact hairline
    quiet: f32,   // luminance floor along the quiet tangents
    pool: f32,    // caustic light pool along the lower inner curve
}

fn glass_look(m: i32) -> GlassLook {
    //                    line  lw    glow   gw   bev   bw   men    chr   irid  hair  quiet  pool
    var g = GlassLook(    0.76, 0.85, 0.28,  6.0, 0.00, 0.0, 0.08,  0.32, 0.00, 0.48, 0.008, 0.035);
    if (m == 2) {
        g = GlassLook(    0.62, 0.95, 0.10,  4.0, 0.24, 7.0, 0.07,  0.30, 0.00, 0.50, 0.012, 0.10);
    } else if (m == 3) {
        g = GlassLook(    0.40, 0.65, 0.07,  3.5, 0.00, 0.0, 0.035, 0.00, 0.00, 0.58, 0.006, 0.00);
    } else if (m == 4) {
        g = GlassLook(    0.70, 0.85, 0.22,  6.0, 0.00, 0.0, 0.07,  0.55, 1.00, 0.48, 0.008, 0.03);
    } else if (m == 5) {
        // 5 = Whisper Obsidian Clean (zero top meniscus bar, subtle directional shoulders + 3.2 pt inner sheen)
        g = GlassLook(    0.34, 0.60, 0.065, 3.2, 0.00, 0.0, 0.00,  0.00, 0.00, 0.56, 0.008, 0.00);
    } else if (m == 6) {
        // 6 = Soft Even Inner Glow
        g = GlassLook(    0.24, 0.58, 0.085, 3.4, 0.00, 0.0, 0.00,  0.00, 0.00, 0.52, 0.160, 0.00);
    } else if (m == 7) {
        // 7 = Bottom-Weighted Specular
        g = GlassLook(    0.30, 0.60, 0.060, 3.4, 0.00, 0.0, 0.00,  0.00, 0.00, 0.54, 0.006, 0.045);
    } else if (m >= 8 && m <= 14) {
        // 10, 13, 14 = plain Smoked Whisper Obsidian rim
        g = GlassLook(    0.24, 0.56, 0.048, 3.0, 0.00, 0.0, 0.00,  0.00, 0.00, 0.54, 0.006, 0.00);
    } else if (m == 15) {
        // 15 = Obsidian Soft
        g = GlassLook(    0.23, 0.95, 0.180, 6.4, 0.00, 0.0, 0.00,  0.00, 0.00, 0.30, 0.100, 0.00);
    }
    return g;
}

// C-infinity smooth outward normal everywhere inside the pill: zero midline flip at p.y == 0
// and zero tangent-arc kink at |p.x| == half_sz.x - R.
fn capsule_normal(p: vec2<f32>, half_sz: vec2<f32>) -> vec2<f32> {
    let r = min(half_sz.x, half_sz.y);
    let kr = max(r * 0.90, 8.0);
    let k = min(vec2<f32>(kr), max(half_sz * 0.72, vec2<f32>(2.0)));
    let d_pos = max(half_sz - p, vec2<f32>(0.0));
    let d_neg = max(half_sz + p, vec2<f32>(0.0));
    let raw_n = exp(-d_pos / k) - exp(-d_neg / k);
    return raw_n / sqrt(dot(raw_n, raw_n) + 0.015);
}

fn rim_profile(depth: f32, c: f32, w: f32) -> f32 {
    return bell((depth - c) / max(w, 1e-3));
}

// Both shoulders reflect one light. Evaluate each in its own cap coordinates,
// so there is no seam at the center of a short pill. The caller supplies its
// actual rim profile; the highlight cannot draw a second rim or a button face.
fn control_light(q: vec2<f32>, h: f32, depth: f32, band: f32, action: vec4<f32>) -> vec3<f32> {
    if (action.x <= 0.0) {
        return vec3<f32>(0.0);
    }
    let cap_l = vec2<f32>(h + q.x, q.y);
    let cap_r = vec2<f32>(h - q.x, q.y);
    let key = normalize(vec2<f32>(-0.86, -0.47 + 0.84 * action.w));
    let l = cap_l - key;
    let r = cap_r - key;
    let left = exp(-1.65 * dot(l, l));
    let right = exp(-1.65 * dot(r, r));

    // A soft return follows the shoulder back towards the text. As the
    // controls open, the original pearl spill still reaches the word inlet.
    let span = vec2<f32>(cap_l.x, cap_r.x) - vec2<f32>(0.24);
    let tail = exp(-0.63 * span * span);
    let focus = action.yz;
    let glint = vec2<f32>(left, right) * focus;
    let gleam = (vec2<f32>(0.030) + 0.085 * focus) * tail + glint * vec2<f32>(0.32, 0.24);
    let spill = 0.022 * tail + 0.085 * glint;
    let light = action.x * (gleam * band + spill * exp(-max(0.0, depth) / 5.1));
    let blush = mix(vec3<f32>(0.94, 0.96, 1.0), vec3<f32>(1.0, 0.48, 0.51), focus.x);
    return blush * light.x + vec3<f32>(0.86, 0.94, 1.0) * light.y;
}

// Walk the stadium clockwise in radii from three o'clock. Only the source moves on this
// chart. The velocities match at each tangent and at +/- P/2 (both give the left apex).
fn orb_emitter(s: f32, h: f32, perimeter: f32) -> vec2<f32> {
    let d = s - perimeter * round(s / perimeter);
    let flat_len = clamp(abs(d) - 1.570796327, 0.0, 2.0 * h);
    let angle = abs(d) - flat_len;
    let sa = abs(sin(angle));
    return vec2<f32>(h - flat_len + cos(angle), select(sa, -sa, d < 0.0));
}

fn dir_lobe(q: vec2<f32>, e: vec2<f32>, w: f32) -> f32 {
    let d = q - e;
    return exp(-dot(d, d) / (w * w));
}

// Live Words emitter dispersion studies (materials 46..50, including Sanguine = 49).
fn rim_spectrum(
    mat: i32, depth: f32, q: vec2<f32>, energy: f32, pulse: f32,
    dock: f32, cap: f32, lip: f32, hot: f32, cool: f32,
    pearl: vec3<f32>, ice: vec3<f32>,
) -> vec3<f32> {
    let power = hot + cool;
    let base = hot * pearl + cool * ice;
    if (mat == 46 || mat == 47) {
        let broad = mat == 47;
        let skew = q.y * select(0.21, 0.72, broad);
        let d = depth - 0.91 - skew;
        let shift = select(0.28, 0.56, broad) + 0.15 * energy;
        let width = select(0.58, 1.08, broad) + 0.14 * pulse;
        let split = vec3<f32>(bell((d + shift) / width), bell(d / width), bell((d - shift) / width));
        let tint = mix(vec3<f32>(1.0, 0.49, 0.15), vec3<f32>(0.12, 0.52, 1.0), smoothstep(-0.52, 0.58, d));
        let light = mix(tint, split, 0.72);
        let strength = dock * cap * (0.42 + 0.39 * energy + 0.15 * pulse);
        return mix(base, power * light, strength);
    }
    let skin = lip * (0.32 + 0.68 * energy);
    let focus = bell((q.y + 0.46 - 0.81 * pulse) / 0.43);
    let wine = vec3<f32>(0.63, 0.003, 0.027);
    let red = vec3<f32>(1.0, 0.014, 0.044);
    if (mat == 48) {
        let ruby = mix(wine, red, 0.32 + 0.68 * skin);
        return power * mix(ruby, vec3<f32>(1.0, 0.53, 0.43), 0.62 * skin * focus);
    }
    if (mat == 49) {
        let body = mix(wine, red, 0.59 + 0.41 * bell((depth - 1.25) / 1.52));
        let gleam = bell((depth - 0.72) / 0.39) * focus * (0.21 + 0.55 * pulse);
        return power * mix(body, vec3<f32>(1.0, 0.39, 0.24), gleam);
    }
    let flash = bell((q.y - 0.56 + 1.16 * pulse) / 0.61);
    let fire = mix(vec3<f32>(0.91, 0.006, 0.028), vec3<f32>(1.0, 0.17, 0.032), flash);
    return power * mix(fire, vec3<f32>(1.0, 0.76, 0.56), skin * flash * 0.85);
}

// Unified Orb -> expanding Live Words capsule optics (materials 26..31, 46..50).
fn orb_wrap_optics(
    p: vec2<f32>, half_sz: vec2<f32>, depth: f32, aa: f32, mat: i32,
    voice: f32, pulse: f32, phase: f32, dock_t: f32, zoom: f32, action: vec4<f32>,
) -> vec4<f32> {
    let pi = 3.141592654;
    let z = clamp(zoom, 0.5, 4.0);
    let radius = max(min(half_sz.x, half_sz.y), 1.0);
    let q = p / radius;
    let fh = max(half_sz.x - radius, 0.0);
    let h = fh / radius;
    let perimeter = 2.0 * pi + 4.0 * h;
    let open_t = smoothstep(0.0, 26.0 * z, fh);
    let dock = clamp(dock_t, 0.0, 1.0);
    // Uncompressed small-signal responsiveness with a dedicated soft-knee peak ceiling below.
    let v = smoothstep(0.03, 0.92, voice);
    let syl = clamp(pulse, 0.0, 1.0);
    let energy = 0.55 * v + 0.45 * syl;
    let m = mat - 26;

    let is_whisper_core = m == 1 || m == 3 || mat >= 46;
    let is_subtle_in    = m == 2 || m == 3;
    let is_warm         = m == 4;
    let is_cool         = m == 5;

    // Map continuous angle `phase` onto the full expanding stadium perimeter so the
    // launch-wrap comet rides strictly around the outer glass bevel.
    let a = phase - (2.0 * pi) * round(phase / (2.0 * pi));
    let s = a * (perimeter / (2.0 * pi));

    // Small Orb and Launch Wrap (dock = 0): crisp outer edge comet.
    let st = 0.44 + 0.13 * energy;
    let w0 = 0.32 + 0.09 * energy;
    let w1 = 0.45 + 0.12 * energy;
    let w2 = 0.59 + 0.15 * energy;
    var wrap_hot = 0.0;
    var wrap_cool = 0.0;
    if (depth < 3.05 * z && dock < 1.0) {
        let c0 = dir_lobe(q, orb_emitter(s, h, perimeter), w0);
        let c1 = dir_lobe(q, orb_emitter(s - st, h, perimeter), w1);
        let c2 = dir_lobe(q, orb_emitter(s - 2.0 * st, h, perimeter), w2);
        wrap_hot = 0.86 * c0;
        wrap_cool = 0.40 * c1 + 0.18 * c2;
    }

    // Expanded Talking Capsule (dock = 1): focused right-rim bloom.
    // Smooth exponential falloff along top and bottom shoulders melts to dark smoked obsidian.
    let dx_from_cap = max(0.0, h - q.x) / (1.0 + 0.48 * action.x);
    let right_cap   = smoothstep(h - 0.95, h + 0.95, q.x);
    let right_apex  = exp(-0.54 * q.y * q.y) * right_cap;
    let cap_tail    = exp(-dx_from_cap / (1.28 + 0.48 * energy));
    let bar_tail    = exp(-dx_from_cap / (2.25 + 0.70 * energy));
    let dock_hot    = 0.64 * right_apex + 0.28 * cap_tail;
    let dock_cool   = 0.50 * cap_tail + 0.14 * bar_tail;

    let rim_hot  = mix(wrap_hot, dock_hot, dock);
    let rim_cool = mix(wrap_cool, dock_cool, dock);

    // Crisp 0-3 pt outer glass border band.
    let lip    = rim_profile(depth, 0.72 * z, (0.42 + 0.09 * syl) * z + 0.65 * aa);
    let bevel  = rim_profile(depth, 1.38 * z, (0.86 + 0.22 * syl) * z + aa);
    let win    = 1.0 - smoothstep(2.10 * z, 3.05 * z, depth);
    let band   = (0.88 * lip + 0.36 * bevel) * win;

    // Quiet Smoked Whisper Obsidian top-left catchlight.
    let key_delta = q + vec2<f32>(h + 0.707107, 0.707107);
    let key  = exp(-1.24 * dot(key_delta, key_delta));
    var spec = (0.032 + 0.20 * key) * lip;

    let rim_k   = mix(1.26, select(0.88, 0.94, is_subtle_in), dock);
    let bleed_k = select(0.58, 0.26, is_subtle_in);
    let peak_k  = mix(0.58, select(0.82, 0.78, is_subtle_in), dock);

    let wrap_flash = open_t * (1.0 - dock) * 0.28;
    let rim_amp = mix(0.24 + 0.58 * v + 0.52 * syl + wrap_flash, 0.26 + 0.42 * v + 0.56 * syl, dock) * rim_k;
    var hot  = rim_hot * band * rim_amp;
    var cool = rim_cool * band * rim_amp;

    // Orb interior (dock = 0): center-filled subtle breath for Whisper Core (no donut hole).
    let orb_fade = (1.0 - dock) * (1.0 - smoothstep(0.0, 14.0 * z, fh));
    var orb_fill = 0.0;
    if (orb_fade > 0.001 && is_whisper_core) {
        let r2 = dot(q, q);
        let shape = exp(-1.35 * r2);
        orb_fill = (0.001 + 0.022 * (0.52 * v + 0.48 * syl)) * shape * orb_fade;
    }

    // Expanded capsule interior (dock = 1): tightly right-focused inner bevel glow at the word inlet.
    var dock_inner = 0.0;
    if (dock > 0.001) {
        let depth_reach = (3.6 + 3.6 * cap_tail) + 1.8 * energy;
        let wall_sheen  = exp(-depth / (depth_reach * z));
        dock_inner = (0.014 + 0.095 * v + 0.105 * syl) * wall_sheen * (cap_tail * cap_tail) * bleed_k * dock;
    }

    hot  = hot + 0.42 * orb_fill + 0.36 * dock_inner;
    cool = cool + 0.66 * orb_fill + 0.74 * dock_inner;

    var pearl = vec3<f32>(1.00, 0.996, 0.99);
    var ice   = vec3<f32>(0.78, 0.90, 1.00);
    if (is_warm) {
        pearl = vec3<f32>(1.00, 0.956, 0.855);
        ice   = vec3<f32>(0.42, 0.90, 0.94);
    } else if (is_cool) {
        pearl = vec3<f32>(0.95, 0.985, 1.00);
        ice   = vec3<f32>(0.54, 0.82, 1.00);
    }
    var emission = pearl * hot + ice * cool;
    if (mat >= 46) {
        if (mat == 49 || mat == 50) {
            let bounce = bell((depth / z - 1.62) / select(2.75, 3.65, mat == 49));
            hot = hot + bounce * dock * cap_tail * cap_tail * (0.048 + 0.22 * energy + 0.12 * syl);
        }
        emission = rim_spectrum(mat, depth / z, q, energy, syl, dock, cap_tail, lip, hot, cool, pearl, ice);
    }

    let glint = select(vec3<f32>(0.97, 0.98, 1.0), vec3<f32>(1.0, 0.19, 0.23), mat >= 48);
    if (mat >= 48) {
        let edge = lip * (0.065 + 0.095 * orb_fade);
        spec = spec + edge;
        emission = emission + vec3<f32>(0.10, 0.045, 0.023) * wrap_hot * band * energy * (1.0 - dock);
    }

    // Hover and voice share the same bevel, peak ceiling, and coverage.
    let focus = control_light(q, h, depth / z, band, action);
    let rgb = glint * spec + emission + focus;
    let power = spec + hot + cool + max(focus.r, max(focus.g, focus.b));
    let knee = power / peak_k;
    let gain = smoothstep(-aa, 1.55 * aa, depth) * inverseSqrt(1.0 + knee * knee);
    let hair = 0.54 * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    let opacity = power * gain;
    return vec4<f32>(rgb * gain, opacity + hair * (1.0 - opacity));
}

// Returns premultiplied (emission rgb, alpha) for the glass wall: directional catchlights at the
// top-left and opposite bottom-right shoulders, inward exponential Fresnel glow, optional meniscus,
// shoulder dispersion, and a dark outer contact hairline.
fn liquid_glass_rim(
    p: vec2<f32>, half_sz: vec2<f32>, signed_depth: f32, aa: f32, mat: i32,
    voice: f32, pulse: f32, phase: f32, dock_t: f32, zoom: f32, action: vec4<f32>,
) -> vec4<f32> {
    if ((mat >= 26 && mat <= 31) || (mat >= 46 && mat <= 50)) {
        return orb_wrap_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom, action);
    }
    let depth = max(0.0, signed_depth);
    let g = glass_look(mat);
    let z = clamp(zoom, 0.5, 4.0);
    let r = min(half_sz.x, half_sz.y);
    let uv = p / max(half_sz, vec2<f32>(0.5));
    let n = capsule_normal(p, half_sz);
    let key_dir = vec2<f32>(-0.7809, -0.6247); // key light from the top-left

    let facing = dot(n, key_dir);
    let along = dot(uv, key_dir);
    var key = pow(clamp(facing, 0.0, 1.0), 3.4) * smoothstep(0.15, 1.0, along);
    var bounce = pow(clamp(-facing, 0.0, 1.0), 3.8) * smoothstep(0.15, 1.0, -along) * 0.55;
    if (mat == 7) {
        key = key * 0.24;
        bounce = bounce * 1.55;
    } else if (mat == 6) {
        key = key * 0.52;
        bounce = bounce * 0.90;
    }
    let dirw = max(key, bounce);
    let lit = dirw + g.quiet;
    let v = clamp(voice, 0.0, 1.0);
    let vlum = 1.0 + 0.30 * v;

    // Crisp catchlight just inside the contact hairline, split into R/G/B by shoulder dispersion.
    let lw = g.line_w * z;
    let lc = 0.42 * z + 0.55 * lw;
    let lsig = 0.48 * lw + 0.5 * aa;
    let split = g.chroma * 0.30 * z * dirw;
    let line3 = vec3<f32>(
        rim_profile(depth, lc + split, lsig),
        rim_profile(depth, lc, lsig),
        rim_profile(depth, lc - split, lsig),
    );
    // Inward exponential Fresnel glow: light bouncing inside the thick wall, softly directional.
    let gw = max(g.glow_w * z, 0.5);
    let glow = exp(-depth / (0.36 * gw)) * (1.0 - exp(-depth / max(0.35 * z, aa)));
    let glow_dir = 0.10 + 0.90 * clamp(key + 0.85 * bounce, 0.0, 1.0);

    let warm = vec3<f32>(1.00, 0.87, 0.70);
    let cool = vec3<f32>(0.72, 0.85, 1.00);
    var tint = vec3<f32>(1.0);
    tint = mix(tint, warm, g.chroma * smoothstep(0.0, 0.8, key));
    tint = mix(tint, cool, g.chroma * smoothstep(0.0, 0.5, bounce));

    var rgb = line3 * tint * (g.line_s * lit) * vlum;
    rgb = rgb + tint * (g.glow * glow * glow_dir) * (1.0 + 0.45 * v);

    // Top meniscus: a soft, lighter lip hugging the inside of the top edge.
    let men = rim_profile(depth, 0.24 * r, 0.15 * r) * smoothstep(0.15, 0.95, -n.y)
            * (0.55 + 0.45 * smoothstep(-0.8, 0.5, -uv.x));
    rgb = rgb + vec3<f32>(0.96, 0.97, 1.0) * g.men * men;

    if (g.bevel > 0.0) {
        let bw = g.bevel_w * z;
        let band = smoothstep(0.15 * z, 1.4 * z, depth) * (1.0 - smoothstep(bw - 1.8 * z, bw, depth));
        let sh = clamp(0.5 + 0.5 * facing, 0.0, 1.0);
        let shade = sh * sh * sh;
        let nf = clamp(-facing, 0.0, 1.0);
        let inner = rim_profile(depth, bw - 0.30 * z, 0.32 * z + aa) * (0.04 + 0.96 * nf * nf);
        rgb = rgb + vec3<f32>(0.93, 0.96, 1.0) * g.bevel * (0.24 * band * shade + 0.36 * inner);
        let caus = rim_profile(depth, 0.62 * bw, 0.38 * bw) * smoothstep(0.05, 0.95, uv.y) * bell(1.15 * uv.x);
        rgb = rgb + vec3<f32>(0.90, 0.95, 1.0) * g.pool * caus * (0.6 + 0.8 * v);
    } else if (g.pool > 0.0) {
        let caus = rim_profile(depth, 0.30 * r, 0.22 * r) * smoothstep(0.1, 0.95, uv.y) * bell(1.3 * uv.x);
        rgb = rgb + vec3<f32>(0.90, 0.94, 1.0) * g.pool * caus * (0.7 + 0.6 * v);
    }

    if (g.irid > 0.0) {
        let t = 0.5 + 0.5 * facing;
        let gold = vec3<f32>(1.00, 0.70, 0.50);
        let pearl = vec3<f32>(0.95, 0.93, 1.00);
        let cyan = vec3<f32>(0.52, 0.86, 1.00);
        var hue: vec3<f32>;
        if (t > 0.5) {
            hue = mix(pearl, gold, smoothstep(0.5, 1.0, t));
        } else {
            hue = mix(cyan, pearl, smoothstep(0.0, 0.5, t));
        }
        var ang = 0.0;
        if (dot(n, n) > 1e-12) { ang = atan2(n.y, n.x); }
        let drift = 0.72 + 0.28 * cos(ang + phase);
        let band = glow * (0.55 + 0.45 * smoothstep(0.15, 0.9, abs(facing)));
        let sheen = g.irid * (0.10 + 0.20 * v) * drift * band;
        rgb = rgb + hue * sheen;
        rgb = rgb + hue * line3.g * (0.10 + 0.22 * v) * smoothstep(0.2, 0.9, abs(facing));
    }

    let hair = g.hair * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    let alpha = clamp(hair + max(rgb.r, max(rgb.g, rgb.b)), 0.0, 1.0);
    return vec4<f32>(rgb, alpha);
}

fn hex_hud(
    q: QuadInst, p: vec2<f32>, half_sz: vec2<f32>,
    d: f32, aa: f32, coverage: f32, pixel_pos: vec2<f32>,
) -> vec4<f32> {
    if (coverage <= 0.0005 || q.kind == QUAD_SIRI_CAUSTIC) {
        discard;
        return vec4<f32>(0.0);
    }
    let uv = p / max(half_sz, vec2<f32>(0.5));
    let params = f16x4(q.shadow);
    let extra = f16x4(q.border);
    let action = f16x4(q.fill);
    let ink = f16x4(q.second_ink).rgb;
    let depth = max(0.0, -d);
    let ax = abs(uv.x);
    let ax2 = ax * ax;
    let side = ax2 * ax2 * ax;
    let outer = bell((depth - 0.34) / max(0.32, aa));
    let mat = i32(round(params.z));
    var rgb = vec3<f32>(0.0);
    var alpha = 0.0;

    if (mat == 60) {
        let radius = max(half_sz.y, 1.0);
        let band = rim_profile(depth, 0.72, 0.42 + 0.65 * aa);
        rgb = control_light(p / radius, half_sz.x / radius - 1.0, depth, band, action);
        alpha = max(rgb.r, max(rgb.g, rgb.b));
    } else if (params.z > 0.5) {
        let g = liquid_glass_rim(p, half_sz, -d, aa, mat, params.w, extra.y, extra.x, extra.w, extra.z, action);
        rgb = g.rgb * params.y;
        alpha = g.a * params.y;
    } else {
        // Legacy single crisp continuous squircle Fresnel rim.
        let direction = 0.5 + 0.5 * cos(2.4 * uv.x + 1.8 * uv.y - 0.65);
        let sheen = params.y * outer * (0.34 + 0.50 * direction + 0.16 * side);
        rgb = ink * sheen;
        alpha = clamp(sheen, 0.0, 1.0);
    }

    // Premultiplied linear output with IGN dither to prevent dark-gradient banding.
    let clamped_rgb = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    rgb = clamp(rgb + ign_dither(pixel_pos) * (vec3<f32>(0.06) + sqrt(clamped_rgb)), vec3<f32>(0.0), vec3<f32>(1.0));
    let fade = coverage * params.x;
    rgb = rgb * fade;
    alpha = alpha * fade;
    var peak = max(rgb.r, max(rgb.g, rgb.b));
    if (q.kind == QUAD_INSET_GLASS) {
        // BGRA8UnormSrgb encodes RGB to sRGB but stores linear alpha. Match
        // coverage to the stored light so faint glow tails do not quantize to alpha 0.
        if (peak <= 0.0031308) {
            peak = peak * 12.92;
        } else {
            peak = 1.055 * pow(max(peak, 0.0031308), 1.0 / 2.4) - 0.055;
        }
        if (peak < 0.5 / 255.0) {
            rgb = vec3<f32>(0.0);
            peak = 0.0;
        }
    }
    return vec4<f32>(rgb, clamp(max(alpha, peak), 0.0, 1.0));
}

// === HEX_GLYPH_EXTENSION ===
// Continuous-field convex glass loupe and R/G/B IOR dispersion for Live Words.
// Triggered without ABI changes when ClipRect.rect.w is in (26.004, 26.26).
// glyph_pso binds only group 0 (where atlas_samp is nearest; image_samp lives in group 1), so
// refracted taps perform 4-tap bilinear filtering via textureLoad strictly inside the glyph cell,
// while non-lens glyphs and lowered IconRuns keep the stock nearest atlas_samp path.

fn hex_sample_glyph_safe(uv0: vec2<f32>, dims: vec2<f32>, c: vec2<f32>, sz: vec2<f32>) -> f32 {
    // Strict border guard inside the glyph's own bitmap so shifted samples never bleed neighbors.
    let guard = smoothstep(-0.45, 0.45, c.x) * smoothstep(-0.45, 0.45, sz.x - c.x)
              * smoothstep(-0.45, 0.45, c.y) * smoothstep(-0.45, 0.45, sz.y - c.y);
    if (guard <= 0.001) {
        return 0.0;
    }
    let hi = max(sz - vec2<f32>(0.25), vec2<f32>(0.25));
    let cc = clamp(c, vec2<f32>(0.25), hi);
    let origin = round(uv0 * dims);
    let tc = cc - vec2<f32>(0.5);
    let i0 = floor(tc);
    let f = tc - i0;
    let max_cell = max(sz - vec2<f32>(1.0), vec2<f32>(0.0));
    let max_tex = vec2<i32>(dims) - vec2<i32>(1);
    let p0 = clamp(vec2<i32>(origin + clamp(i0, vec2<f32>(0.0), max_cell)), vec2<i32>(0), max_tex);
    let p1 = clamp(vec2<i32>(origin + clamp(i0 + vec2<f32>(1.0), vec2<f32>(0.0), max_cell)), vec2<i32>(0), max_tex);
    let w0 = vec2<f32>(
        select(0.0, 1.0, i0.x >= 0.0 && i0.x <= max_cell.x),
        select(0.0, 1.0, i0.y >= 0.0 && i0.y <= max_cell.y),
    );
    let w1 = vec2<f32>(
        select(0.0, 1.0, i0.x + 1.0 >= 0.0 && i0.x + 1.0 <= max_cell.x),
        select(0.0, 1.0, i0.y + 1.0 >= 0.0 && i0.y + 1.0 <= max_cell.y),
    );
    let s00 = textureLoad(atlas, vec2<i32>(p0.x, p0.y), 0).r * w0.x * w0.y;
    let s10 = textureLoad(atlas, vec2<i32>(p1.x, p0.y), 0).r * w1.x * w0.y;
    let s01 = textureLoad(atlas, vec2<i32>(p0.x, p1.y), 0).r * w0.x * w1.y;
    let s11 = textureLoad(atlas, vec2<i32>(p1.x, p1.y), 0).r * w1.x * w1.y;
    return mix(mix(s00, s10, f.x), mix(s01, s11, f.x), f.y) * guard;
}

@vertex
fn glyph_vs(@builtin(vertex_index) vid: u32, @builtin(instance_index) iid: u32) -> GlyphVOut {
    let g = glyphs[iid];
    let o = unit_quad(vid);
    let px0 = floor(g.pos);
    let frac = g.pos - px0;
    let grow = ceil(frac);
    let sz = unpack2x16float(g.size);
    let uv0 = unpack2x16float(g.uv_pos);
    let uvs = unpack2x16float(g.uv_size);
    let uv_step = uvs / max(sz, vec2<f32>(1.0));

    // Only pad glyphs inside a Live Words loupe clip (clips is visible to vertex and fragment).
    // At 2x this is (24, 12) px, matching macOS, while normal text and lowered IconRuns get
    // zero extra overdraw.
    var pad = vec2<f32>(0.0);
    let slot = g.clip_ix & 0xFFFFu;
    if (slot < arrayLength(&clips)) {
        let cw = clips[slot].rect.w;
        if (cw > 26.004 && cw < 26.26) {
            pad = ceil(vec2<f32>(12.0, 6.0) * max(u.scale, 1.0));
        }
    }

    var out: GlyphVOut;
    if (pad.x > 0.0) {
        out.cell = o * (sz + grow + 2.0 * pad) - pad;
        out.uv = uv0 + out.cell * uv_step;
    } else {
        out.cell = o * sz + o * grow;
        out.uv = uv0 + o * uvs + o * grow * uv_step;
    }
    out.pt = (px0 + out.cell) / max(u.scale, 1e-4);
    out.pos = to_ndc(out.pt);
    out.color = f16x4(g.color);
    out.clip_ix = g.clip_ix;
    out.frac = frac;
    out.size = sz;
    return out;
}

@fragment
fn glyph_fs(in: GlyphVOut) -> @location(0) vec4<f32> {
    // Device pixels per point from two affine interpolants, computed in uniform control flow
    // before any branch or discard (required by WGSL uniformity analysis).
    let dpt = dpdx(in.pt.x);
    let dcell = dpdx(in.cell.x);
    let has_dpt = abs(dpt) > 1e-6;
    let px_per_pt = select(max(u.scale, 1.0), abs(dcell / select(1.0, dpt, has_dpt)), has_dpt);

    var lens_code = 0u;
    var c_rect = vec4<f32>(0.0);
    var coverage_scale = 1.0;
    let pol = in.clip_ix >> 30u;
    let slot = in.clip_ix & 0xFFFFu;
    if (slot < arrayLength(&clips)) {
        let cr = clips[slot];
        let aa = 0.5 / max(u.scale, 1.0);
        let cc = clip_coverage(cr, in.pt, aa);
        if (cc <= 0.0005) { discard; return vec4<f32>(0.0); }
        coverage_scale = cc;
        c_rect = cr.rect;
        let feather = (in.clip_ix >> 16u) & 0x3FFFu;
        if (feather != 0u) {
            let edge = min(in.pt.y - c_rect.y, c_rect.y + c_rect.w - in.pt.y);
            coverage_scale = coverage_scale * clamp(edge * (64.0 / f32(feather)), 0.0, 1.0);
        }
        if (c_rect.w > 26.004 && c_rect.w < 26.26) {
            lens_code = u32(round((c_rect.w - 26.0) * 100.0));
        }
    }

    let lens_side = lens_code / 10u; // 0 = right rim, 1 = left rim, 2 = both rims
    var lens_mode = lens_code % 10u; // 1=Balanced, 2=Droplet, 3=Whisper, 4=PureCurve, 5=RimLit, 6=RichLoupe, 7=HyperDroplet
    // Codes 8..9 encode the continuous displacement of the outer rim as the controls open.
    var wing = 0.0;
    if (lens_mode == 8u || lens_mode == 9u) {
        wing = clamp((c_rect.w - 26.0) * 100.0 - f32(10u * lens_side + 8u), 0.0, 1.0);
        lens_mode = 6u;
    }

    if (lens_mode >= 1u && lens_mode <= 7u) {
        // 38 pt tall capsule -> semicircular end caps of radius R = 19 pt.
        // c_rect.y is inset 6 pt below the capsule top, so its center sits at c_rect.y + 13 pt.
        let r_cap = 19.0;
        let cap_cy = c_rect.y + 13.0;
        let ny = clamp((in.pt.y - cap_cy) / r_cap, -1.0, 1.0);
        let wall_inset = r_cap * (1.0 - sqrt(max(0.0, 1.0 - ny * ny * 0.86)));

        let do_left  = lens_side == 1u || lens_side == 2u;
        let do_right = lens_side == 0u || lens_side == 2u;

        let dl = select(1000.0, (in.pt.x - c_rect.x) - wall_inset, do_left);
        let dr = select(1000.0, ((c_rect.x + c_rect.z) - in.pt.x) - wall_inset, do_right);

        var w_l = 36.0;
        var w_r = 24.0;
        var kx = 0.11;
        var ky = 0.24;
        var bow = 2.0;
        var ior = 0.10;
        var fade_l_w = 24.0;
        var fade_r_w = 13.0;
        if (lens_mode == 7u) {
            w_l = 50.0; w_r = 36.0; kx = 0.30; ky = 0.74; bow = 7.2; ior = 0.28; fade_l_w = 22.0; fade_r_w = 5.5;
        } else if (lens_mode == 6u) {
            w_l = 46.0; w_r = 32.0; kx = 0.23; ky = 0.54; bow = 5.0; ior = 0.22; fade_l_w = 24.0; fade_r_w = 7.5;
        } else if (lens_mode == 2u || lens_mode == 5u) {
            w_l = 44.0; w_r = 26.0; kx = 0.16; ky = 0.36; bow = 3.0; ior = 0.16; fade_l_w = 26.0; fade_r_w = 14.0;
        } else if (lens_mode == 3u) {
            w_l = 28.0; w_r = 20.0; kx = 0.06; ky = 0.12; bow = 0.8; ior = 0.05; fade_l_w = 20.0; fade_r_w = 12.0;
        } else if (lens_mode == 4u) {
            kx = 0.13; ky = 0.30; bow = 2.4; ior = 0.0;
        }

        // As the rim recedes by up to 34 pt (HUD_WING), letters fade beside the controls.
        let ul = select(0.0, clamp(1.0 - (dl + 34.0 * wing) / w_l, 0.0, 1.0), do_left);
        let ur = select(0.0, clamp(1.0 - (dr + 34.0 * wing) / w_r, 0.0, 1.0), do_right);
        fade_r_w = fade_r_w + 9.0 * wing;
        let fl = select(1.0, smoothstep(1.5, 1.5 + fade_l_w, dl), do_left);
        let fr = select(1.0, smoothstep(1.0, 1.0 + fade_r_w, dr), do_right);
        let edge_fade = fl * fr;
        if (edge_fade <= 0.002) { discard; return vec4<f32>(0.0); }

        let u_lens = max(ul, ur);
        if (u_lens > 0.0005 || edge_fade < 1.0) {
            let dims = max(vec2<f32>(textureDimensions(atlas)), vec2<f32>(1.0));
            let texel = 1.0 / dims;

            // One continuous monotonic displacement field D(pt) across the whole capsule.
            let ny2 = ny * ny;
            let dx = (kx * w_l + bow * ny2) * ul * ul - (kx * w_r + bow * ny2) * ur * ur;
            let sy = 1.0 / (1.0 + ky * u_lens * u_lens);
            let dy = (in.pt.y - cap_cy) * (sy - 1.0);
            let disp = vec2<f32>(dx, dy);

            let uv0 = in.uv - in.cell * texel;
            let base_c = in.cell - in.frac;
            let spread = ior * u_lens;
            let c_r = base_c + disp * (1.0 + spread) * px_per_pt;
            let c_g = base_c + disp * px_per_pt;
            let c_b = base_c + disp * (1.0 - spread) * px_per_pt;
            let cov_r = hex_sample_glyph_safe(uv0, dims, c_r, in.size);
            let cov_g = hex_sample_glyph_safe(uv0, dims, c_g, in.size);
            let cov_b = hex_sample_glyph_safe(uv0, dims, c_b, in.size);

            let max_c = max(cov_r, max(cov_g, cov_b));
            if (max_c <= 0.002) { discard; return vec4<f32>(0.0); }

            let brgb = pow(max(vec3<f32>(cov_r, cov_g, cov_b), vec3<f32>(0.0)), vec3<f32>(0.85));
            let ba = pow(max(max_c, 0.0), 0.85);
            let col = in.color;
            let left_dim = 1.0 - 0.56 * ul * ul;
            var lit_rgb = col.rgb;
            if (lens_mode == 5u && ur > 0.001) {
                var rim_tint: vec3<f32>;
                if (ny < 0.0) {
                    rim_tint = mix(vec3<f32>(0.68, 0.94, 1.00), vec3<f32>(1.00, 0.76, 0.66), clamp(-ny * 1.3, 0.0, 1.0));
                } else {
                    rim_tint = mix(vec3<f32>(0.68, 0.94, 1.00), vec3<f32>(0.80, 0.72, 1.00), clamp(ny * 1.3, 0.0, 1.0));
                }
                lit_rgb = mix(lit_rgb, rim_tint, 0.48 * ur * ur);
            }
            return vec4<f32>(lit_rgb * brgb * left_dim, col.a * ba) * (edge_fade * coverage_scale);
        }
    }

    // Stock crisp glyph path (all non-lens UI text, lowered IconRuns, and mid-pill words).
    // Discard any padded margin so neighboring atlas cells can never bleed through.
    let cell_max = in.size + ceil(in.frac);
    if (in.cell.x < 0.0 || in.cell.y < 0.0 || in.cell.x > cell_max.x || in.cell.y > cell_max.y) {
        discard;
        return vec4<f32>(0.0);
    }
    var cov = textureSampleLevel(atlas, atlas_samp, in.uv, 0.0).r;
    if (in.frac.x > 0.0 || in.frac.y > 0.0) {
        let texel = 1.0 / max(vec2<f32>(textureDimensions(atlas)), vec2<f32>(1.0));
        let here = step(in.cell, in.size);
        let back = step(vec2<f32>(1.0), in.cell);
        let c00 = cov * here.x * here.y;
        let c10 = textureSampleLevel(atlas, atlas_samp, in.uv - vec2<f32>(texel.x, 0.0), 0.0).r * back.x * here.y;
        let c01 = textureSampleLevel(atlas, atlas_samp, in.uv - vec2<f32>(0.0, texel.y), 0.0).r * here.x * back.y;
        let c11 = textureSampleLevel(atlas, atlas_samp, in.uv - texel, 0.0).r * back.x * back.y;
        cov = mix(mix(c00, c10, in.frac.x), mix(c01, c11, in.frac.x), in.frac.y);
    }
    if (cov <= 0.002) { discard; return vec4<f32>(0.0); }
    let lin = in.color;
    let alpha = max(lin.a, 1e-6);
    let luminance = clamp(dot(lin.rgb / alpha, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 1.0);
    let boosted = txb_text_coverage(cov, luminance, pol) * coverage_scale;
    if (boosted <= 0.002) { discard; return vec4<f32>(0.0); }
    return lin * boosted;
}
