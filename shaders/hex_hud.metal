// Blood Hex custom Metal optics:
//   - QUAD_SIRI_CAUSTIC (6): voice optics. vtype 0..2 = crossing prism waves (legacy lab),
//     3 = Whisper Optical Horizon (slender dispersed ribbon), 4 = Liquid Mercury (monochrome thread),
//     5..7 = clear lab ribbon, harmonic pair and focal iris.
//   - QUAD_INSET_GLASS  (7): Liquid Glass rim. shadow.z = material (0 legacy single sheen,
//     1 Tahoe Fresnel, 2 Thick Crystal Bevel, 3 Whisper Obsidian, 4 Iridescent Prism Rim,
//     5..7 obsidian variants, 8/9/11/12 Unified Orb -> Capsule optics),
//     shadow.w = voice, border.x = phase, border.z = optical zoom (widths scale with the pill).
//   - glyph_vs / glyph_fs  : continuous-field convex loupe for Live Words. One displacement field in
//     capsule space bends whole words like one sheet of glass (no per-glyph scaling, no doubling).
constant uint QUAD_SIRI_CAUSTIC = 6u;
constant uint QUAD_INSET_GLASS  = 7u;

static inline float bell(float x) { return exp(-x * x); }

// 9-slice spectral quadrature (deep crimson -> amber -> gold -> emerald -> cyan -> cobalt -> violet).
// Balanced integrated weights sum to pure neutral white where all wavelengths converge at the crossing.
constant float3 spectral[9] = {
    float3(.54, .005, .001), float3(.72, .085, .002), float3(.64, .32, .005),
    float3(.42, .52, .025),  float3(.14, .58, .20),   float3(.01, .56, .52),
    float3(.00, .28, .76),   float3(.02, .08, .68),   float3(.12, .01, .46)
};

static inline float3 prism_crossing_waves(float2 uv, float4 wave, float dispersion, float pixel) {
    // STRICT INTEGER phase harmonics (1*p, 2*p) so wrapping phase mod 2*pi is 100% seamless (ZERO jumps!).
    float p = wave.x;
    float voice = saturate(wave.y);
    float pulse = saturate(wave.z);
    float vtype = wave.w; // 0=Siri Weaving Prism Pill, 1=Siri Droplet Orb, 2=Silk Horizon Filament

    float x = uv.x;
    bool is_orb = (vtype > 0.5 && vtype < 1.5);
    bool is_fil = (vtype > 1.5);

    // Gentle optical droplet curvature across the lens equator (matches real iOS 27 Siri curvature).
    float bowl = (is_orb ? 0.12 : 0.065) * x * x;
    float y_mid = (is_orb ? 0.04 : 0.01) + bowl;

    // Smooth focal drift across the middle (exact integer multiples of p!).
    float xc = (0.15 + 0.10 * voice) * sin(p) + 0.045 * cos(2.0 * p);
    float dx = x - xc;

    // Two silky, shallow-angled organic waves weaving gently over & under each other in the middle.
    float env_x = bell((is_orb ? 1.48 : 1.56) * x);
    float tilt = (0.055 + 0.095 * voice) * cos(p);
    float amp_a = (is_fil ? 0.022 : 0.030) + (is_fil ? 0.065 : 0.095) * voice + 0.025 * pulse;
    float amp_b = (is_fil ? 0.020 : 0.028) + (is_fil ? 0.060 : 0.088) * voice + 0.022 * pulse;

    float ya = y_mid + env_x * (
        tilt * dx
        + amp_a * sin(3.0 * x - 2.0 * p)
        + (0.010 + 0.028 * voice) * sin(5.2 * x + p)
    );
    float yb = y_mid + env_x * (
        -tilt * dx * 0.85
        + amp_b * sin(2.7 * x + p + 1.05)
        + (0.010 + 0.024 * voice) * cos(4.8 * x - 2.0 * p)
    );

    float sep = abs(ya - yb);
    float cross_w = 0.095 + 0.105 * voice;
    float cross = bell(sep / cross_w) * bell(1.65 * dx) * env_x;

    float disp_base = is_fil ? 0.042 : 0.068;
    float disp_gain = is_fil ? 0.095 : 0.135;
    float spread = (disp_base + disp_gain * voice + 0.032 * pulse) * dispersion * (0.45 + 0.85 * cross) * env_x;

    float sigma_base = is_fil ? 0.028 : (is_orb ? 0.056 : 0.044);
    float sigma = max(sigma_base + (is_fil ? 0.018 : 0.030) * voice, 1.05 * pixel);

    float3 light = 0.0;
    for (int i = 0; i < 9; ++i) {
        float lam = float(i - 4) * 0.25;
        float x_shift = lam * (0.055 + 0.070 * voice) * (0.40 + 0.60 * cross);
        float w_env = bell(1.65 * (dx + x_shift));

        float da = (uv.y - ya - lam * spread) / sigma;
        float db = (uv.y - yb - lam * spread * 0.55) / (sigma * 1.15);

        float ra = w_env * (bell(da) + 0.26 * bell(da * 0.42));
        float rb = w_env * (bell(db) + 0.22 * bell(db * 0.45));

        float overlap = sqrt(max(0.0, ra * rb)) * (0.45 + 0.90 * voice + 0.25 * pulse);
        light += spectral[i] * (0.58 * ra + 0.42 * rb + overlap);
    }

    float gain = 0.58 + 0.82 * voice + 0.22 * pulse;
    light *= gain * env_x;

    float y_avg = 0.5 * (ya + yb);
    float focal_sig = (is_fil ? 0.032 : 0.046) + 0.048 * voice;
    float focal = cross * bell((uv.y - y_avg) / focal_sig);
    light += float3(1.0, 0.988, 1.0) * focal * (0.36 + 0.72 * voice + 0.24 * pulse);

    float lower_glow = bell(1.75 * dx) * bell((uv.y - (y_avg + 0.14)) / (0.20 + 0.10 * voice));
    light += float3(0.65, 0.78, 1.0) * lower_glow * (0.035 + 0.095 * voice) * env_x;

    return light;
}

// ---------------------------------------------------------------------------------------------
// Liquid Glass rim materials
// ---------------------------------------------------------------------------------------------
struct GlassLook {
    float line;    // crisp directional Fresnel catchlight
    float line_w;  // catchlight width (pt at zoom 1)
    float glow;    // internal Fresnel rim glow (light trapped in the curved wall)
    float glow_w;  // glow reach (pt at zoom 1)
    float bevel;   // thick crystal bevel band strength
    float bevel_w; // bevel band width (pt at zoom 1)
    float men;     // top meniscus reflection
    float chroma;  // micro-chromatic dispersion at the shoulders
    float irid;    // voice-reactive iridescent rim sheen
    float hair;    // dark outer contact hairline
    float quiet;   // luminance floor along the quiet tangents
    float pool;    // caustic light pool along the lower inner curve
};

static inline GlassLook glass_look(int m) {
    //                 line  lw    glow   gw   bev   bw   men    chr   irid  hair  quiet  pool
    if (m == 2) return { 0.62, 0.95, 0.10, 4.0, 0.24, 7.0, 0.07, 0.30, 0.00, 0.50, 0.012, 0.10 };
    if (m == 3) return { 0.40, 0.65, 0.07, 3.5, 0.00, 0.0, 0.035, 0.00, 0.00, 0.58, 0.006, 0.00 };
    if (m == 4) return { 0.70, 0.85, 0.22, 6.0, 0.00, 0.0, 0.07, 0.55, 1.00, 0.48, 0.008, 0.03 };
    // 5 = Whisper Obsidian Clean (zero top meniscus bar! crisp subtle directional shoulders + 3.2pt inner sheen)
    if (m == 5) return { 0.34, 0.60, 0.065, 3.2, 0.00, 0.0, 0.00, 0.00, 0.00, 0.56, 0.008, 0.00 };
    // 6 = Soft Even Inner Glow (zero meniscus, calmer shoulders, smooth balanced 3.4pt inward pearl glow)
    if (m == 6) return { 0.24, 0.58, 0.085, 3.4, 0.00, 0.0, 0.00, 0.00, 0.00, 0.52, 0.160, 0.00 };
    // 7 = Bottom-Weighted Specular (zero meniscus, whisper top so NSGlassEffectView's top rim shines alone + lower bounce)
    if (m == 7) return { 0.30, 0.60, 0.060, 3.4, 0.00, 0.0, 0.00, 0.00, 0.00, 0.54, 0.006, 0.045 };
    // 10, 13, 14 = plain Smoked Whisper Obsidian rim (8, 9, 11, 12 use orb_capsule_optics below)
    if (m >= 8 && m <= 14) return { 0.24, 0.56, 0.048, 3.0, 0.00, 0.0, 0.00, 0.00, 0.00, 0.54, 0.006, 0.00 };
    return             { 0.76, 0.85, 0.28, 6.0, 0.00, 0.0, 0.08, 0.32, 0.00, 0.48, 0.008, 0.035 };
}

// C-infinity smooth outward normal everywhere inside the pill: zero midline flip at p.y == 0
// and zero tangent-arc kink at |p.x| == half_sz.x - R (eliminates all hard edge/seam artifacts!).
static inline float2 capsule_normal(float2 p, float2 half_sz) {
    float R = min(half_sz.x, half_sz.y);
    float2 k = min(float2(max(R * 0.90, 8.0)), max(half_sz * 0.72, float2(2.0)));
    float2 d_pos = max(half_sz - p, float2(0.0));
    float2 d_neg = max(half_sz + p, float2(0.0));
    float2 raw_n = exp(-d_pos / k) - exp(-d_neg / k);
    return raw_n / sqrt(dot(raw_n, raw_n) + 0.015);
}

static inline float rim_profile(float depth, float c, float w) {
    return bell((depth - c) / max(w, 1e-3));
}

