// Blood Hex custom Metal optics:
//   - QUAD_SIRI_CAUSTIC (6): unused legacy lab kind; discarded so it never falls through to a rect.
//   - QUAD_INSET_GLASS  (7): Liquid Glass rim and orb optics.
//       shadow = (alpha, strength, material, voice)
//       border = (phase, pulse, zoom, dock_t)
//       fill   = (reveal, cancel_hover, lock_hover + flash^2, tilt) hover control light
//       second_ink.rgb = rim ink (linear RGB)
//     Active materials in src/: 5 (GLASS_OBSIDIAN_CLEAN), 27 (Pearl), 46..50 (Split, Prism,
//     Garnet, Sanguine, Flare), and 60 (GLASS_ACTIONS). Also keeps 0 (single sheen),
//     glass_look 1..7/10/13/14/15, and orb_wrap_optics 26..31, matching shaders/hex_hud.wgsl and
//     shaders/hex_hud.hlsl. The macOS glass islands (libs/hex/host/mac/hex_glass_rim_mac.m) compile the
//     optics down to HEX_HUD_QUADS by themselves, so nothing above it may use pkg/ui types.
//   - glyph_vs / glyph_fs  : continuous-field convex loupe for Live Words. One displacement field in
//     capsule space bends whole words like one sheet of glass (no per-glyph scaling, no doubling).
constant uint QUAD_SIRI_CAUSTIC = 6u;
constant uint QUAD_INSET_GLASS  = 7u;

static inline float bell(float x) { return exp(-x * x); }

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
    // 10, 13, 14 = plain Smoked Whisper Obsidian rim
    if (m >= 8 && m <= 14) return { 0.24, 0.56, 0.048, 3.0, 0.00, 0.0, 0.00, 0.00, 0.00, 0.54, 0.006, 0.00 };
    // 15 = Obsidian Soft (light inside the wall instead of on a line, so it holds up over white)
    if (m == 15) return { 0.23, 0.95, 0.180, 6.4, 0.00, 0.0, 0.00, 0.00, 0.00, 0.30, 0.100, 0.00 };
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

// `left_dock` starts the orbit, and docks it, at 9 o'clock instead of 3. The key light stays top-left.
static inline float4 orb_wrap_optics(float2 p, float2 half_sz, float depth, float aa, int mat,
                                     float voice, float pulse, float phase, float dock_t, float zoom, float4 action,
                                     bool left_dock = false);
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
    if ((mat >= 26 && mat <= 31) || (mat >= 46 && mat <= 50)) {
        return orb_wrap_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom, action);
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

// Walk the stadium clockwise in radii from three o'clock. Only the source moves on this
// chart. The velocities match at each tangent and at ±P/2 (both give the left apex).
static inline float2 orb_emitter(float s, float h, float perimeter) {
    float d = s - perimeter * round(s / perimeter);
    float flat = clamp(abs(d) - 1.570796327, 0.0, 2.0 * h);
    float angle = abs(d) - flat;
    return float2(h - flat + cos(angle), copysign(sin(angle), d));
}

static inline float dir_lobe(float2 q, float2 e, float w) {
    float2 d = q - e;
    return exp(-dot(d, d) / (w * w));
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
                                     float voice, float pulse, float phase, float dock_t, float zoom, float4 action,
                                     bool left_dock) {
    const float pi = 3.141592654;
    float z = clamp(zoom, 0.5, 4.0);
    float radius = max(min(half_sz.x, half_sz.y), 1.0);
    float2 q = p / radius;
    float2 orbit_q = left_dock ? -q : q;
    float dock_x = left_dock ? -q.x : q.x;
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
        float c0 = dir_lobe(orbit_q, orb_emitter(s, h, perimeter), w0);
        float c1 = dir_lobe(orbit_q, orb_emitter(s - st, h, perimeter), w1);
        float c2 = dir_lobe(orbit_q, orb_emitter(s - 2.0 * st, h, perimeter), w2);
        wrap_hot = 0.86 * c0;
        wrap_cool = 0.40 * c1 + 0.18 * c2;
    }

    // Expanded Talking Capsule (dock=1): focused Pure Pearl right-rim bloom!
    // Smooth exponential falloff along the top & bottom shoulders melts cleanly to DARK smoked obsidian
    // across the left 75% of the pill (ZERO whole-pill over-glow, ZERO abrupt arc cutoff!).
    // When the lock opens, carry the voice along the two shoulders to the
    // letter inlet. Keep the apex on the real glass and the center dark.
    float dx_from_cap = max(0.0, h - dock_x) / (1.f + .48f * action.x);
    float right_cap   = smoothstep(h - 0.95, h + 0.95, dock_x);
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

// === HEX_HUD_QUADS ===
static inline QuadFOut hex_hud(device const QuadInst &q, float2 p, float2 half_sz,
                                float d, float aa, float coverage, float2 pixel_pos) {
    if (coverage <= 0.0005 || q.kind == QUAD_SIRI_CAUSTIC) discard_fragment();
    float2 uv = p / max(half_sz, float2(0.5));
    float4 params = float4(q.shadow);
    float depth = max(0.0, -d);
    float side = pow(abs(uv.x), 5.0);
    float outer = bell((depth - 0.34) / max(0.32, aa));
    float3 ink = float3(q.second_ink.rgb);
    float3 rgb;
    float alpha;

    if (q.kind == QUAD_INSET_GLASS && params.z == 60.f) {
        float radius = max(half_sz.y, 1.f);
        float band = rim_profile(depth, .72f, .42f + .65f * aa);
        rgb = control_light(p / radius, half_sz.x / radius - 1.f, depth, band, float4(q.fill));
        alpha = max(rgb.r, max(rgb.g, rgb.b));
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
    out.uv_rect = float4(uv0, uvs);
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
