// Blood Hex custom HLSL optics (D3D12 SM 5.1 / SM 6.0 port of shaders/hex_hud.metal):
//   - QUAD_SIRI_CAUSTIC (6): unused legacy lab kind; discarded so it never falls through to a rect.
//   - QUAD_INSET_GLASS  (7): Liquid Glass rim and orb optics.
//       shadow = (alpha, strength, material, voice)
//       border = (phase, pulse, zoom, dock_t)
//       fill   = (reveal, cancel_hover, lock_hover + flash^2, tilt) hover control light
//       second_ink.rgb = rim ink (linear RGB)
//     Active materials in src/: 5 (GLASS_OBSIDIAN_CLEAN), 27 (unified Orb -> Live Words capsule),
//     and 60 (GLASS_ACTIONS). Also keeps 0 (single sheen), glass_look 1..7/10/13/14/15, and
//     orb_wrap_optics 26..31 and 46..50. Unreferenced lab materials (8, 9, 11, 12, 20..25, 44, 45)
//     and QUAD_SIRI_CAUSTIC waves are intentionally omitted to keep runtime D3DCompile fast.
//   - glyph_vs / glyph_fs  : continuous-field convex loupe for Live Words, triggered without ABI
//     changes when ClipRect.rect.w is in (26.004, 26.26).
// Spliced into pkg/ui/win/shaders.hlsl by src/hud/shaders.blood. Output is premultiplied linear
// RGBA for DXGI_FORMAT_B8G8R8A8_UNORM_SRGB under ONE / INV_SRC_ALPHA blending.

static const uint QUAD_SIRI_CAUSTIC = 6u;
static const uint QUAD_INSET_GLASS  = 7u;

float bell(float x) {
    return exp(-x * x);
}

// ---------------------------------------------------------------------------------------------
// Liquid Glass rim materials
// ---------------------------------------------------------------------------------------------