static inline float4 orb_capsule_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                        float voice, float pulse, float phase, float dock_t, float zoom);
static inline float4 orb_directions_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                           float voice, float pulse, float phase, float dock_t, float zoom);
static inline float4 orb_wrap_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                     float voice, float pulse, float phase, float dock_t, float zoom, float4 action);
static inline float4 classic_glow_bar_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                             float voice, float pulse, float zoom);
// Both shoulders reflect one light. Evaluate each in its own cap coordinates,
// so there is no seam at the center of a short pill. The caller supplies its
// actual rim profile; the highlight cannot draw a second rim or a button face.
static inline float3 control_light(float2 q, float h, float depth, float band, float4 action) {
    if (action.x <= 0.f) return 0.f;
    float2 L = float2(h + q.x, q.y);
    float2 R = float2(h - q.x, q.y);
    float2 key = normalize(float2(-.86f, -.47f + .84f * action.w));
    float2 l = L - key;
    float2 r = R - key;
    float left = exp(-1.65f * dot(l, l));
    float right = exp(-1.65f * dot(r, r));

    // A soft return follows the shoulder back towards the text. As the
    // controls open, the original pearl spill still reaches the word inlet.
    float2 span = float2(L.x, R.x) - .24f;
    float2 tail = exp(-.63f * span * span);
    float2 focus = action.yz;
    float2 glint = float2(left, right) * focus;
    float2 gleam = (.030f + .085f * focus) * tail + glint * float2(.32f, .24f);
    float2 spill = .022f * tail + .085f * glint;
    float2 light = action.x * (gleam * band + spill * exp(-max(0.f, depth) / 5.1f));
    float3 blush = mix(float3(.94f,.96f,1.f), float3(1.f,.48f,.51f), focus.x);
    return blush * light.x + float3(.86f,.94f,1.f) * light.y;
}

// Returns premultiplied (emission rgb, alpha) for the glass wall: directional catchlights at the
// top-left and opposite bottom-right shoulders, an inward exponential Fresnel glow, a top meniscus,
// shoulder dispersion and a dark outer contact hairline so the edge stays sculpted on light windows.
static inline float4 liquid_glass_rim(float2 p, float2 half_sz, float signed_depth, float aa, int mat,
                                      float voice, float pulse, float phase, float dock_t, float zoom, float4 action) {
    if (mat == 8 || mat == 9 || mat == 11 || mat == 12) {
        return orb_capsule_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom);
    }
    if (mat >= 20 && mat <= 25) {
        return orb_directions_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom);
    }
    if ((mat >= 26 && mat <= 31) || (mat >= 46 && mat <= 50)) {
        return orb_wrap_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom, action);
    }
    if (mat == 44 || mat == 45) {
        return classic_glow_bar_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, zoom);
    }
    float depth = max(0.0, signed_depth);
    GlassLook g = glass_look(mat);
    float z = clamp(zoom, 0.5, 4.0);
    float R = min(half_sz.x, half_sz.y);
    float2 uv = p / max(half_sz, float2(0.5));
    float2 n = capsule_normal(p, half_sz);
    const float2 L = float2(-0.7809, -0.6247); // key light from the top-left

    float facing = dot(n, L);
    float along = dot(uv, L);
    float key = pow(saturate(facing), 3.4) * smoothstep(0.15, 1.0, along);
    float bounce = pow(saturate(-facing), 3.8) * smoothstep(0.15, 1.0, -along) * 0.55;
    if (mat == 7) {
        // Bottom-weighted: let macOS NSGlassEffectView own the top edge; illuminate lower & bottom-right arc!
        key *= 0.24;
        bounce *= 1.55;
    } else if (mat == 6) {
        // Soft even inner glow: tone down bright top-left hotspot so the glow feels calm & uniform.
        key *= 0.52;
        bounce *= 0.90;
    }
    float dirw = max(key, bounce);
    float lit = dirw + g.quiet;
    float v = saturate(voice);
    float vlum = 1.0 + 0.30 * v;

    // Crisp catchlight just inside the contact hairline, split into R/G/B by shoulder dispersion.
    float lw = g.line_w * z;
    float lc = 0.42 * z + 0.55 * lw;
    float lsig = 0.48 * lw + 0.5 * aa;
    float split = g.chroma * 0.30 * z * dirw;
    float3 line3 = float3(rim_profile(depth, lc + split, lsig),
                          rim_profile(depth, lc, lsig),
                          rim_profile(depth, lc - split, lsig));
    // Inward exponential Fresnel glow: light bouncing inside the thick wall, softly directional.
    float gw = max(g.glow_w * z, 0.5);
    float glow = exp(-depth / (0.36 * gw)) * (1.0 - exp(-depth / max(0.35 * z, aa)));
    float glow_dir = 0.10 + 0.90 * saturate(key + 0.85 * bounce);

    float3 warm = float3(1.00, 0.87, 0.70);
    float3 cool = float3(0.72, 0.85, 1.00);
    float3 tint = float3(1.0);
    tint = mix(tint, warm, g.chroma * smoothstep(0.0, 0.8, key));
    tint = mix(tint, cool, g.chroma * smoothstep(0.0, 0.5, bounce));

    float3 rgb = line3 * tint * (g.line * lit) * vlum;
    rgb += tint * (g.glow * glow * glow_dir) * (1.0 + 0.45 * v);

    // Top meniscus: a soft, lighter lip hugging the inside of the top edge.
    float men = rim_profile(depth, 0.24 * R, 0.15 * R) * smoothstep(0.15, 0.95, -n.y)
              * (0.55 + 0.45 * smoothstep(-0.8, 0.5, -uv.x));
    rgb += float3(0.96, 0.97, 1.0) * g.men * men;

    if (g.bevel > 0.0) {
        // Thick crystal bevel: a refractive band the width of the wall, lit side bright,
        // shadow side dim, with a fine refraction line where the bevel meets the flat face.
        float bw = g.bevel_w * z;
        float band = smoothstep(0.15 * z, 1.4 * z, depth) * (1.0 - smoothstep(bw - 1.8 * z, bw, depth));
        float shade = pow(saturate(0.5 + 0.5 * facing), 3.0);
        float inner = rim_profile(depth, bw - 0.30 * z, 0.32 * z + aa) * (0.04 + 0.96 * pow(saturate(-facing), 2.0));
        rgb += float3(0.93, 0.96, 1.0) * g.bevel * (0.24 * band * shade + 0.36 * inner);
        float caus = rim_profile(depth, 0.62 * bw, 0.38 * bw) * smoothstep(0.05, 0.95, uv.y) * bell(1.15 * uv.x);
        rgb += float3(0.90, 0.95, 1.0) * g.pool * caus * (0.6 + 0.8 * v);
    } else if (g.pool > 0.0) {
        float caus = rim_profile(depth, 0.30 * R, 0.22 * R) * smoothstep(0.1, 0.95, uv.y) * bell(1.3 * uv.x);
        rgb += float3(0.90, 0.94, 1.0) * g.pool * caus * (0.7 + 0.6 * v);
    }

    if (g.irid > 0.0) {
        // Iridescent rim sheen: coral-gold on the lit shoulder, cyan-pearl on the far shoulder,
        // a slow integer-harmonic drift around the rim, and voice-coupled intensity.
        float t = 0.5 + 0.5 * facing;
        float3 gold = float3(1.00, 0.70, 0.50);
        float3 pearl = float3(0.95, 0.93, 1.00);
        float3 cyan = float3(0.52, 0.86, 1.00);
        float3 hue = t > 0.5 ? mix(pearl, gold, smoothstep(0.5, 1.0, t)) : mix(cyan, pearl, smoothstep(0.0, 0.5, t));
        float ang = atan2(n.y, n.x);
        float drift = 0.72 + 0.28 * cos(ang + phase);
        float band = glow * (0.55 + 0.45 * smoothstep(0.15, 0.9, abs(facing)));
        float sheen = g.irid * (0.10 + 0.20 * v) * drift * band;
        rgb += hue * sheen;
        rgb += hue * line3.g * (0.10 + 0.22 * v) * smoothstep(0.2, 0.9, abs(facing));
    }

    float hair = g.hair * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    float alpha = saturate(hair + max(rgb.r, max(rgb.g, rgb.b)));
    return float4(rgb, alpha);
}

// ---------------------------------------------------------------------------------------------
// Tasteful voice optics (integer phase harmonics only: seamless when phase wraps mod 2*pi)
// ---------------------------------------------------------------------------------------------
static inline float whisper_y(float x, float p, float voice, float pulse) {
    float env = bell(1.30 * x);
    float amp = 0.040 + 0.240 * voice + 0.045 * pulse;
    return 0.07 + 0.05 * x * x + env * (
        amp * sin(2.4 * x - p)
        + 0.38 * amp * sin(4.6 * x + 2.0 * p + 0.7)
        + 0.012 * sin(1.3 * x + p));
}

static inline float3 whisper_horizon(float2 uv, float p, float voice, float pulse, float px) {
    float x = uv.x;
    float env = bell(1.30 * x);
    float yr = whisper_y(x, p, voice, pulse);
    float slope = (whisper_y(x + 0.01, p, voice, pulse) - whisper_y(x - 0.01, p, voice, pulse)) * 50.0;
    float focus = 1.0 / (1.0 + 1.6 * abs(slope)); // refracted light concentrates on flat stretches
    float sig = max(0.030 + 0.016 * voice, 0.85 * px);
    float spread = 0.050 + 0.060 * voice + 0.015 * pulse;
    float dy = uv.y - yr;

    float3 gold = float3(1.00, 0.72, 0.36);
    float3 pearl = float3(1.00, 0.97, 0.93);
    float3 ice = float3(0.74, 0.87, 1.00);
    float3 sapph = float3(0.30, 0.50, 1.00);
    float3 light = gold * 0.55 * bell((dy + spread) / sig)
                 + pearl * 0.90 * bell(dy / (0.85 * sig))
                 + ice * 0.55 * bell((dy - 0.55 * spread) / sig)
                 + sapph * 0.45 * bell((dy - spread) / (1.15 * sig));
    light += pearl * 0.10 * bell(dy / (5.0 * sig));

    float breathe = 0.46 + 0.06 * sin(p) + 0.62 * voice + 0.12 * pulse;
    light *= breathe * (0.55 + 0.45 * focus) * pow(env, 1.4);

    // Faint counter-ribbon and a cool caustic pool in the crystal belly.
    float y2 = 0.07 + 0.05 * x * x + env * (0.55 * (0.026 + 0.12 * voice) * sin(2.0 * x + p + 2.1));
    light += ice * 0.16 * breathe * bell((uv.y - y2) / (1.6 * sig)) * pow(env, 2.0);
    light += ice * (0.020 + 0.050 * voice) * bell(1.5 * x) * bell((uv.y - 0.58) / 0.24);
    return light;
}

static inline float mercury_y(float x, float p, float voice, float pulse) {
    float env = bell(1.25 * x);
    float amp = 0.035 + 0.220 * voice + 0.040 * pulse;
    return 0.04 + env * (amp * sin(3.0 * x - p)
        + 0.45 * amp * sin(5.6 * x + 2.0 * p + 1.3)
        + 0.010 * sin(1.7 * x - p));
}

static inline float3 liquid_mercury(float2 uv, float p, float voice, float pulse, float px) {
    float x = uv.x;
    float env = bell(1.25 * x);
    float yr = mercury_y(x, p, voice, pulse);
    float slope = (mercury_y(x + 0.01, p, voice, pulse) - mercury_y(x - 0.01, p, voice, pulse)) * 50.0;
    float th = (0.125 + 0.055 * voice) * (0.30 + 0.70 * env) + px;
    float s = (uv.y - yr) / th;
    float cov = 1.0 - smoothstep(0.80, 1.0 + px / th, abs(s));
    // Cylindrical liquid thread: specular streak tilts with the local slope, soft bottom rim bounce.
    float sh = clamp(-0.42 - 0.55 * slope, -0.85, 0.25);
    float spec = bell((s - sh) / 0.36) * (0.55 + 0.45 * voice + 0.10 * pulse);
    float rim = bell((s - 0.74) / 0.18) * (0.18 + 0.14 * voice);
    float body = 0.20 * sqrt(saturate(1.0 - s * s));
    float3 silver = float3(0.90, 0.92, 0.96);
    float3 graphite = float3(0.40, 0.42, 0.46);
    float3 light = (silver * spec + silver * rim + graphite * body) * cov;
    light += silver * 0.07 * bell((uv.y - yr) / (3.2 * th)) * (0.4 + 0.6 * voice);
    // Dim, blurred meniscus reflection of the thread in the lower glass.
    float yref = 0.50 - 0.35 * (yr - 0.04);
    light += silver * 0.05 * bell((uv.y - yref) / (1.8 * th)) * (0.3 + 0.7 * voice);
    float breathe = 0.55 + 0.06 * sin(p) + 0.45 * voice;
    return light * breathe * pow(env, 1.2);
}

// ---------------------------------------------------------------------------------------------
// Unified Liquid Glass Orb -> Expanding Live Words Capsule (materials 8, 9, 11, 12)
// ---------------------------------------------------------------------------------------------
// Periodic von Mises lobe on a hue angle (seamless where the angle wraps).
static inline float hue_lobe(float th, float c, float k) { return exp(k * (cos(th - c) - 1.0)); }

// Velvety 9-slice spectral ribbon in orb radii (y down). One calm bowed filament whose
// dispersion opens with the voice; the caller fades it inside the glass thickness.
static inline float3 spectral_ribbon(float2 q, float p, float vs, float syl, float px) {
    float x = q.x;
    float env = bell(1.22 * x);
    float amp = 0.040 + 0.150 * vs + 0.060 * syl;
    float y0 = -0.02 + 0.11 * x * x
             + env * (amp * sin(2.2 * x - p) + 0.32 * amp * sin(4.0 * x + 2.0 * p + 0.7));
    float sg = max(0.068 + 0.022 * vs, 1.1 * px);
    float spread = 0.045 + 0.075 * vs + 0.050 * syl;
    float3 light = 0.0;
    for (int i = 0; i < 9; ++i) {
        float lam = float(i - 4) * 0.25;
        light += spectral[i] * bell((q.y - y0 - lam * spread) / sg);
    }
    light *= 0.36;
    light += float3(1.0, 0.985, 0.97) * 0.42 * bell((q.y - y0) / (0.42 * sg));
    light += float3(0.70, 0.80, 1.0) * 0.05 * bell((q.y - y0) / (3.4 * sg));
    return light * env * (0.40 + 0.05 * sin(p) + 0.58 * vs + 0.30 * syl);
}

// Siri edge palette on a hue angle: pearl apex, amber -> rose over the top, cyan -> violet below.
static inline float3 siri_rim_color(float th) {
    float3 c = float3(1.00, 0.98, 0.96) * hue_lobe(th, 0.0, 2.6)
             + float3(1.00, 0.66, 0.30) * hue_lobe(th, -1.05, 3.0)
             + float3(1.00, 0.40, 0.56) * hue_lobe(th, -2.10, 2.4)
             + float3(0.30, 0.84, 1.00) * hue_lobe(th, 1.05, 3.0)
             + float3(0.52, 0.42, 1.00) * hue_lobe(th, 2.10, 2.4);
    return c / max(1e-3, 0.35 + 0.65 * max(c.r, max(c.g, c.b)));
}

// Crisp horizon filament for the orb (whisper_y path, no halo / counter-ribbon / belly haze):
// warm gold above, pearl core, ice and sapphire below, splitting wider as the voice lifts it.
static inline float3 horizon_filament(float2 q, float p, float vs, float syl, float px) {
    float env = bell(1.30 * q.x);
    float dy = q.y - whisper_y(q.x, p, vs, syl);
    float sg = max(0.034 + 0.012 * vs, 0.9 * px);
    float split = 0.040 + 0.065 * vs + 0.030 * syl;
    float3 light = float3(1.00, 0.72, 0.36) * 0.55 * bell((dy + split) / sg)
                 + float3(1.00, 0.97, 0.93) * 0.95 * bell(dy / (0.80 * sg))
                 + float3(0.74, 0.87, 1.00) * 0.45 * bell((dy - 0.55 * split) / sg)
                 + float3(0.30, 0.50, 1.00) * 0.50 * bell((dy - split) / (1.1 * sg));
    return light * pow(env, 1.4) * (0.42 + 0.05 * sin(p) + 0.62 * vs + 0.22 * syl);
}

// Walk the stadium clockwise in radii from three o'clock. Only the source moves on this
// chart. The velocities match at each tangent and at ±P/2 (both give the left apex).
static inline float2 orb_emitter(float s, float h, float perimeter) {
    float d = s - perimeter * round(s / perimeter);
    float flat = clamp(abs(d) - 1.570796327, 0.0, 2.0 * h);
    float angle = abs(d) - flat;
    return float2(h - flat + cos(angle), copysign(sin(angle), d));
}

// Two scattering lengths for the same source. Squared Euclidean distance stays regular
// even at the source itself, the centre of the orb and along the entire capsule spine.
static inline float2 orb_scatter(float2 p, float2 emitter, float lip, float body) {
    float2 delta = p - emitter;
    return exp(-dot(delta, delta) / float2(lip * lip, body * body));
}

static inline float4 orb_capsule_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                        float voice, float pulse, float phase, float dock_t, float zoom) {
    const float pi = 3.141592654;
    float z = clamp(zoom, 0.5, 4.0);
    float radius = max(min(half_sz.x, half_sz.y), 1.0);
    float2 q = p / radius;
    float h = max(0.0, half_sz.x / radius - 1.0);
    float perimeter = 2.0 * pi + 4.0 * h;
    float dock = saturate(dock_t);
    float syl = saturate(pulse);
    float v = smoothstep(0.03, 0.92, voice);
    float energy = 0.56 * v + 0.44 * syl;
    bool warm = mat == 9 || mat == 12;
    bool rich = mat == 11 || mat == 12;
    float fit = mat == 11 ? 0.84 : (mat == 12 ? 1.14 : 1.0);

    // Keep local radians near the landing so a collapsing flat can't tow the head
    // backwards. The two limits at nine o'clock differ by exactly one perimeter.
    float a = phase - (2.0 * pi) * round(phase / (2.0 * pi));
    float s = a + copysign(2.0 * h * smoothstep(1.25, pi, abs(a)), a);

    // Five overlapping Gaussians form one asymmetric, C-infinity spatial kernel.
    // The trailing shoulders spread into matched pairs as the head comes to rest.
    float span = fit * (0.46 + 0.16 * v + 0.24 * syl);
    float step_r = mix(0.52 + 0.13 * energy, span, dock);
    float core = mix(0.37 + 0.11 * energy, 1.12 * span, dock);
    float near_w = mix(0.56 + 0.14 * energy, 1.17 * span, dock);
    float far_w = mix(0.74 + 0.16 * energy, 1.17 * span, dock);
    float reach = mix((rich ? 0.83 : 0.68) + 0.19 * energy, fit * (0.46 + 0.18 * energy), dock);
    float2 head = orb_scatter(q, orb_emitter(s, h, perimeter), core, reach);
    float2 shoulder = orb_scatter(q, orb_emitter(s - step_r, h, perimeter), near_w, reach)
                    + dock * orb_scatter(q, orb_emitter(s + step_r, h, perimeter), near_w, reach);
    float2 wing = orb_scatter(q, orb_emitter(s - 2.0 * step_r, h, perimeter), far_w, reach)
                + dock * orb_scatter(q, orb_emitter(s + 2.0 * step_r, h, perimeter), far_w, reach);
    float2 front = mix(0.79, 0.57, dock) * head;
    float2 tail = (0.39 + 0.045 * dock * syl) * shoulder + (0.17 + 0.055 * dock * syl) * wing;

    // A single lip shared by the key and the voice light, with a wider inward bevel.
    float width = mix(1.0, fit, dock) * z;
    float lip = rim_profile(depth, 0.76 * z, (0.46 + 0.11 * syl) * width + 0.65 * aa);
    float bevel = rim_profile(depth, 1.42 * width, (1.05 + 0.32 * syl) * width + aa);
    float2 key_delta = q + float2(h + 0.707107, 0.707107);
    float key = exp(-1.24 * dot(key_delta, key_delta));
    float spec = (0.036 + 0.235 * key) * lip + 0.028 * key * bevel;
    float wall = (0.78 * lip + 0.41 * bevel) * (0.38 + 0.59 * v + 0.65 * syl);
    float body = (0.045 + 0.16 * v + 0.15 * syl) * mix(rich ? 1.18 : 0.94, 0.75 * fit, dock);
    float hot = dot(front, float2(wall, body));
    float cool = dot(tail, float2(wall, body));
    float3 pearl = warm ? float3(1.0, 0.956, 0.845) : float3(1.0, 0.996, 0.99);
    float3 ice = warm ? float3(0.43, 0.91, 0.95) : float3(0.79, 0.90, 1.0);
    float3 rgb = float3(0.97, 0.98, 1.0) * spec + pearl * hot + ice * cool;

    // Roll off the shared radiant power without clipping or a hue-dependent knee.
    float power = spec + hot + cool;
    // Taper radiance across the actual subpixel boundary. Clamping outside depth to
    // zero leaves a bright shelf on partially covered pixels as the orb breathes.
    float gain = smoothstep(-aa, 1.55 * aa, depth) * rsqrt(1.0 + power * power);
    float hair = 0.54 * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    float opacity = power * gain;
    return float4(rgb * gain, opacity + hair * (1.0 - opacity));
}