struct GlassLook {
    float line_s;  // crisp directional Fresnel catchlight (renamed from HLSL keyword `line`)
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

GlassLook make_glass_look(
    float line_s, float line_w, float glow, float glow_w,
    float bevel, float bevel_w, float men, float chroma,
    float irid, float hair, float quiet, float pool
) {
    GlassLook g;
    g.line_s = line_s;
    g.line_w = line_w;
    g.glow = glow;
    g.glow_w = glow_w;
    g.bevel = bevel;
    g.bevel_w = bevel_w;
    g.men = men;
    g.chroma = chroma;
    g.irid = irid;
    g.hair = hair;
    g.quiet = quiet;
    g.pool = pool;
    return g;
}

GlassLook glass_look(int m) {
    //                              line   lw     glow    gw    bev    bw    men     chr    irid   hair   quiet   pool
    GlassLook g = make_glass_look(  0.76f, 0.85f, 0.28f,  6.0f, 0.00f, 0.0f, 0.08f,  0.32f, 0.00f, 0.48f, 0.008f, 0.035f);
    if (m == 2) {
        g = make_glass_look(        0.62f, 0.95f, 0.10f,  4.0f, 0.24f, 7.0f, 0.07f,  0.30f, 0.00f, 0.50f, 0.012f, 0.10f);
    } else if (m == 3) {
        g = make_glass_look(        0.40f, 0.65f, 0.07f,  3.5f, 0.00f, 0.0f, 0.035f, 0.00f, 0.00f, 0.58f, 0.006f, 0.00f);
    } else if (m == 4) {
        g = make_glass_look(        0.70f, 0.85f, 0.22f,  6.0f, 0.00f, 0.0f, 0.07f,  0.55f, 1.00f, 0.48f, 0.008f, 0.03f);
    } else if (m == 5) {
        // 5 = Whisper Obsidian Clean (zero top meniscus bar, subtle directional shoulders + 3.2 pt inner sheen)
        g = make_glass_look(        0.34f, 0.60f, 0.065f, 3.2f, 0.00f, 0.0f, 0.00f,  0.00f, 0.00f, 0.56f, 0.008f, 0.00f);
    } else if (m == 6) {
        // 6 = Soft Even Inner Glow
        g = make_glass_look(        0.24f, 0.58f, 0.085f, 3.4f, 0.00f, 0.0f, 0.00f,  0.00f, 0.00f, 0.52f, 0.160f, 0.00f);
    } else if (m == 7) {
        // 7 = Bottom-Weighted Specular
        g = make_glass_look(        0.30f, 0.60f, 0.060f, 3.4f, 0.00f, 0.0f, 0.00f,  0.00f, 0.00f, 0.54f, 0.006f, 0.045f);
    } else if (m >= 8 && m <= 14) {
        // 10, 13, 14 = plain Smoked Whisper Obsidian rim
        g = make_glass_look(        0.24f, 0.56f, 0.048f, 3.0f, 0.00f, 0.0f, 0.00f,  0.00f, 0.00f, 0.54f, 0.006f, 0.00f);
    } else if (m == 15) {
        // 15 = Obsidian Soft
        g = make_glass_look(        0.23f, 0.95f, 0.180f, 6.4f, 0.00f, 0.0f, 0.00f,  0.00f, 0.00f, 0.30f, 0.100f, 0.00f);
    }
    return g;
}

// C-infinity smooth outward normal everywhere inside the pill: zero midline flip at p.y == 0
// and zero tangent-arc kink at |p.x| == half_sz.x - R.
float2 capsule_normal(float2 p, float2 half_sz) {
    float R = min(half_sz.x, half_sz.y);
    float kr = max(R * 0.90f, 8.0f);
    float2 k = min(float2(kr, kr), max(half_sz * 0.72f, float2(2.0f, 2.0f)));
    float2 d_pos = max(half_sz - p, float2(0.0f, 0.0f));
    float2 d_neg = max(half_sz + p, float2(0.0f, 0.0f));
    float2 raw_n = exp(-d_pos / k) - exp(-d_neg / k);
    return raw_n / sqrt(dot(raw_n, raw_n) + 0.015f);
}

float rim_profile(float depth, float c, float w) {
    return bell((depth - c) / max(w, 1e-3f));
}

// Both shoulders reflect one light. Evaluate each in its own cap coordinates,
// so there is no seam at the center of a short pill. The caller supplies its
// actual rim profile; the highlight cannot draw a second rim or a button face.
float3 control_light(float2 q, float h, float depth, float band, float4 action) {
    float3 result = float3(0.0f, 0.0f, 0.0f);
    if (action.x > 0.0f) {
        float2 L = float2(h + q.x, q.y);
        float2 R = float2(h - q.x, q.y);
        float2 key = normalize(float2(-0.86f, -0.47f + 0.84f * action.w));
        float2 l = L - key;
        float2 r = R - key;
        float left = exp(-1.65f * dot(l, l));
        float right = exp(-1.65f * dot(r, r));

        // A soft return follows the shoulder back towards the text. As the
        // controls open, the original pearl spill still reaches the word inlet.
        float2 span = float2(L.x, R.x) - 0.24f;
        float2 tail = exp(-0.63f * span * span);
        float2 focus = action.yz;
        float2 glint = float2(left, right) * focus;
        float2 gleam = (0.030f + 0.085f * focus) * tail + glint * float2(0.32f, 0.24f);
        float2 spill = 0.022f * tail + 0.085f * glint;
        float2 light = action.x * (gleam * band + spill * exp(-max(0.0f, depth) / 5.1f));
        float3 blush = lerp(float3(0.94f, 0.96f, 1.0f), float3(1.0f, 0.48f, 0.51f), focus.x);
        result = blush * light.x + float3(0.86f, 0.94f, 1.0f) * light.y;
    }
    return result;
}

// Walk the stadium clockwise in radii from three o'clock. Only the source moves on this
// chart. The velocities match at each tangent and at +/- P/2 (both give the left apex).
float2 orb_emitter(float s, float h, float perimeter) {
    float d = s - perimeter * round(s / perimeter);
    float flat_len = clamp(abs(d) - 1.570796327f, 0.0f, 2.0f * h);
    float angle = abs(d) - flat_len;
    float sa = abs(sin(angle));
    return float2(h - flat_len + cos(angle), (d < 0.0f) ? -sa : sa);
}

float dir_lobe(float2 q, float2 e, float w) {
    float2 d = q - e;
    return exp(-dot(d, d) / (w * w));
}

// Live Words emitter dispersion studies (materials 46..50).
float3 rim_spectrum(
    int mat, float depth, float2 q, float energy, float pulse,
    float dock, float cap, float lip, float hot, float cool,
    float3 pearl, float3 ice
) {
    float power = hot + cool;
    float3 base = hot * pearl + cool * ice;
    float3 out_rgb;
    if (mat == 46 || mat == 47) {
        bool broad = (mat == 47);
        float skew = q.y * (broad ? 0.72f : 0.21f);
        float d = depth - 0.91f - skew;
        float shift = (broad ? 0.56f : 0.28f) + 0.15f * energy;
        float width = (broad ? 1.08f : 0.58f) + 0.14f * pulse;
        float3 split = float3(bell((d + shift) / width), bell(d / width), bell((d - shift) / width));
        float3 tint = lerp(float3(1.0f, 0.49f, 0.15f), float3(0.12f, 0.52f, 1.0f), smoothstep(-0.52f, 0.58f, d));
        float3 light = lerp(tint, split, 0.72f);
        float strength = dock * cap * (0.42f + 0.39f * energy + 0.15f * pulse);
        out_rgb = lerp(base, power * light, strength);
    } else {
        float skin = lip * (0.32f + 0.68f * energy);
        float focus = bell((q.y + 0.46f - 0.81f * pulse) / 0.43f);
        float3 wine = float3(0.63f, 0.003f, 0.027f);
        float3 red = float3(1.0f, 0.014f, 0.044f);
        if (mat == 48) {
            float3 ruby = lerp(wine, red, 0.32f + 0.68f * skin);
            out_rgb = power * lerp(ruby, float3(1.0f, 0.53f, 0.43f), 0.62f * skin * focus);
        } else if (mat == 49) {
            float3 body = lerp(wine, red, 0.59f + 0.41f * bell((depth - 1.25f) / 1.52f));
            float gleam = bell((depth - 0.72f) / 0.39f) * focus * (0.21f + 0.55f * pulse);
            out_rgb = power * lerp(body, float3(1.0f, 0.39f, 0.24f), gleam);
        } else {
            float flash = bell((q.y - 0.56f + 1.16f * pulse) / 0.61f);
            float3 fire = lerp(float3(0.91f, 0.006f, 0.028f), float3(1.0f, 0.17f, 0.032f), flash);
            out_rgb = power * lerp(fire, float3(1.0f, 0.76f, 0.56f), skin * flash * 0.85f);
        }
    }
    return out_rgb;
}

// Unified Orb -> expanding Live Words capsule optics (materials 26..31, 46..50; active: 27).
float4 orb_wrap_optics(
    float2 p, float2 half_sz, float depth, float aa, int mat,
    float voice, float pulse, float phase, float dock_t, float zoom, float4 action
) {
    const float pi = 3.141592654f;
    float z = clamp(zoom, 0.5f, 4.0f);
    float radius = max(min(half_sz.x, half_sz.y), 1.0f);
    float2 q = p / radius;
    float fh = max(half_sz.x - radius, 0.0f);
    float h = fh / radius;
    float perimeter = 2.0f * pi + 4.0f * h;
    float open = smoothstep(0.0f, 26.0f * z, fh);
    float dock = saturate(dock_t);
    // Uncompressed small-signal responsiveness with a dedicated soft-knee peak ceiling below.
    float v = smoothstep(0.03f, 0.92f, voice);
    float syl = saturate(pulse);
    float energy = 0.55f * v + 0.45f * syl;
    int m = mat - 26;

    bool is_whisper_core = (m == 1 || m == 3 || mat >= 46);
    bool is_subtle_in    = (m == 2 || m == 3);
    bool is_warm         = (m == 4);
    bool is_cool         = (m == 5);

    // Map continuous angle `phase` onto the full expanding stadium perimeter so the
    // launch-wrap comet rides strictly around the outer glass bevel.
    float a = phase - (2.0f * pi) * round(phase / (2.0f * pi));
    float s = a * (perimeter / (2.0f * pi));

    // Small Orb and Launch Wrap (dock = 0): crisp outer edge comet.
    float st = 0.44f + 0.13f * energy;
    float w0 = 0.32f + 0.09f * energy;
    float w1 = 0.45f + 0.12f * energy;
    float w2 = 0.59f + 0.15f * energy;
    float wrap_hot = 0.0f;
    float wrap_cool = 0.0f;
    if (depth < 3.05f * z && dock < 1.0f) {
        float c0 = dir_lobe(q, orb_emitter(s, h, perimeter), w0);
        float c1 = dir_lobe(q, orb_emitter(s - st, h, perimeter), w1);
        float c2 = dir_lobe(q, orb_emitter(s - 2.0f * st, h, perimeter), w2);
        wrap_hot = 0.86f * c0;
        wrap_cool = 0.40f * c1 + 0.18f * c2;
    }

    // Expanded Talking Capsule (dock = 1): focused Pure Pearl right-rim bloom.
    // Smooth exponential falloff along top and bottom shoulders melts to dark smoked obsidian.
    float dx_from_cap = max(0.0f, h - q.x) / (1.0f + 0.48f * action.x);
    float right_cap   = smoothstep(h - 0.95f, h + 0.95f, q.x);
    float right_apex  = exp(-0.54f * q.y * q.y) * right_cap;
    float cap_tail    = exp(-dx_from_cap / (1.28f + 0.48f * energy));
    float bar_tail    = exp(-dx_from_cap / (2.25f + 0.70f * energy));
    float dock_hot    = 0.64f * right_apex + 0.28f * cap_tail;
    float dock_cool   = 0.50f * cap_tail + 0.14f * bar_tail;

    float rim_hot  = lerp(wrap_hot,  dock_hot,  dock);
    float rim_cool = lerp(wrap_cool, dock_cool, dock);

    // Crisp 0-3 pt outer glass border band.
    float lip    = rim_profile(depth, 0.72f * z, (0.42f + 0.09f * syl) * z + 0.65f * aa);
    float bevel  = rim_profile(depth, 1.38f * z, (0.86f + 0.22f * syl) * z + aa);
    float window = 1.0f - smoothstep(2.10f * z, 3.05f * z, depth);
    float band   = (0.88f * lip + 0.36f * bevel) * window;

    // Quiet Smoked Whisper Obsidian top-left catchlight.
    float2 key_delta = q + float2(h + 0.707107f, 0.707107f);
    float key  = exp(-1.24f * dot(key_delta, key_delta));
    float spec = (0.032f + 0.20f * key) * lip;

    float rim_k   = lerp(1.26f, is_subtle_in ? 0.94f : 0.88f, dock);
    float bleed_k = is_subtle_in ? 0.26f : 0.58f;
    float peak_k  = lerp(0.58f, is_subtle_in ? 0.78f : 0.82f, dock);

    float wrap_flash = open * (1.0f - dock) * 0.28f;
    float rim_amp = lerp(0.24f + 0.58f * v + 0.52f * syl + wrap_flash, 0.26f + 0.42f * v + 0.56f * syl, dock) * rim_k;
    float hot  = rim_hot  * band * rim_amp;
    float cool = rim_cool * band * rim_amp;

    // Orb interior (dock = 0): center-filled subtle pearl breath for Whisper Core (no donut hole).
    float orb_fade = (1.0f - dock) * (1.0f - smoothstep(0.0f, 14.0f * z, fh));
    float orb_fill = 0.0f;
    if (orb_fade > 0.001f && is_whisper_core) {
        float r2 = dot(q, q);
        float shape = exp(-1.35f * r2);
        orb_fill = (0.001f + 0.022f * (0.52f * v + 0.48f * syl)) * shape * orb_fade;
    }

    // Expanded capsule interior (dock = 1): tightly right-focused inner bevel glow at the word inlet.
    float dock_inner = 0.0f;
    if (dock > 0.001f) {
        float depth_reach = (3.6f + 3.6f * cap_tail) + 1.8f * energy;
        float wall_sheen  = exp(-depth / (depth_reach * z));
        dock_inner = (0.014f + 0.095f * v + 0.105f * syl) * wall_sheen * (cap_tail * cap_tail) * bleed_k * dock;
    }

    hot  += 0.42f * orb_fill + 0.36f * dock_inner;
    cool += 0.66f * orb_fill + 0.74f * dock_inner;

    float3 pearl = is_warm ? float3(1.00f, 0.956f, 0.855f)
                           : (is_cool ? float3(0.95f, 0.985f, 1.00f) : float3(1.00f, 0.996f, 0.99f));
    float3 ice   = is_warm ? float3(0.42f, 0.90f, 0.94f)
                           : (is_cool ? float3(0.54f, 0.82f, 1.00f) : float3(0.78f, 0.90f, 1.00f));
    float3 emission = pearl * hot + ice * cool;
    if (mat >= 46) {
        if (mat == 49 || mat == 50) {
            float bounce = bell((depth / z - 1.62f) / (mat == 49 ? 3.65f : 2.75f));
            hot += bounce * dock * cap_tail * cap_tail * (0.048f + 0.22f * energy + 0.12f * syl);
        }
        emission = rim_spectrum(mat, depth / z, q, energy, syl, dock, cap_tail, lip, hot, cool, pearl, ice);
    }

    float3 glint = (mat >= 48) ? float3(1.0f, 0.19f, 0.23f) : float3(0.97f, 0.98f, 1.0f);
    if (mat >= 48) {
        float edge = lip * (0.065f + 0.095f * orb_fade);
        spec += edge;
        emission += float3(0.10f, 0.045f, 0.023f) * wrap_hot * band * energy * (1.0f - dock);
    }

    // Hover and voice share the same bevel, peak ceiling, and coverage.
    float3 focus = control_light(q, h, depth / z, band, action);
    float3 rgb = glint * spec + emission + focus;
    float power = spec + hot + cool + max(focus.r, max(focus.g, focus.b));
    float knee = power / peak_k;
    float gain = smoothstep(-aa, 1.55f * aa, depth) * rsqrt(1.0f + knee * knee);
    float hair = 0.54f * (1.0f - smoothstep(0.0f, 0.42f * z + aa, depth));
    float opacity = power * gain;
    return float4(rgb * gain, opacity + hair * (1.0f - opacity));
}

// Returns premultiplied (emission rgb, alpha) for the glass wall: directional catchlights at the
// top-left and opposite bottom-right shoulders, inward exponential Fresnel glow, optional meniscus,
// shoulder dispersion, and a dark outer contact hairline.
float4 liquid_glass_rim(
    float2 p, float2 half_sz, float signed_depth, float aa, int mat,
    float voice, float pulse, float phase, float dock_t, float zoom, float4 action
) {
    float4 out_col;
    [branch]
    if ((mat >= 26 && mat <= 31) || (mat >= 46 && mat <= 50)) {
        out_col = orb_wrap_optics(p, half_sz, signed_depth, aa, mat, voice, pulse, phase, dock_t, zoom, action);
    } else {
        float depth = max(0.0f, signed_depth);
        GlassLook g = glass_look(mat);
        float z = clamp(zoom, 0.5f, 4.0f);
        float R = min(half_sz.x, half_sz.y);
        float2 uv = p / max(half_sz, float2(0.5f, 0.5f));
        float2 n = capsule_normal(p, half_sz);
        const float2 L = float2(-0.7809f, -0.6247f); // key light from the top-left

        float facing = dot(n, L);
        float along = dot(uv, L);
        float key = pow(max(saturate(facing), 0.0f), 3.4f) * smoothstep(0.15f, 1.0f, along);
        float bounce = pow(max(saturate(-facing), 0.0f), 3.8f) * smoothstep(0.15f, 1.0f, -along) * 0.55f;
        if (mat == 7) {
            key *= 0.24f;
            bounce *= 1.55f;
        } else if (mat == 6) {
            key *= 0.52f;
            bounce *= 0.90f;
        }
        float dirw = max(key, bounce);
        float lit = dirw + g.quiet;
        float v = saturate(voice);
        float vlum = 1.0f + 0.30f * v;

        // Crisp catchlight just inside the contact hairline, split into R/G/B by shoulder dispersion.
        float lw = g.line_w * z;
        float lc = 0.42f * z + 0.55f * lw;
        float lsig = 0.48f * lw + 0.5f * aa;
        float split = g.chroma * 0.30f * z * dirw;
        float3 line3 = float3(
            rim_profile(depth, lc + split, lsig),
            rim_profile(depth, lc, lsig),
            rim_profile(depth, lc - split, lsig)
        );
        // Inward exponential Fresnel glow: light bouncing inside the thick wall, softly directional.
        float gw = max(g.glow_w * z, 0.5f);
        float glow = exp(-depth / (0.36f * gw)) * (1.0f - exp(-depth / max(0.35f * z, aa)));
        float glow_dir = 0.10f + 0.90f * saturate(key + 0.85f * bounce);

        float3 warm = float3(1.00f, 0.87f, 0.70f);
        float3 cool = float3(0.72f, 0.85f, 1.00f);
        float3 tint = float3(1.0f, 1.0f, 1.0f);
        tint = lerp(tint, warm, g.chroma * smoothstep(0.0f, 0.8f, key));
        tint = lerp(tint, cool, g.chroma * smoothstep(0.0f, 0.5f, bounce));

        float3 rgb = line3 * tint * (g.line_s * lit) * vlum;
        rgb += tint * (g.glow * glow * glow_dir) * (1.0f + 0.45f * v);

        // Top meniscus: a soft, lighter lip hugging the inside of the top edge.
        float men = rim_profile(depth, 0.24f * R, 0.15f * R) * smoothstep(0.15f, 0.95f, -n.y)
                  * (0.55f + 0.45f * smoothstep(-0.8f, 0.5f, -uv.x));
        rgb += float3(0.96f, 0.97f, 1.0f) * g.men * men;

        if (g.bevel > 0.0f) {
            float bw = g.bevel_w * z;
            float band = smoothstep(0.15f * z, 1.4f * z, depth) * (1.0f - smoothstep(bw - 1.8f * z, bw, depth));
            float sh = saturate(0.5f + 0.5f * facing);
            float shade = sh * sh * sh;
            float nf = saturate(-facing);
            float inner = rim_profile(depth, bw - 0.30f * z, 0.32f * z + aa) * (0.04f + 0.96f * nf * nf);
            rgb += float3(0.93f, 0.96f, 1.0f) * g.bevel * (0.24f * band * shade + 0.36f * inner);
            float caus = rim_profile(depth, 0.62f * bw, 0.38f * bw) * smoothstep(0.05f, 0.95f, uv.y) * bell(1.15f * uv.x);
            rgb += float3(0.90f, 0.95f, 1.0f) * g.pool * caus * (0.6f + 0.8f * v);
        } else if (g.pool > 0.0f) {
            float caus = rim_profile(depth, 0.30f * R, 0.22f * R) * smoothstep(0.1f, 0.95f, uv.y) * bell(1.3f * uv.x);
            rgb += float3(0.90f, 0.94f, 1.0f) * g.pool * caus * (0.7f + 0.6f * v);
        }

        if (g.irid > 0.0f) {
            float t = 0.5f + 0.5f * facing;
            float3 gold = float3(1.00f, 0.70f, 0.50f);
            float3 pearl = float3(0.95f, 0.93f, 1.00f);
            float3 cyan = float3(0.52f, 0.86f, 1.00f);
            float3 hue = (t > 0.5f) ? lerp(pearl, gold, smoothstep(0.5f, 1.0f, t))
                                    : lerp(cyan, pearl, smoothstep(0.0f, 0.5f, t));
            float ang = (dot(n, n) > 1e-12f) ? atan2(n.y, n.x) : 0.0f;
            float drift = 0.72f + 0.28f * cos(ang + phase);
            float band = glow * (0.55f + 0.45f * smoothstep(0.15f, 0.9f, abs(facing)));
            float sheen = g.irid * (0.10f + 0.20f * v) * drift * band;
            rgb += hue * sheen;
            rgb += hue * line3.g * (0.10f + 0.22f * v) * smoothstep(0.2f, 0.9f, abs(facing));
        }

        float hair = g.hair * (1.0f - smoothstep(0.0f, 0.42f * z + aa, depth));
        float alpha = saturate(hair + max(rgb.r, max(rgb.g, rgb.b)));
        out_col = float4(rgb, alpha);
    }
    return out_col;
}

float4 hex_hud(
    QuadInst q, float2 p, float2 half_sz,
    float d, float aa, float coverage, float2 pixel_pos
) {
    if (coverage <= 0.0005f || q.kind == QUAD_SIRI_CAUSTIC) {
        discard;
    }
    float2 uv = p / max(half_sz, float2(0.5f, 0.5f));
    float4 params = unpack_f16x4(q.shadow);
    float4 extra = unpack_f16x4(q.border);
    float4 action = unpack_f16x4(q.fill);
    float3 ink = unpack_f16x4(q.second_ink).rgb;
    float depth = max(0.0f, -d);
    float ax = abs(uv.x);
    float ax2 = ax * ax;
    float side = ax2 * ax2 * ax;
    float outer = bell((depth - 0.34f) / max(0.32f, aa));
    int mat = int(round(params.z));
    float3 rgb = float3(0.0f, 0.0f, 0.0f);
    float alpha = 0.0f;

    [branch]
    if (mat == 60) {
        float radius = max(half_sz.y, 1.0f);
        float band = rim_profile(depth, 0.72f, 0.42f + 0.65f * aa);
        rgb = control_light(p / radius, half_sz.x / radius - 1.0f, depth, band, action);
        alpha = max(rgb.r, max(rgb.g, rgb.b));
    } else if (params.z > 0.5f) {
        float4 g = liquid_glass_rim(p, half_sz, -d, aa, mat, params.w, extra.y, extra.x, extra.w, extra.z, action);
        rgb = g.rgb * params.y;
        alpha = g.a * params.y;
    } else {
        // Legacy single crisp continuous squircle Fresnel rim.
        float direction = 0.5f + 0.5f * cos(2.4f * uv.x + 1.8f * uv.y - 0.65f);
        float sheen = params.y * outer * (0.34f + 0.50f * direction + 0.16f * side);
        rgb = ink * sheen;
        alpha = saturate(sheen);
    }

    // Premultiplied linear output with IGN dither to prevent dark-gradient banding.
    rgb = saturate(rgb + ign_dither(pixel_pos) * (0.06f + sqrt(saturate(rgb))));
    float fade = coverage * params.x;
    rgb *= fade;
    alpha *= fade;
    float peak = max(rgb.r, max(rgb.g, rgb.b));
    if (q.kind == QUAD_INSET_GLASS) {
        // B8G8R8A8_UNORM_SRGB encodes RGB to sRGB but stores linear alpha. Match
        // coverage to the stored light so faint glow tails do not quantize to alpha 0.
        peak = (peak <= 0.0031308f)
            ? (peak * 12.92f)
            : (1.055f * pow(max(peak, 0.0031308f), 1.0f / 2.4f) - 0.055f);
        if (peak < 0.5f / 255.0f) {
            rgb = float3(0.0f, 0.0f, 0.0f);
            peak = 0.0f;
        }
    }
    return float4(rgb, saturate(max(alpha, peak)));
}

// === HEX_GLYPH_EXTENSION ===
// Continuous-field convex glass loupe and R/G/B IOR dispersion for Live Words.
// Triggered without ABI changes when ClipRect.rect.w is in (26.004, 26.26).
// Reuses static sampler s1 (image_samp, bilinear clamp) for refracted atlas taps
// and s0 (atlas_samp, point clamp) for crisp non-lens glyphs and lowered IconRuns.

float hex_sample_glyph_safe(float2 uv0, float2 texel, float2 c, float2 sz) {
    // Strict border guard inside the glyph's own bitmap so shifted samples never bleed neighbors.
    float guard = smoothstep(-0.45f, 0.45f, c.x) * smoothstep(-0.45f, 0.45f, sz.x - c.x)
                * smoothstep(-0.45f, 0.45f, c.y) * smoothstep(-0.45f, 0.45f, sz.y - c.y);
    float out_cov = 0.0f;
    if (guard > 0.001f) {
        float2 hi = max(sz - float2(0.25f, 0.25f), float2(0.25f, 0.25f));
        float2 cc = clamp(c, float2(0.25f, 0.25f), hi);
        out_cov = atlas.SampleLevel(image_samp, uv0 + cc * texel, 0.0f).r * guard;
    }
    return out_cov;
}

GlyphVOut glyph_vs(uint vid : SV_VertexID, uint inst_id : SV_InstanceID) {
    uint iid = base_instance + inst_id;
    GlyphInst g = glyphs[iid];
    float2 o = unit_quad(vid);
    float2 px0 = floor(g.pos);
    float2 frac_px = g.pos - px0;
    float2 grow = ceil(frac_px);
    float2 sz = unpack_f16x2(g.size);
    float2 uv0 = unpack_f16x2(g.uv_pos);
    float2 uvs = unpack_f16x2(g.uv_size);
    float2 uv_step = uvs / max(sz, float2(1.0f, 1.0f));

    // Only pad glyphs inside a Live Words loupe clip (t3 clips is visible to all stages).
    // At 2x this is (24, 12) px, matching macOS; scaling by DPI keeps the full 12x6 pt
    // refraction reach at 100%-300% Windows scaling while giving normal text and lowered
    // IconRuns zero extra overdraw.
    float2 pad = float2(0.0f, 0.0f);
    uint slot = g.clip_ix & 0xFFFFu;
    if (slot < clip_count) {
        float cw = clips[slot].rect.w;
        if (cw > 26.004f && cw < 26.26f) {
            pad = ceil(float2(12.0f, 6.0f) * max(scale, 1.0f));
        }
    }

    GlyphVOut outv;
    if (pad.x > 0.0f) {
        outv.cell = o * (sz + grow + 2.0f * pad) - pad;
        outv.uv = uv0 + outv.cell * uv_step;
    } else {
        outv.cell = o * sz + o * grow;
        outv.uv = uv0 + o * uvs + o * grow * uv_step;
    }
    outv.pt = (px0 + outv.cell) / max(scale, 1e-4f);
    outv.pos = to_ndc(outv.pt);
    outv.color = unpack_f16x4(g.color);
    outv.clip_ix = g.clip_ix;
    outv.frac_px = frac_px;
    outv.size = sz;
    return outv;
}

float4 glyph_fs(GlyphVOut inp) : SV_Target0 {
    // Device pixels per point from two affine interpolants, computed before any discard.
    float dpt = ddx(inp.pt.x);
    float dcell = ddx(inp.cell.x);
    float px_per_pt = (abs(dpt) > 1e-6f) ? abs(dcell / dpt) : max(scale, 1.0f);

    uint lens_code = 0u;
    float4 c_rect = float4(0.0f, 0.0f, 0.0f, 0.0f);
    float coverage_scale = 1.0f;
    uint pol = inp.clip_ix >> 30u;
    uint slot = inp.clip_ix & 0xFFFFu;
    if (slot < clip_count) {
        ClipRect cr = clips[slot];
        float aa = 0.5f / max(scale, 1.0f);
        float cc = clip_coverage(cr, inp.pt, aa);
        if (cc <= 0.0005f) { discard; }
        coverage_scale = cc;
        c_rect = cr.rect;
        uint feather = (inp.clip_ix >> 16u) & 0x3FFFu;
        if (feather != 0u) {
            float edge = min(inp.pt.y - c_rect.y, c_rect.y + c_rect.w - inp.pt.y);
            coverage_scale *= saturate(edge * (64.0f / (float)feather));
        }
        if (c_rect.w > 26.004f && c_rect.w < 26.26f) {
            lens_code = (uint)round((c_rect.w - 26.0f) * 100.0f);
        }
    }

    uint lens_side = lens_code / 10u; // 0 = right rim, 1 = left rim, 2 = both rims
    uint lens_mode = lens_code % 10u; // 1=Balanced, 2=Droplet, 3=Whisper, 4=PureCurve, 5=RimLit, 6=RichLoupe, 7=HyperDroplet
    // Codes 8..9 encode the continuous displacement of the outer rim as the controls open.
    float wing = 0.0f;
    if (lens_mode == 8u || lens_mode == 9u) {
        wing = saturate((c_rect.w - 26.0f) * 100.0f - (float)(10u * lens_side + 8u));
        lens_mode = 6u;
    }

    if (lens_mode >= 1u && lens_mode <= 7u) {
        // 38 pt tall capsule -> semicircular end caps of radius R = 19 pt.
        // c_rect.y is inset 6 pt below the capsule top, so its center sits at c_rect.y + 13 pt.
        float R = 19.0f;
        float cap_cy = c_rect.y + 13.0f;
        float ny = clamp((inp.pt.y - cap_cy) / R, -1.0f, 1.0f);
        float wall_inset = R * (1.0f - sqrt(max(0.0f, 1.0f - ny * ny * 0.86f)));

        bool do_left  = (lens_side == 1u || lens_side == 2u);
        bool do_right = (lens_side == 0u || lens_side == 2u);

        float dl = do_left  ? ((inp.pt.x - c_rect.x) - wall_inset) : 1000.0f;
        float dr = do_right ? (((c_rect.x + c_rect.z) - inp.pt.x) - wall_inset) : 1000.0f;

        bool is_drop  = (lens_mode == 2u || lens_mode == 5u);
        bool is_rich  = (lens_mode == 6u);
        bool is_hyper = (lens_mode == 7u);
        float W_l = is_hyper ? 50.0f : (is_rich ? 46.0f : (is_drop ? 44.0f : ((lens_mode == 3u) ? 28.0f : 36.0f)));
        float W_r = is_hyper ? 36.0f : (is_rich ? 32.0f : (is_drop ? 26.0f : ((lens_mode == 3u) ? 20.0f : 24.0f)));
        float kx  = is_hyper ? 0.30f : (is_rich ? 0.23f : (is_drop ? 0.16f : ((lens_mode == 3u) ? 0.06f : ((lens_mode == 4u) ? 0.13f : 0.11f))));
        float ky  = is_hyper ? 0.74f : (is_rich ? 0.54f : (is_drop ? 0.36f : ((lens_mode == 3u) ? 0.12f : ((lens_mode == 4u) ? 0.30f : 0.24f))));
        float bow = is_hyper ? 7.2f  : (is_rich ? 5.0f  : (is_drop ? 3.0f  : ((lens_mode == 3u) ? 0.8f  : ((lens_mode == 4u) ? 2.4f  : 2.0f))));
        float ior = (lens_mode == 4u) ? 0.0f : (is_hyper ? 0.28f : (is_rich ? 0.22f : (is_drop ? 0.16f : ((lens_mode == 3u) ? 0.05f : 0.10f))));
        float fade_l_w = is_hyper ? 22.0f : (is_rich ? 24.0f : (is_drop ? 26.0f : ((lens_mode == 3u) ? 20.0f : 24.0f)));
        float fade_r_w = is_hyper ? 5.5f  : (is_rich ? 7.5f  : (is_drop ? 14.0f : ((lens_mode == 3u) ? 12.0f : 13.0f)));

        // As the rim recedes by up to 34 pt (HUD_WING), letters fade beside the controls.
        float ul = do_left  ? saturate(1.0f - (dl + 34.0f * wing) / W_l) : 0.0f;
        float ur = do_right ? saturate(1.0f - (dr + 34.0f * wing) / W_r) : 0.0f;
        fade_r_w += 9.0f * wing;
        float fl = do_left  ? smoothstep(1.5f, 1.5f + fade_l_w, dl) : 1.0f;
        float fr = do_right ? smoothstep(1.0f, 1.0f + fade_r_w, dr) : 1.0f;
        float edge_fade = fl * fr;
        if (edge_fade <= 0.002f) { discard; }

        float u_lens = max(ul, ur);
        if (u_lens > 0.0005f || edge_fade < 1.0f) {
            uint aw, ah;
            atlas.GetDimensions(aw, ah);
            float2 texel = 1.0f / max(float2((float)aw, (float)ah), float2(1.0f, 1.0f));

            // One continuous monotonic displacement field D(pt) across the whole capsule.
            float ny2 = ny * ny;
            float dx = (kx * W_l + bow * ny2) * ul * ul - (kx * W_r + bow * ny2) * ur * ur;
            float sy = 1.0f / (1.0f + ky * u_lens * u_lens);
            float dy = (inp.pt.y - cap_cy) * (sy - 1.0f);
            float2 D = float2(dx, dy);

            float2 uv0 = inp.uv - inp.cell * texel;
            float2 base_c = inp.cell - inp.frac_px;
            float spread = ior * u_lens;
            float2 cR = base_c + D * (1.0f + spread) * px_per_pt;
            float2 cG = base_c + D * px_per_pt;
            float2 cB = base_c + D * (1.0f - spread) * px_per_pt;
            float cov_r = hex_sample_glyph_safe(uv0, texel, cR, inp.size);
            float cov_g = hex_sample_glyph_safe(uv0, texel, cG, inp.size);
            float cov_b = hex_sample_glyph_safe(uv0, texel, cB, inp.size);

            float max_c = max(cov_r, max(cov_g, cov_b));
            if (max_c <= 0.002f) { discard; }

            float3 brgb = pow(max(float3(cov_r, cov_g, cov_b), float3(0.0f, 0.0f, 0.0f)), float3(0.85f, 0.85f, 0.85f));
            float ba = pow(max(max_c, 0.0f), 0.85f);
            float4 col = inp.color;
            float left_dim = 1.0f - 0.56f * ul * ul;
            float3 lit_rgb = col.rgb;
            if (lens_mode == 5u && ur > 0.001f) {
                float3 rim_tint = (ny < 0.0f)
                    ? lerp(float3(0.68f, 0.94f, 1.00f), float3(1.00f, 0.76f, 0.66f), saturate(-ny * 1.3f))
                    : lerp(float3(0.68f, 0.94f, 1.00f), float3(0.80f, 0.72f, 1.00f), saturate(ny * 1.3f));
                lit_rgb = lerp(lit_rgb, rim_tint, 0.48f * ur * ur);
            }
            return float4(lit_rgb * brgb * left_dim, col.a * ba) * (edge_fade * coverage_scale);
        }
    }

    // Stock crisp glyph path (all non-lens UI text, lowered IconRuns, and mid-pill words).
    // Discard any padded margin so neighboring atlas cells can never bleed through.
    float2 cell_max = inp.size + ceil(inp.frac_px);
    if (inp.cell.x < 0.0f || inp.cell.y < 0.0f ||
        inp.cell.x > cell_max.x || inp.cell.y > cell_max.y) {
        discard;
    }
    float cov = atlas.SampleLevel(atlas_samp, inp.uv, 0.0f).r;
    if (inp.frac_px.x > 0.0f || inp.frac_px.y > 0.0f) {
        uint aw, ah;
        atlas.GetDimensions(aw, ah);
        float2 texel = 1.0f / max(float2((float)aw, (float)ah), float2(1.0f, 1.0f));
        float2 here = step(inp.cell, inp.size);
        float2 back = step(float2(1.0f, 1.0f), inp.cell);
        float c00 = cov * here.x * here.y;
        float c10 = atlas.SampleLevel(atlas_samp, inp.uv - float2(texel.x, 0.0f), 0.0f).r * back.x * here.y;
        float c01 = atlas.SampleLevel(atlas_samp, inp.uv - float2(0.0f, texel.y), 0.0f).r * here.x * back.y;
        float c11 = atlas.SampleLevel(atlas_samp, inp.uv - texel, 0.0f).r * back.x * back.y;
        cov = lerp(lerp(c00, c10, inp.frac_px.x), lerp(c01, c11, inp.frac_px.x), inp.frac_px.y);
    }
    if (cov <= 0.002f) { discard; }
    float4 lin = inp.color;
    float alpha = max(lin.a, 1e-6f);
    float luminance = saturate(dot(lin.rgb / alpha, float3(0.2126f, 0.7152f, 0.0722f)));
    uint gamma_milli = draw_pad & 0xFFFu;
    float gamma = (gamma_milli == 0u) ? 1.8f : ((float)gamma_milli * 0.001f);
    float ec = (gamma_milli == 0u) ? 1.0f : ((float)((draw_pad >> 12u) & 0xFFu) * (1.0f / 64.0f));
    bool srgb_alpha = (draw_pad & 0x20000000u) != 0u;
    float boosted = txb_text_coverage(cov, luminance, pol, gamma, ec, srgb_alpha) * coverage_scale;
    if (boosted <= 0.002f) { discard; }
    return lin * boosted;
}