// ---------------------------------------------------------------------------------------------
// Direction Gallery (materials 20..25): six Orb -> right-rim studies between v6 and v7.
//   20 d1 Pure Pearl thin-rim comet        21 d2 whisper halo + orbiting glint
//   22 d3 stealth orb -> voice-lit arc     23 d4 breathing core -> right rim
//   24 d5 lower crystal horizon            25 d6 Ivory & Sea-Glass thin-rim comet
// Lights live in the 0-3 pt glass edge (d4's breath is the one interior light and it leaves
// before the first word). Every field is a Euclidean or even function, so there is no atan2
// cut on the midline, and voice + syllable gains start near zero so silence stays calm.
// ---------------------------------------------------------------------------------------------
static inline float dir_lobe(float2 q, float2 e, float w) {
    float2 d = q - e;
    return exp(-dot(d, d) / (w * w));
}

// The right cap's own unit circle (centre (h, 0) in radii). On the orb it is the wall itself;
// once the glass opens, the far half of the path sinks deep inside the capsule, so an orbiting
// light only ever reaches the right cap and about one radius of either flat.
static inline float2 dir_emitter(float a, float h) { return float2(h + cos(a), sin(a)); }

// Five-lobe C-infinity comet: head plus two trailing shoulders; the leading pair grows in with
// `dock` so the resting light is symmetric about the right apex. x = head, y = tail.
// As the glass opens (`far` -> 1) lobes on the left half of the path dim smoothly, so the light
// visibly blooms from the right instead of crossing over the first word.
static inline float dir_side(float a, float far) { return mix(1.0, smoothstep(-0.85, 0.35, cos(a)), far); }

static inline float2 dir_comet(float2 q, float h, float a, float dock, float far, float st, float w0, float w1, float w2) {
    float head = dir_side(a, far) * dir_lobe(q, dir_emitter(a, h), w0);
    float sh = dir_side(a - st, far) * dir_lobe(q, dir_emitter(a - st, h), w1)
             + dock * dir_side(a + st, far) * dir_lobe(q, dir_emitter(a + st, h), w1);
    float wing = dir_side(a - 2.0 * st, far) * dir_lobe(q, dir_emitter(a - 2.0 * st, h), w2)
               + dock * dir_side(a + 2.0 * st, far) * dir_lobe(q, dir_emitter(a + 2.0 * st, h), w2);
    return float2(mix(0.82, 0.60, dock) * head, 0.40 * sh + 0.18 * wing);
}

// Unsigned wall arc length from three o'clock in radii (v7's gather coordinate). Only read
// through an even bell, so the |y| fold at the right apex stays smooth.
static inline float dir_wall_arc(float2 q, float h, float depth_r) {
    float axis = clamp(q.x, -h, h);
    float dx = q.x - axis;
    float left = min(dx, 0.0);
    float angle = atan2(length(float2(q.y, 0.12 * left * left)), dx);
    return h - axis + angle + depth_r * sin(angle) * cos(angle);
}

static inline float4 orb_directions_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                           float voice, float pulse, float phase, float dock_t, float zoom) {
    float z = clamp(zoom, 0.5, 4.0);
    float radius = max(min(half_sz.x, half_sz.y), 1.0);
    float2 q = p / radius;
    float fh = max(half_sz.x - radius, 0.0);
    float h = fh / radius;
    float open = smoothstep(0.0, 26.0 * z, fh);
    float dock = saturate(dock_t);
    float v = smoothstep(0.03, 0.92, voice);
    float syl = saturate(pulse);
    float e = 0.56 * v + 0.44 * syl;
    float far = smoothstep(0.0, 10.0 * z, fh);
    int d = mat - 20;

    // Shared glass: one quiet top-left catchlight on the lip and a 0-3 pt light band.
    float lip = rim_profile(depth, 0.74 * z, (0.44 + 0.10 * syl) * z + 0.65 * aa);
    float bevel = rim_profile(depth, 1.40 * z, (0.92 + 0.26 * syl) * z + aa);
    float window = 1.0 - smoothstep(2.1 * z, 3.0 * z, depth);
    float band = (0.80 * lip + 0.42 * bevel) * window;
    float2 key_delta = q + float2(h + 0.707107, 0.707107);
    float key = exp(-1.24 * dot(key_delta, key_delta));
    float spec = (0.034 + 0.215 * key) * lip;

    float hot = 0.0;
    float cool = 0.0;
    if (d == 0 || d == 5) {
        // Thin rim comet: calm drift in silence, brighter and faster with the voice, then a
        // symmetric syllable-pulsing right-rim bloom once it docks.
        float span = 0.42 + 0.14 * v + 0.26 * syl;
        float st = mix(0.50 + 0.12 * e, span, dock);
        float w0 = mix(0.34 + 0.10 * e, 1.10 * span, dock);
        float w1 = mix(0.50 + 0.12 * e, 1.15 * span, dock);
        float w2 = mix(0.66 + 0.14 * e, 1.15 * span, dock);
        float2 c = dir_comet(q, h, phase, dock, far, st, w0, w1, w2);
        float amp = mix(0.14 + 0.62 * v + 0.60 * syl, 0.14 + 0.62 * v + 1.15 * syl, dock);
        hot = c.x * band * amp;
        cool = c.y * band * amp;
    } else if (d == 1) {
        // Whisper halo (faint, even, breathing) plus one silky glint; the halo gathers to the right.
        float s = dir_wall_arc(q, h, depth / radius);
        float gather = bell(s * open / (0.70 + 0.12 * v + 0.20 * syl));
        float halo = mix(0.035 + 0.065 * v + 0.05 * syl, 0.14 + 0.50 * v + 1.05 * syl, open) * gather;
        float glint = dir_side(phase, far) * dir_lobe(q, dir_emitter(phase, h), 0.24 + 0.06 * e)
                    * (0.32 + 0.55 * v + 0.45 * syl) * (1.0 - 0.7 * dock);
        float thin = (0.95 * lip + 0.25 * bevel) * window;
        hot = band * glint + 0.45 * thin * halo;
        cool = 0.20 * band * glint + 0.62 * thin * halo;
    } else if (d == 2) {
        // Stealth: nothing but the catchlight until the voice ignites an arc whose length,
        // brightness and speed follow vocal energy; docked it is pure syllable flashes.
        float ignite = smoothstep(0.04, 0.40, 0.75 * v + 0.55 * syl);
        float span = 0.40 + 0.12 * v + 0.24 * syl;
        float st = mix(0.22 + 0.50 * e, span, dock);
        float w = mix(0.26 + 0.08 * e, 1.10 * span, dock);
        float2 c = dir_comet(q, h, phase, dock, far, st, w, 1.15 * w, 1.30 * w);
        float crisp = (1.0 * lip + 0.25 * bevel) * window;
        float amp = mix(ignite * (0.30 + 0.70 * v + 0.60 * syl), 0.02 + 0.30 * v * syl + 1.25 * syl, dock);
        hot = c.x * crisp * amp;
        cool = c.y * crisp * amp;
    } else if (d == 3) {
        // One soft Gaussian breath inside the orb; it narrows, fades and hands over to a thin
        // right-rim glow as the glass opens (no edge light at all on the orb).
        float leave = smoothstep(0.0, 12.0 * z, fh);
        float2 dq = q - float2(h + 0.35 * leave, 0.0);
        float sig = (0.26 + 0.05 * v + 0.07 * syl) * (1.0 - 0.45 * leave);
        float fade = (1.0 - leave) * (1.0 - leave);
        float breath = exp(-dot(dq, dq) / (sig * sig)) * (0.018 + 0.075 * v + 0.095 * syl) * fade;
        float s = dir_wall_arc(q, h, depth / radius);
        float rim = band * bell(s / (0.62 + 0.12 * v + 0.22 * syl)) * open * (0.12 + 0.48 * v + 0.95 * syl);
        hot = 0.45 * breath + 0.55 * rim;
        cool = 0.55 * breath + 0.45 * rim;
    } else {
        // Lower crystal horizon: a tapered crescent resting on the bottom curve, rocking with the
        // voice, that slides up the bottom-right curve onto the right rim as the glass opens.
        float2 rel = q - float2(h, 0.0);
        float slide = smoothstep(0.0, 1.0, max(dock, open));
        float rock = (0.10 + 0.22 * v + 0.10 * syl) * sin(phase) * (1.0 - slide);
        float th = mix(1.570796 + rock, 0.0, slide);
        float cosang = dot(rel, float2(cos(th), sin(th))) * rsqrt(dot(rel, rel) + 0.04);
        float ang = exp(mix(2.0, 3.2, slide) * (cosang - 1.0));
        float cres = rim_profile(depth, (0.70 + 0.95 * ang) * z, (0.42 + 0.85 * ang + 0.15 * syl) * z + 0.65 * aa)
                   * (1.0 - smoothstep(3.0 * z, 3.8 * z, depth)) * ang;
        float amp = mix(0.10 + 0.48 * v + 0.42 * syl, 0.12 + 0.46 * v + 0.95 * syl, slide);
        hot = cres * amp * ang;
        cool = cres * amp * (0.55 + 0.45 * (1.0 - ang));
    }

    bool warm = d == 5;
    float3 pearl = warm ? float3(1.0, 0.956, 0.845) : float3(1.0, 0.996, 0.99);
    float3 ice = warm ? float3(0.43, 0.91, 0.95) : float3(0.76, 0.89, 1.0);
    float3 rgb = float3(0.97, 0.98, 1.0) * spec + pearl * hot + ice * cool;
    float power = spec + hot + cool;
    float gain = smoothstep(-aa, 1.55 * aa, depth) * rsqrt(1.0 + power * power);
    float hair = 0.54 * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    float opacity = power * gain;
    return float4(rgb * gain, opacity + hair * (1.0 - opacity));
}
// ---------------------------------------------------------------------------------------------
// Perimeter-Wrap Rim Comet + Non-Rolling Voice Inner Glow (materials 26..31):
//   - Razor-clean 0-3 pt glass-bevel comet speeds up with speech, whips smoothly around the
//     expanding capsule perimeter (full wrap or forward sweep), and blooms into the right rim!
//   - Subtle, NON-ROLLING voice-timed 2D inner glow breathes softly in the orb and settles right
//     behind the right curved glass wall on the open capsule (zero rolling spotlight over words!).
//   26: Pure Pearl · Full Whip Wrap + Subtle Inner    27: Pure Pearl · Quick Sweep + Subtle Inner
//   28: Pure Pearl · Long Ribbon Wrap + Whisper Inner 29: Pure Pearl · Full Wrap + Plush Inner
//   30: Ivory & Sea-Glass · Full Wrap + Subtle Inner  31: Glacier Pearl · Long Ribbon + Cool Inner
// ---------------------------------------------------------------------------------------------
// Live Words comparison: change dispersion in the emitter, never in
// glyph coverage. The original point spread and the single lip stay put.
static inline float3 rim_spectrum(int mat, float depth, float2 q, float energy, float pulse,
                                  float dock, float cap, float lip, float hot, float cool,
                                  float3 pearl, float3 ice) {
    float power = hot + cool;
    float3 base = hot*pearl + cool*ice;
    if (mat == 46 || mat == 47) {
        // Blue travels just inside the glass, amber grazes the outer face.
        // Broaden the spread around the two shoulders in the second sample.
        bool broad = mat == 47;
        float skew = q.y * (broad ? .72f : .21f);
        float d = depth - .91f - skew;
        float shift = (broad ? .56f : .28f) + .15f*energy;
        float width = (broad ? 1.08f : .58f) + .14f*pulse;
        float3 split = float3(bell((d+shift)/width),bell(d/width),bell((d-shift)/width));
        float3 tint = mix(float3(1,.49,.15),float3(.12,.52,1),smoothstep(-.52f,.58f,d));
        float3 light = mix(tint,split,.72f);
        float strength = dock*cap*(.42f+.39f*energy+.15f*pulse);
        return mix(base, power*light, strength);
    }
    // Wine-dark transmitted light under a moving wet highlight. Change
    // absorption continuously between the launch, landing and talking.
    float skin = lip * (.32f+.68f*energy);
    float focus = bell((q.y+.46f-.81f*pulse)/.43f);
    float3 wine = float3(.63,.003,.027);
    float3 red = float3(1,.014,.044);
    if (mat == 48) {
        float3 ruby = mix(wine,red,.32f+.68f*skin);
        return power*mix(ruby,float3(1,.53,.43),.62f*skin*focus);
    }
    if (mat == 49) {
        float3 body = mix(wine,red,.59f+.41f*bell((depth-1.25f)/1.52f));
        float gleam = bell((depth-.72f)/.39f)*focus*(.21f+.55f*pulse);
        return power*mix(body,float3(1,.39,.24),gleam);
    }
    // Flare: the brightest part of the red moves up the curve at onset.
    float flash = bell((q.y-.56f+1.16f*pulse)/.61f);
    float3 fire = mix(float3(.91,.006,.028),float3(1,.17,.032),flash);
    return power*mix(fire,float3(1,.76,.56),skin*flash*.85f);
}

static inline float4 orb_wrap_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                     float voice, float pulse, float phase, float dock_t, float zoom, float4 action) {
    const float pi = 3.141592654;
    float z = clamp(zoom, 0.5, 4.0);
    float radius = max(min(half_sz.x, half_sz.y), 1.0);
    float2 q = p / radius;
    float fh = max(half_sz.x - radius, 0.0);
    float h = fh / radius;
    float perimeter = 2.0 * pi + 4.0 * h;
    float open = smoothstep(0.0, 26.0 * z, fh);
    float dock = saturate(dock_t);
    // Uncompressed small-signal responsiveness + dedicated soft-knee peak ceiling below!
    float v = smoothstep(0.03, 0.92, voice);
    float syl = saturate(pulse);
    float energy = 0.55 * v + 0.45 * syl;
    int m = mat - 26;

    bool is_whisper_core = (m == 1 || m == 3 || mat >= 46);
    bool is_subtle_in = (m == 2 || m == 3);
    bool is_warm      = (m == 4);
    bool is_cool      = (m == 5);

    // Map continuous angle `phase` cleanly onto the FULL expanding stadium perimeter `perimeter`,
    // so during the accelerated launch wrap the comet rides strictly around the outer glass bevel!
    float a = phase - (2.0 * pi) * round(phase / (2.0 * pi));
    float s = a * (perimeter / (2.0 * pi));

    // Small Orb & Launch Wrap (dock=0): Exacerbated Edge + Whisper Inside (Preset 03: sleek 0.84 comet!)
    float st = 0.44 + 0.13 * energy;
    float w0 = 0.32 + 0.09 * energy;
    float w1 = 0.45 + 0.12 * energy;
    float w2 = 0.59 + 0.15 * energy;
    float wrap_hot = 0.0, wrap_cool = 0.0;
    if (depth < 3.05 * z && dock < 1.0) {
        float c0 = dir_lobe(q, orb_emitter(s, h, perimeter), w0);
        float c1 = dir_lobe(q, orb_emitter(s - st, h, perimeter), w1);
        float c2 = dir_lobe(q, orb_emitter(s - 2.0 * st, h, perimeter), w2);
        wrap_hot = 0.86 * c0;
        wrap_cool = 0.40 * c1 + 0.18 * c2;
    }

    // Expanded Talking Capsule (dock=1): focused Pure Pearl right-rim bloom!
    // Smooth exponential falloff along the top & bottom shoulders melts cleanly to DARK smoked obsidian
    // across the left 75% of the pill (ZERO whole-pill over-glow, ZERO abrupt arc cutoff!).
    // When the lock opens, carry the voice along the two shoulders to the
    // letter inlet. Keep the apex on the real glass and the center dark.
    float dx_from_cap = max(0.0, h - q.x) / (1.f + .48f * action.x);
    float right_cap   = smoothstep(h - 0.95, h + 0.95, q.x);
    float right_apex  = exp(-0.54 * q.y * q.y) * right_cap;
    float cap_tail    = exp(-dx_from_cap / (1.28 + 0.48 * energy));
    float bar_tail    = exp(-dx_from_cap / (2.25 + 0.70 * energy));
    float dock_hot    = 0.64 * right_apex + 0.28 * cap_tail;
    float dock_cool   = 0.50 * cap_tail + 0.14 * bar_tail;

    float rim_hot  = mix(wrap_hot,  dock_hot,  dock);
    float rim_cool = mix(wrap_cool, dock_cool, dock);

    // Razor-clean 0-3 pt outer glass border band (exacerbated crisp outer lip!):
    float lip    = rim_profile(depth, 0.72 * z, (0.42 + 0.09 * syl) * z + 0.65 * aa);
    float bevel  = rim_profile(depth, 1.38 * z, (0.86 + 0.22 * syl) * z + aa);
    float window = 1.0 - smoothstep(2.10 * z, 3.05 * z, depth);
    float band   = (0.88 * lip + 0.36 * bevel) * window;

    // Quiet Smoked Whisper Obsidian top-left catchlight (only subtle glass framing on the left side!).
    float2 key_delta = q + float2(h + 0.707107, 0.707107);
    float key  = exp(-1.24 * dot(key_delta, key_delta));
    float spec = (0.032 + 0.20 * key) * lip;

    // Seamless Hole-Free Orb -> Focused Pure-Pearl Right-Rim morph across `dock`:
    //   m=0 (1): Pure Edge Orb (ZERO inner ring / ZERO hole!) -> Balanced Right (0.58)
    //   m=1 (2): Soft Pearl Core Orb (center-filled dome!)    -> Balanced Right (0.58)
    //   m=2 (3): Pure Edge Orb (ZERO inner ring / ZERO hole!) -> Subtle Inside (0.26)
    //   m=3 (4): Velvet Translucent Orb (even droplet sheen!) -> Subtle Inside (0.26)
    float rim_k   = mix(1.26, is_subtle_in ? 0.94 : 0.88, dock);
    float bleed_k = is_subtle_in ? 0.26 : 0.58;
    float peak_k  = mix(0.58, is_subtle_in ? 0.78 : 0.82, dock);

    // Crisp outer rim bloom: razor orbiting glint on orb -> focused Pure Pearl right curve when talking!
    // ZERO 360-deg ring glow on orb or pill (eliminates both the orb donut ring & whole-bar over-glow!).
    float wrap_flash = open * (1.0 - dock) * 0.28;
    float rim_amp = mix(0.24 + 0.58 * v + 0.52 * syl + wrap_flash, 0.26 + 0.42 * v + 0.56 * syl, dock) * rim_k;
    float hot  = rim_hot  * band * rim_amp;
    float cool = rim_cool * band * rim_amp;

    // Orb interior (dock=0): NEVER use an inward-decaying wall ring (which creates a dark center donut hole!).
    //   - Pure Edge    (m=0,2): completely clean dark smoked glass core (0.0)
    //   - Whisper Core (m=1,3): ultra-subtle center pearl breath (~35% of Soft Core, halfway to Pure Edge!)
    float orb_fade = (1.0 - dock) * (1.0 - smoothstep(0.0, 14.0 * z, fh));
    float orb_fill = 0.0;
    if (orb_fade > 0.001 && is_whisper_core) {
        float r2 = dot(q, q);
        float shape = exp(-1.35 * r2);
        orb_fill = (0.001 + 0.022 * (0.52 * v + 0.48 * syl)) * shape * orb_fade;
    }

    // Expanded capsule interior (dock=1): tightly right-focused, edge-fused inner bevel glow right where
    // incoming words emerge through the Rich 1.9x Loupe (ZERO wash across the rest of the pill!).
    float dock_inner = 0.0;
    if (dock > 0.001) {
        float depth_reach = (3.6 + 3.6 * cap_tail) + 1.8 * energy;
        float wall_sheen  = exp(-depth / (depth_reach * z));
        dock_inner = (0.014 + 0.095 * v + 0.105 * syl) * wall_sheen * (cap_tail * cap_tail) * bleed_k * dock;
    }

    hot  += 0.42 * orb_fill + 0.36 * dock_inner;
    cool += 0.66 * orb_fill + 0.74 * dock_inner;

    float3 pearl = is_warm ? float3(1.00, 0.956, 0.855)
                           : (is_cool ? float3(0.95, 0.985, 1.00) : float3(1.00, 0.996, 0.99));
    float3 ice   = is_warm ? float3(0.42, 0.90, 0.94)
                           : (is_cool ? float3(0.54, 0.82, 1.00) : float3(0.78, 0.90, 1.00));
    float3 emission = pearl * hot + ice * cool;
    if (mat >= 46) {
        // The red studies light the orb too. Keep any extra bounce inside
        // the right bevel, and include it in the existing soft knee.
        if (mat == 49 || mat == 50) {
            float bounce = bell((depth/z-1.62f)/(mat == 49 ? 3.65f : 2.75f));
            hot += bounce*dock*cap_tail*cap_tail*(.048f+.22f*energy+.12f*syl);
        }
        emission = rim_spectrum(mat, depth/z, q, energy, syl, dock, cap_tail, lip, hot, cool, pearl, ice);
    }
    // Tint the existing glancing reflection, including the initial orbit.
    // The traveling head stays brighter than the wine-colored glass.
    float3 glint = mat >= 48 ? float3(1,.19,.23) : float3(.97,.98,1);
    if (mat >= 48) {
        float edge = lip * (.065f + .095f*orb_fade);
        spec += edge;
        emission += float3(.10,.045,.023)*wrap_hot*band*energy*(1.f-dock);
    }
    // The hover and voice share the same bevel, peak ceiling and coverage.
    float3 focus = control_light(q, h, depth / z, band, action);
    float3 rgb = glint * spec + emission + focus;
    float power = spec + hot + cool + max(focus.r, max(focus.g, focus.b));
    float knee = power / peak_k;
    float gain = smoothstep(-aa, 1.55 * aa, depth) * rsqrt(1.0 + knee * knee);
    float hair = 0.54 * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    float opacity = power * gain;
    return float4(rgb * gain, opacity + hair * (1.0 - opacity));
}

// ---------------------------------------------------------------------------------------------
// Classic Hex Real-Microphone Glow Bar reborn in Smoked Whisper Obsidian Liquid Glass:
//   Faithful to classic Hex's slim capsule + full-width luminous center beam + peak-expanding glow!
//   44: Pure Pearl & Glacier Ice Liquid Glass Glow Bar
//   45: Classic Hex Ruby-White Liquid Glass Glow Bar
// ---------------------------------------------------------------------------------------------
static inline float4 classic_glow_bar_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                             float voice, float pulse, float zoom) {
    float z = clamp(zoom, 0.5, 4.0);
    float2 q = p / z;
    float2 hsz = half_sz / z;
    float R = max(min(hsz.x, hsz.y), 1.0);
    float v = smoothstep(0.02, 0.92, voice);
    float pk = saturate(pulse);
    float act = 0.16 + 0.84 * saturate(0.62 * v + 0.48 * pk);
    bool is_ruby = (mat == 45);

    // Classic Hex rounded-capsule central microphone beam + peak-driven horizontal expansion:
    float span = max(hsz.x - 10.5, 6.0);
    float2 bp = q - float2(0.0, 0.0);
    // 1. Broad inner aura around the horizontal beam
    float d_aura = max(length(max(abs(bp) - float2(span, 1.3), 0.0)) - 1.3, 0.0);
    float aura = exp2(-(d_aura * d_aura) / 5.5) * act;
    // 2. Razor-clean full-width luminous white/pearl core beam down the center
    float d_core = max(length(max(abs(bp) - float2(span - 1.0, 0.55), 0.0)) - 0.55, 0.0);
    float core = exp2(-(d_core * d_core) / (1.05 + 0.35 * pk)) * (0.34 + 0.66 * act);
    // 3. Peak-driven expanding horizontal glow (classic Hex peak_half_width = span * min(peak + 0.45, 1.0))
    float pk_w = span * min(0.40 + 0.65 * saturate(0.50 * v + 0.65 * pk), 1.0);
    float d_pk = max(length(max(abs(bp) - float2(pk_w, 1.8), 0.0)) - 1.8, 0.0);
    float pk_glow = exp2(-(d_pk * d_pk) / 14.0) * smoothstep(0.03, 0.25, v + pk) * (0.45 + 0.55 * pk);

    // Sculpted Liquid Glass outer lip & quiet top-left catchlight + subtle voice-coupled inner edge:
    float lip = rim_profile(depth, 0.70 * z, 0.44 * z + 0.65 * aa);
    float bevel = rim_profile(depth, 1.35 * z, 0.90 * z + aa);
    float window = 1.0 - smoothstep(2.05 * z, 3.0 * z, depth);
    float band = (0.85 * lip + 0.35 * bevel) * window;

    float2 nq = p / max(min(half_sz.x, half_sz.y), 1.0);
    float fh = max(half_sz.x - min(half_sz.x, half_sz.y), 0.0) / max(min(half_sz.x, half_sz.y), 1.0);
    float2 key_delta = nq + float2(fh + 0.707107, 0.707107);
    float key = exp(-1.24 * dot(key_delta, key_delta));
    float spec = (0.038 + 0.22 * key) * lip;
    float edge_voice = band * (0.08 + 0.26 * v + 0.22 * pk);

    float in_mask = smoothstep(0.6 * z, 2.2 * z, depth);
    float3 accent = is_ruby ? float3(1.00, 0.24, 0.26) : float3(0.76, 0.90, 1.00);
    float3 core_c = is_ruby ? float3(1.00, 0.97, 0.96) : float3(1.00, 0.996, 0.99);

    float3 rgb = float3(0.97, 0.98, 1.0) * spec
               + accent * (edge_voice + (0.58 * aura + 0.62 * pk_glow) * in_mask)
               + core_c * (0.88 * core * in_mask);

    float power = spec + edge_voice + (0.58 * aura + 0.62 * pk_glow + 0.88 * core) * in_mask;
    float knee = power / 0.92;
    float gain = smoothstep(-aa, 1.55 * aa, depth) * rsqrt(1.0 + knee * knee);
    float hair = 0.54 * (1.0 - smoothstep(0.0, 0.42 * z + aa, depth));
    float opacity = power * gain;
    return float4(rgb * gain, opacity + hair * (1.0 - opacity));
}

// Signed thread distance is measured in pill half-heights. A narrow
// undercut keeps the caustic readable even over a bright wallpaper tile.
static inline float4 clear_thread(float dy, float width, float split, float power, float polarity) {
    float core = bell(dy / width);
    float warm = bell((dy - polarity * split) / (width * 1.34));
    float cold = bell((dy + polarity * split) / (width * 1.34));
    float halo = bell(dy / (.072 + split));
    float3 light = float3(1., .95, .86) * core * .82
                 + float3(1., .35, .036) * warm * .65
                 + float3(.03, .30, 1.) * cold * .95
                 + float3(.12, .14, .21) * halo * .29;
    float alpha = .89 * halo + .48 * max(core, max(warm,cold));
    return float4(light, alpha) * power;
}

static inline float4 clear_prism(float2 uv, float4 wave, float px) {
    float p = wave.x, v = wave.y, hit = wave.z;
    float x = uv.x, y = uv.y;
    float env = 1.0 - smoothstep(.12, .86, abs(x));
    float strength = (.64 + .07 * sin(p) + .38 * v + .14 * hit) * env;
    float w = max(px * 1.24, .015 + .009 * v);
    float4 result;
    if (wave.w < 5.5) {
        // A pinned fundamental with travelling second and third partials.
        float a = 6.9*x, b = 13.8*x - 3.*p, c = 20.7*x + 2.*p;
        float k = .49 * sin(2.*p + .6);
        float shift = k * sin(a) + .28 * sin(b) + .11 * cos(c);
        float slope = k*cos(a) + .56*cos(b) - .33*sin(c);
        float path = env * (.013 * sin(a-p) + (.85*v+.13*hit) * shift);
        float bend = smoothstep(.16, .78, abs(slope)) * v;
        result = clear_thread((y-path) * rsqrt(1. + 2.2*slope*slope*v*v*env*env),
                              w, .073*bend, strength, 1.);
    } else if (wave.w < 6.5) {
        // Common travel plus an antisymmetric mode: the two threads meet
        // organically at moving zero crossings, never as straight sticks.
        float mid = env * (.017 + .15*v) * sin(5.*x - p);
        float gap = env * (.009 + .49*v + .085*hit) *
                    (.82*sin(8.4*x + 2.*p) + .22*cos(13.2*x - 3.*p));
        float node = bell(gap / .072) * v;
        float split = .018*v + .054*node;
        float4 a = clear_thread(y-mid-gap, w, split, strength, 1.);
        float4 b = clear_thread(y-mid+gap, w, split, strength, -1.);
        result = a * float4(.94,.81,.67,.91) + b * float4(.50,.71,1.,.86);
        result.rgb += node * env * bell((y-mid) / .041) * float3(.29,.37,.48);
    } else {
        // A single tilted lenticular iris. Two polished arcs focus to a
        // sharp pearl at rest and open into a hollow spectral aperture.
        float tilt = v * (.28*sin(2.*p + .9) + .10*cos(p));
        float2 z = float2(x*2.94, y);
        float2 lens = float2(z.x + tilt*z.y, z.y - tilt*z.x);
        float rx = .38 + .79*v + .19*hit;
        float ry = .016 + .19*v + .105*hit;
        float u = lens.x / rx;
        float arch = ry * max(0., 1. - u*u);
        float mask = 1. - smoothstep(.42,1.06,abs(u));
        mask *= .78 + .22 * sin(3.*u + p) * tanh(20.*lens.y);
        float4 arc = clear_thread(abs(lens.y) - arch, w * .93, .041*v,
                                  mask * (.53 + .47*v), 1.);
        float center = bell(lens.x / (.091 + .12*v)) * bell(lens.y / (.029+.050*v));
        float glint = bell(lens.x / (.45+.68*v)) * bell(lens.y / w);
        float3 tint = mix(float3(1.,.43,.08), float3(.11,.44,1.), smoothstep(-.56,.56,u));
        result = arc * float4(.32 + .87*tint, 1.)
               + float4(tint * glint * .59 + center * float3(1.,.96,.83), glint + center);
    }
    result.rgb = 1. - exp(-1.55 * result.rgb);
    result.a = saturate(result.a);
    return result;
}
static inline QuadFOut hex_hud(device const QuadInst &q, float2 p, float2 half_sz,
                                float d, float aa, float coverage, float2 pixel_pos) {
    if (coverage <= 0.0005) discard_fragment();
    float2 uv = p / max(half_sz, float2(0.5));
    float4 params = float4(q.shadow);
    float depth = max(0.0, -d);
    float lower = smoothstep(-0.32, 0.95, uv.y);
    float side = pow(abs(uv.x), 5.0);
    float grazing = saturate(0.06 + lower * 0.84 + side * 0.52);
    float outer = bell((depth - 0.34) / max(0.32, aa));
    float3 ink = float3(q.second_ink.rgb);
    float3 rgb;
    float alpha;

    if (q.kind == QUAD_INSET_GLASS && params.z == 60.f) {
        float radius = max(half_sz.y, 1.f);
        float band = rim_profile(depth, .72f, .42f + .65f * aa);
        rgb = control_light(p / radius, half_sz.x / radius - 1.f, depth, band, float4(q.fill));
        alpha = max(rgb.r, max(rgb.g, rgb.b));
    } else if (q.kind == QUAD_SIRI_CAUSTIC && float(q.border.w) > 4.5) {
        float4 prism = clear_prism(uv, float4(q.border), aa / max(.75, half_sz.y));
        rgb = prism.rgb;
        alpha = prism.a;
    } else if (q.kind == QUAD_SIRI_CAUSTIC && float(q.border.w) > 2.5) {
        float4 wave = float4(q.border);
        float voice = saturate(wave.y);
        float pulse = saturate(wave.z);
        float px = aa / max(0.75, half_sz.y);
        float3 light = (wave.w < 3.5) ? whisper_horizon(uv, wave.x, voice, pulse, px)
                                      : liquid_mercury(uv, wave.x, voice, pulse, px);
        light = 1.0 - exp(-1.15 * light); // soft shoulder: color survives, nothing blows out
        // Velvety obsidian dome over a clearer crystal belly.
        float dome = 1.0 - smoothstep(-0.40, 0.70, uv.y + 0.10 * side);
        float body = (0.34 + 0.58 * dome) * params.z;
        float rim = params.y * grazing * (0.42 * outer + 0.055 * exp(-depth * 0.36));
        rgb = light + ink * rim + float3(0.0004, 0.0005, 0.0009) * body;
        alpha = saturate(body + rim + 0.6 * max(light.r, max(light.g, light.b)));
    } else if (q.kind == QUAD_SIRI_CAUSTIC) {
        float4 wave = float4(q.border);        // Velvety obsidian top dome fading cleanly to crystal-clear lower refraction belly!
        float dome = 1.0 - smoothstep(-0.20, 0.58, uv.y + 0.14 * side);
        float3 ray = prism_crossing_waves(uv, wave, params.w, aa / max(0.75, half_sz.y));
        // ONE single delicate Fresnel glass catchlight along the bottom & curved sides (zero double rim!).
        float rim = params.y * grazing * (0.42 * outer + 0.055 * exp(-depth * 0.36));
        float mist = (0.025 + 0.065 * bell(2.0 * uv.x)) * lower * lower;
        float body = 0.22 + 0.74 * dome * params.z;
        rgb = ray + ink * (mist + rim) + float3(0.0005, 0.0006, 0.0012) * body;
        alpha = saturate(body + rim + mist);
    } else if (params.z > 0.5) {
        float4 extra = float4(q.border);
        float4 g = liquid_glass_rim(p, half_sz, -d, aa, int(round(params.z)), params.w, extra.y, extra.x, extra.w, extra.z, float4(q.fill));
        rgb = g.rgb * params.y;
        alpha = g.a * params.y;
    } else {
        // QUAD_INSET_GLASS: strictly ONE single crisp continuous squircle Fresnel rim (ZERO double ring!).
        float direction = 0.5 + 0.5 * cos(2.4 * uv.x + 1.8 * uv.y - 0.65);
        float sheen = params.y * outer * (0.34 + 0.50 * direction + 0.16 * side);
        rgb = ink * sheen;
        alpha = saturate(sheen);
    }

    // Premultiplied linear output with blue-noise dither to prevent dark-gradient banding.
    rgb = saturate(rgb + ign_dither(pixel_pos) * (0.06 + sqrt(saturate(rgb))));
    float fade = coverage * params.x;
    rgb *= fade;
    alpha *= fade;
    float peak = max(rgb.r, max(rgb.g, rgb.b));
    if (q.kind == QUAD_INSET_GLASS) {
        // CAMetalLayer encodes color to sRGB but writes linear alpha. At the
        // faint end of the glow, six visible shades used to get alpha 0 and
        // disappear over native glass. Match coverage to the stored light.
        peak = peak <= .0031308f ? peak * 12.92f : 1.055f * pow(peak, 1.f / 2.4f) - .055f;
        // Round the faintest sample as a unit: no stray RGB under zero alpha.
        if (peak < .5f / 255.f) { rgb = 0.f; peak = 0.f; }
    }
    return quad_over(float4(rgb, max(alpha, peak)));
}

// === HEX_GLYPH_EXTENSION ===
// Continuous-field convex glass loupe & R/G/B IOR dispersion for Live Words.
// Triggered cleanly without ABI changes when clip.w is encoded as 36.0 + mode * 0.01 (mode 1..4).
static inline float hex_sample_glyph_safe(
    texture2d<float> atlas,
    float2 uv0,
    float2 texel,
    float2 c,
    float2 sz
) {
    constexpr sampler s_lin(mag_filter::linear, min_filter::linear, address::clamp_to_edge);
    // Strict border guard inside the glyph's own bitmap so shifted samples NEVER bleed neighbor glyphs!
    float guard = smoothstep(-0.45f, 0.45f, c.x) * smoothstep(-0.45f, 0.45f, sz.x - c.x)
                * smoothstep(-0.45f, 0.45f, c.y) * smoothstep(-0.45f, 0.45f, sz.y - c.y);
    if (guard <= 0.001f) return 0.0f;
    float2 cc = clamp(c, float2(0.25f), max(sz - float2(0.25f), float2(0.25f)));
    return atlas.sample(s_lin, uv0 + cc * texel).r * guard;
}

vertex GlyphVOut glyph_vs(
    uint vid [[vertex_id]],
    uint iid [[instance_id]],
    device const GlyphInst *glyphs [[buffer(0)]],
    constant FrameUniforms &u      [[buffer(1)]]
) {
    device const GlyphInst &g = glyphs[iid];
    float2 px0 = floor(g.pos);
    float2 frac = g.pos - px0;
    float2 grow = ceil(frac);
    float2 sz  = float2(g.size);
    float2 uv0 = float2(g.uv_pos);
    float2 uvs = float2(g.uv_size);
    // Margin on clipped glyphs so the continuous loupe field (up to ~7.6 pt horizontal, ~3 pt vertical
    // displacement at 2x) and channel IOR spread can pull neighbouring letterforms into this quad.
#ifdef HEX_UI_CLIP_RECT
    float2 pad = ((g.clip_ix & 0xFFFFu) < 16384u) ? float2(24.0f, 12.0f) : float2(0.0f, 0.0f);
#else
    float2 pad = (g.clip_ix != 0xFFFFFFFFu) ? float2(24.0f, 12.0f) : float2(0.0f, 0.0f);
#endif

    float2 offs[6] = {
        float2(0.0f, 0.0f), float2(1.0f, 0.0f), float2(0.0f, 1.0f),
        float2(1.0f, 0.0f), float2(1.0f, 1.0f), float2(0.0f, 1.0f)
    };
    float2 o = offs[vid];
    float2 cell = o * (sz + grow + 2.0f * pad) - pad;
    float2 px = px0 + cell;
    float2 pt = px / max(u.scale, 1e-4f);
    float2 ndc = to_ndc_pt(pt, u.viewport_pt);
    GlyphVOut out;
    out.pos = float4(ndc, 0.0f, 1.0f);
    out.uv = uv0 + cell * (uvs / max(sz, float2(1.0f)));
    out.pt = pt;
    out.cell = cell;
    out.color = g.color;
    out.clip_ix = g.clip_ix;
    out.frac = frac;
    out.size = sz;
    return out;
}

#ifdef HEX_UI_CLIP_RECT
fragment float4 glyph_fs(
    GlyphVOut in                  [[stage_in]],
    constant FrameUniforms &u     [[buffer(1)]],
    texture2d<float> atlas        [[texture(0)]],
    device const ClipRect *clips  [[buffer(2)]]
) {
#else
fragment float4 glyph_fs(
    GlyphVOut in                  [[stage_in]],
    texture2d<float> atlas        [[texture(0)]],
    device const float4 *clips    [[buffer(2)]]
) {
#endif
    // Device pixels per point from two affine interpolants (computed before any discard).
    float dpt = dfdx(in.pt.x);
    float px_per_pt = abs(dpt) > 1e-6f ? abs(dfdx(in.cell.x) / dpt) : 2.0f;
    int lens_code = 0;
    float4 c_rect = float4(0.0f);
    float coverage_scale = 1.0f;
#ifdef HEX_UI_CLIP_RECT
    uint pol = in.clip_ix >> 30;
    uint slot = in.clip_ix & 0xFFFFu;
    if (slot < 16384u) {
        ClipRect cr = clips[slot];
        float aa = 0.5f / max(u.scale, 1.0f);
        float cc = clip_coverage(cr, in.pt, aa);
        if (cc <= 0.0005f) discard_fragment();
        coverage_scale = cc;
        c_rect = cr.rect;
        uint feather = (in.clip_ix >> 16) & 0x3FFFu;
        if (feather != 0u) {
            float edge = min(in.pt.y - c_rect.y, c_rect.y + c_rect.w - in.pt.y);
            coverage_scale *= saturate(edge * (64.0f / float(feather)));
        }
        if (c_rect.w > 26.004f && c_rect.w < 26.26f) {
            lens_code = int(round((c_rect.w - 26.0f) * 100.0f));
        }
    }
#else
    if (in.clip_ix != 0xFFFFFFFFu && in.clip_ix < 1024u) {
        c_rect = clips[in.clip_ix];
        if (clip_reject(c_rect, in.pt)) {
            discard_fragment();
        }
        if (c_rect.w > 26.004f && c_rect.w < 26.26f) {
            lens_code = int(round((c_rect.w - 26.0f) * 100.0f));
        }
    }
#endif

    float2 texel = 1.0f / float2(atlas.get_width(), atlas.get_height());
    int lens_side = lens_code / 10; // 0 = right rim, 1 = left rim, 2 = both rims
    int lens_mode = lens_code % 10; // 1=Balanced, 2=Droplet, 3=Whisper, 4=PureCurve, 5=RimLit, 6=RichLoupe, 7=HyperDroplet
    // Codes 8..9 encode the continuous displacement of the outer rim as
    // the controls open. Separate the word mask from that physical lens.
    float wing = 0.f;
    if (lens_mode == 8 || lens_mode == 9) {
        wing = saturate((c_rect.w - 26.f) * 100.f - float(10 * lens_side + 8));
        lens_mode = 6;
    }
    if (lens_mode >= 1 && lens_mode <= 7) {
        // Capsule geometry: 38 pt tall capsule -> semicircular end caps of radius R = 19 pt.
        // c_rect.y is inset 6 pt below the capsule top, so its center sits at c_rect.y + 13 pt.
        float R = 19.0f;
        float cap_cy = c_rect.y + 13.0f;
        float ny = clamp((in.pt.y - cap_cy) / R, -1.0f, 1.0f);
        float wall_inset = R * (1.0f - sqrt(max(0.0f, 1.0f - ny * ny * 0.86f)));

        bool do_left  = (lens_side == 1 || lens_side == 2);
        bool do_right = (lens_side == 0 || lens_side == 2);

        // Distance (pt) from the curved glass wall, measured in the capsule's shared coordinate field.
        float dl = do_left  ? ((in.pt.x - c_rect.x) - wall_inset) : 1000.0f;
        float dr = do_right ? (((c_rect.x + c_rect.z) - in.pt.x) - wall_inset) : 1000.0f;

        // Lens reach W, field strength k (magnification at wall = 1 / (1 - 2k)), vertical stretch ky,
        // curved-wall arc bow, and per-channel glass IOR chromatic spread.
        bool is_drop  = (lens_mode == 2 || lens_mode == 5);
        bool is_rich  = (lens_mode == 6);
        bool is_hyper = (lens_mode == 7);
        float W_l   = is_hyper ? 50.0f : (is_rich ? 46.0f : (is_drop ? 44.0f : ((lens_mode == 3) ? 28.0f : 36.0f)));
        float W_r   = is_hyper ? 36.0f : (is_rich ? 32.0f : (is_drop ? 26.0f : ((lens_mode == 3) ? 20.0f : 24.0f)));
        float kx    = is_hyper ? 0.30f : (is_rich ? 0.23f : (is_drop ? 0.16f : ((lens_mode == 3) ? 0.06f : ((lens_mode == 4) ? 0.13f : 0.11f))));
        float ky    = is_hyper ? 0.74f : (is_rich ? 0.54f : (is_drop ? 0.36f : ((lens_mode == 3) ? 0.12f : ((lens_mode == 4) ? 0.30f : 0.24f))));
        float bow   = is_hyper ? 7.2f  : (is_rich ? 5.0f  : (is_drop ? 3.0f  : ((lens_mode == 3) ? 0.8f  : ((lens_mode == 4) ? 2.4f  : 2.0f))));
        float ior   = (lens_mode == 4) ? 0.0f : (is_hyper ? 0.28f : (is_rich ? 0.22f : (is_drop ? 0.16f : ((lens_mode == 3) ? 0.05f : 0.10f))));
        // For Rich/Hyper right loupes, reveal entering letters sharply right at the curved border (5.5-7.5 pt)
        // so you actually SEE the dramatic convex glass bend & magnification right inside the glowing rim!
        float fade_l_w = is_hyper ? 22.0f : (is_rich ? 24.0f : (is_drop ? 26.0f : ((lens_mode == 3) ? 20.0f : 24.0f)));
        float fade_r_w = is_hyper ? 5.5f  : (is_rich ? 7.5f  : (is_drop ? 14.0f : ((lens_mode == 3) ? 12.0f : 13.0f)));

        // As the metal rim recedes by up to 34 pt, the letters disappear
        // into smoke next to the symbols instead of a second refracting edge.
        float ul = do_left  ? saturate(1.0f - (dl + 34.f * wing) / W_l) : 0.0f;
        float ur = do_right ? saturate(1.0f - (dr + 34.f * wing) / W_r) : 0.0f;
        fade_r_w += 9.f * wing;
        float fl = do_left  ? smoothstep(1.5f, 1.5f + fade_l_w, dl) : 1.0f;
        float fr = do_right ? smoothstep(1.0f, 1.0f + fade_r_w, dr) : 1.0f;
        float edge_fade = fl * fr;
        if (edge_fade <= 0.002f) discard_fragment();

        float u_lens = max(ul, ur);
        if (u_lens > 0.0005f || edge_fade < 1.f) {
            // ONE continuous displacement field D(pt): every pixel looks back into the flat text plane
            // through the same sheet of curved glass. d_src = d + k W u^2 is monotonic (slope 1 - 2ku > 0),
            // so whole words magnify and bend smoothly toward the wall and nothing is ever sampled twice.
            float ny2 = ny * ny;
            float dx = (kx * W_l + bow * ny2) * ul * ul - (kx * W_r + bow * ny2) * ur * ur;
            float sy = 1.0f / (1.0f + ky * u_lens * u_lens);
            float dy = (in.pt.y - cap_cy) * (sy - 1.0f);
            float2 D = float2(dx, dy);

            float2 uv0 = in.uv - in.cell * texel;
            float2 base_c = in.cell - in.frac;
            float spread = ior * u_lens;
            float2 cR = base_c + D * (1.0f + spread) * px_per_pt;
            float2 cG = base_c + D * px_per_pt;
            float2 cB = base_c + D * (1.0f - spread) * px_per_pt;
            float cov_r = hex_sample_glyph_safe(atlas, uv0, texel, cR, in.size);
            float cov_g = hex_sample_glyph_safe(atlas, uv0, texel, cG, in.size);
            float cov_b = hex_sample_glyph_safe(atlas, uv0, texel, cB, in.size);

            float max_c = max(cov_r, max(cov_g, cov_b));
            if (max_c <= 0.002f) discard_fragment();

            float3 brgb = pow(float3(cov_r, cov_g, cov_b), float3(0.85f));
            float ba = pow(max_c, 0.85f);
            float4 col = float4(in.color);
            // Smooth optical darkening on the left exit rim + optional chromatic rim-light wrap on entry (mode 5)!
            float left_dim = 1.0f - 0.56f * ul * ul;
            float3 lit_rgb = col.rgb;
            if (lens_mode == 5 && ur > 0.001f) {
                float3 rim_tint = ny < 0.0f
                    ? mix(float3(0.68f, 0.94f, 1.00f), float3(1.00f, 0.76f, 0.66f), saturate(-ny * 1.3f))
                    : mix(float3(0.68f, 0.94f, 1.00f), float3(0.80f, 0.72f, 1.00f), saturate(ny * 1.3f));
                lit_rgb = mix(lit_rgb, rim_tint, 0.48f * ur * ur);
            }
            return float4(lit_rgb * brgb * left_dim, col.a * ba) * (edge_fade * coverage_scale);
        }
    }
    // Stock crisp glyph path (100% bit-exact for all non-lens UI text & mid-pill words!)
    if (in.cell.x < 0.0f || in.cell.y < 0.0f ||
        in.cell.x > in.size.x + ceil(in.frac.x) || in.cell.y > in.size.y + ceil(in.frac.y)) {
        discard_fragment();
    }
    constexpr sampler s(mag_filter::nearest, min_filter::nearest, address::clamp_to_edge);
    float cov = atlas.sample(s, in.uv).r;
    if (in.frac.x > 0.0f || in.frac.y > 0.0f) {
        float2 here = step(in.cell, in.size);
        float2 back = step(float2(1.0f), in.cell);
        float c00 = cov * here.x * here.y;
        float c10 = atlas.sample(s, in.uv - float2(texel.x, 0.0f)).r * back.x * here.y;
        float c01 = atlas.sample(s, in.uv - float2(0.0f, texel.y)).r * here.x * back.y;
        float c11 = atlas.sample(s, in.uv - texel).r * back.x * back.y;
        cov = mix(mix(c00, c10, in.frac.x), mix(c01, c11, in.frac.x), in.frac.y);
    }
    if (cov <= 0.002f) discard_fragment();
#ifdef HEX_UI_CLIP_RECT
    float4 lin = float4(in.color);
    float alpha = max(lin.a, 1e-6f);
    float luminance = saturate(dot(lin.rgb / alpha, float3(0.2126f, 0.7152f, 0.0722f)));
    float boosted = txb_text_coverage(cov, luminance, pol) * coverage_scale;
    if (boosted <= 0.002f) discard_fragment();
    return lin * boosted;
#else
    float boosted = pow(cov, 0.88f);
    return float4(in.color) * boosted;
#endif
}

#ifdef HEX_UI_CLIP_RECT
fragment float4 icon_fs(
    GlyphVOut in                  [[stage_in]],
    constant FrameUniforms &u     [[buffer(1)]],
    texture2d<float> icon_atlas   [[texture(0)]],
    device const ClipRect *clips  [[buffer(2)]]
) {
    if (in.cell.x < 0.0f || in.cell.y < 0.0f || in.cell.x > in.size.x || in.cell.y > in.size.y) {
        discard_fragment();
    }
    float clip_cov = 1.0f;
    if (in.clip_ix != 0xFFFFFFFFu && in.clip_ix < 16384u) {
        float aa = 0.5f / max(u.scale, 1.0f);
        clip_cov = clip_coverage(clips[in.clip_ix], in.pt, aa);
        if (clip_cov <= 0.0005f) discard_fragment();
    }
    constexpr sampler s(mag_filter::linear, min_filter::linear, address::clamp_to_edge);
    float4 tex = icon_atlas.sample(s, in.uv);
    if (tex.a <= 0.002f) discard_fragment();
    float4 tint = float4(in.color);
    if (tint.a > 0.001f) {
        return tint * (tex.a * clip_cov);
    }
    float op = tint.a < -0.001f ? -tint.a : 1.0f;
    float3 sr = clamp(tex.rgb / tex.a, float3(0.0f), float3(1.0f));
    float3 lin = float3(txb_srgb_decode(sr.r), txb_srgb_decode(sr.g), txb_srgb_decode(sr.b)) * tex.a;
    return float4(lin, tex.a) * (op * clip_cov);
}
#else
fragment float4 icon_fs(
    GlyphVOut in                  [[stage_in]],
    texture2d<float> icon_atlas   [[texture(0)]],
    device const float4 *clips    [[buffer(2)]]
) {
    if (in.cell.x < 0.0f || in.cell.y < 0.0f || in.cell.x > in.size.x || in.cell.y > in.size.y) {
        discard_fragment();
    }
    if (in.clip_ix != 0xFFFFFFFFu && in.clip_ix < 1024u) {
        if (clip_reject(clips[in.clip_ix], in.pt)) {
            discard_fragment();
        }
    }
    constexpr sampler s(mag_filter::linear, min_filter::linear, address::clamp_to_edge);
    float4 tex = icon_atlas.sample(s, in.uv);
    if (tex.a <= 0.002f) discard_fragment();
    float4 tint = float4(in.color);
    if (tint.a > 0.001f) {
        return tint * tex.a;
    }
    float op = tint.a < -0.001f ? -tint.a : 1.0f;
    return tex * op;
}
#endif
