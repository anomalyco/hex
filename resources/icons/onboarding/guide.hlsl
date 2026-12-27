// First-run guide quads for the companion window (D3D12 SM 5.1 / SM 6.0 port of
// resources/icons/onboarding/guide.metal): a box's colored light (QUAD_HALO = 13) and the fire
// that eats an answered message (QUAD_BURN = 12). src/hud/shaders.blood splices this into
// pkg/ui/win/shaders.hlsl ahead of the quad pixel shader. Both kinds know what lies behind them,
// so they mix with it in sRGB the way the guide was designed. A faded group carries its fade in
// the alpha of fill.

// Scalar ternaries keep both FXC (SM 5.1, no select()) and DXC (HLSL 2021, scalar ?:) happy.
float3 hex_from_srgb(float3 c) {
    float3 hi = pow(max((c + 0.055f) / 1.055f, float3(0.0f, 0.0f, 0.0f)), float3(2.4f, 2.4f, 2.4f));
    float3 lo = c / 12.92f;
    return float3(
        (c.r <= 0.04045f) ? lo.r : hi.r,
        (c.g <= 0.04045f) ? lo.g : hi.g,
        (c.b <= 0.04045f) ? lo.b : hi.b
    );
}

float3 hex_to_srgb(float3 c) {
    float3 hi = 1.055f * pow(max(c, float3(0.0031308f, 0.0031308f, 0.0031308f)), float3(1.0f / 2.4f, 1.0f / 2.4f, 1.0f / 2.4f)) - 0.055f;
    float3 lo = c * 12.92f;
    return float3(
        (c.r <= 0.0031308f) ? lo.r : hi.r,
        (c.g <= 0.0031308f) ? lo.g : hi.g,
        (c.b <= 0.0031308f) ? lo.b : hi.b
    );
}

// How much of a rounded box, blurred by sigma, is left at p: exact along x and summed along y.
float hex_blurred_box(float2 p, float2 half_sz, float corner, float sigma) {
    float from = clamp(-3.0f * sigma, p.y - half_sz.y, p.y + half_sz.y);
    float gap = (clamp(3.0f * sigma, p.y - half_sz.y, p.y + half_sz.y) - from) / 8.0f;
    float sum = 0.0f;
    [loop]
    for (uint i = 0u; i < 8u; i++) {
        float y = from + gap * ((float)i + 0.5f);
        float past = min(half_sz.y - corner - abs(p.y - y), 0.0f);
        float reach = half_sz.x - corner + sqrt(max(corner * corner - past * past, 0.0f));
        float across = 0.5f * (poly_erf((p.x + reach) * 0.70710678f / sigma) - poly_erf((p.x - reach) * 0.70710678f / sigma));
        sum += across * exp(-0.5f * y * y / (sigma * sigma)) * gap;
    }
    return sum / (2.5066283f * sigma);
}

// Light around a box, blurred like a shadow (onb_halo in src/onboarding/kit.blood).
//
//   radii        the box's corner radius, the blur, how far the quad reaches past the box
//   border       0, strength
//   fill         what the light falls on (premultiplied by group fade)
//   second_ink   its color (premultiplied by group fade)
float4 hex_halo(QuadInst q, float2 p, float2 half_sz, float2 pixel, float clip_cov) {
    float4 fill = unpack_f16x4(q.fill);
    float4 radii = unpack_f16x4(q.radii);
    float4 border = unpack_f16x4(q.border);
    float4 second_ink = unpack_f16x4(q.second_ink);
    float shown = fill.a;
    float t = hex_blurred_box(p, half_sz - radii.z, radii.x, max(radii.y * 0.5f, 0.25f)) * border.y;
    if (shown <= 0.002f || t <= 0.0005f) {
        discard;
    }
    float inv_shown = 1.0f / max(shown, 0.002f);
    float3 on = fill.rgb * inv_shown;
    float3 to = hex_from_srgb(lerp(hex_to_srgb(on), hex_to_srgb(second_ink.rgb * inv_shown), t));
    // More alpha than the mix needs leaves the dither room below it.
    float a = min(1.0f - pow(max(1.0f - min(t, 1.0f), 0.0f), 2.4f) + 0.06f * smoothstep(0.0f, 0.02f, t), 1.0f);
    float3 dither_step = max(
        2.27488f * pow(max(to, float3(0.0031308f, 0.0031308f, 0.0031308f)), float3(7.0f / 12.0f, 7.0f / 12.0f, 7.0f / 12.0f)),
        float3(1.0f / 12.92f, 1.0f / 12.92f, 1.0f / 12.92f)
    );
    float3 rgb = max(to + ign_dither(pixel) * dither_step - on * (1.0f - a), float3(0.0f, 0.0f, 0.0f));
    return float4(rgb, a) * (clip_cov * shown);
}

// The fire (onb_burn in src/onboarding/game/fx.blood). It paints what is behind the card back over
// what has burned; the quad reaches 40 points past the card on every side.
//
//   radii        where the lightning hit the card (x, y), its corner radius, the scale it is drawn at
//   border       0, seconds it has burned, the seed's low ten bits, the rest of the seed
//   fill         what is behind the card (alpha = group fade)
//   second_ink   the hot core; alpha 1 on a dark page, 0 on a light one
//   shadow       the fire's glow; alpha is how much of it colors the soot

static const float HEX_BURN_EDGE = 0.04f;
static const float HEX_BURN_SECS = 0.95f;

float hex_burn_hash(uint value, uint salt) {
    uint h = (value * 0x9E3779B1u) ^ (salt * 0x85EBCA77u);
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 12u);
    h = h * 0x297A2D39u;
    h = h ^ (h >> 15u);
    return (float)(h >> 8u) / 16777216.0f;
}

float hex_burn_cell(int2 cell, uint salt) {
    return hex_burn_hash(asuint(cell.x) + asuint(cell.y) * 0x27D4EB2Fu, salt);
}

float hex_burn_noise(float2 p, uint salt) {
    float2 c = floor(p);
    float2 f = p - c;
    int2 i = int2(c);
    float2 u = f * f * (3.0f - 2.0f * f);
    float above = lerp(hex_burn_cell(i, salt), hex_burn_cell(i + int2(1, 0), salt), u.x);
    float below = lerp(hex_burn_cell(i + int2(0, 1), salt), hex_burn_cell(i + int2(1, 1), salt), u.x);
    return lerp(above, below, u.y);
}

// When, in 0..1 of the burn, the fire reaches a point of the card.
float hex_burn_field(float2 at, float2 size, float2 hit, uint seed) {
    float far_dist = max(length(max(hit, size - hit)), 1.0f);
    float2 q = at * 0.035f;
    float sum = 0.0f;
    float part = 0.5f;
    [unroll]
    for (uint octave = 0u; octave < 4u; octave++) {
        sum += hex_burn_noise(q, seed + octave) * part;
        q = q * 2.03f + float2(17.0f, 5.0f);
        part *= 0.5f;
    }
    float noise = clamp((sum / 0.9375f - 0.2f) / 0.6f, 0.0f, 1.0f);
    return clamp(0.75f * length(at - hit) / far_dist + 0.25f * noise, 0.0f, 1.0f);
}

// Light is added on a dark page (alpha 0 under ONE / INV_SRC_ALPHA) and painted on a light one.
float4 hex_burn_emit(float3 light, bool dark) {
    float4 out_col = float4(0.0f, 0.0f, 0.0f, 0.0f);
    if (dark) {
        out_col = float4(light, 0.0f);
    } else {
        float peak = max(light.r, max(light.g, light.b));
        if (peak > 1e-5f) {
            float a = clamp(peak * 1.6f, 0.0f, 1.0f);
            out_col = float4(light / peak * 0.85f * a, a);
        }
    }
    return out_col;
}

float4 hex_burn(QuadInst q, float2 p, float2 half_sz, float aa, float clip_cov) {
    float4 fill = unpack_f16x4(q.fill);
    float4 radii = unpack_f16x4(q.radii);
    float4 border = unpack_f16x4(q.border);
    float4 second_ink = unpack_f16x4(q.second_ink);
    float4 shadow = unpack_f16x4(q.shadow);
    float shown = fill.a;
    if (shown <= 0.002f) {
        discard;
    }
    float inv_shown = 1.0f / max(shown, 0.002f);
    float k = max(radii.w, 0.01f);
    float2 size = half_sz * 2.0f / k - 80.0f;
    float2 at = p / k + size * 0.5f;
    uint seed = (uint)(max(border.z, 0.0f) + 0.5f) | ((uint)(max(border.w, 0.0f) + 0.5f) << 10u);
    float age = border.y;
    bool dark = second_ink.w > 0.5f * shown;
    float3 core = second_ink.rgb * inv_shown;
    float3 corona = shadow.rgb;

    float f = hex_burn_field(at, size, radii.xy / k, seed);
    float soft = max(fwidth(f), 1e-4f);
    float u = clamp(age / HEX_BURN_SECS, 0.0f, 1.0f);
    float lead = f - ((1.0f - pow(max(1.0f - u, 0.0f), 1.35f)) * (1.0f + 2.0f * HEX_BURN_EDGE) - HEX_BURN_EDGE);
    float keep = smoothstep(-soft, soft, lead);
    float rim = keep * (1.0f - smoothstep(0.0f, HEX_BURN_EDGE, lead));
    float scorch = keep * (1.0f - smoothstep(HEX_BURN_EDGE, HEX_BURN_EDGE * 3.0f, lead));

    // Soot and embers only lie on the card itself.
    float d = sdf_rrect(at - size * 0.5f, size * 0.5f, radii.z / k, true) * k;
    float on = clamp(0.5f - d / (2.0f * aa), 0.0f, 1.0f);
    float flicker = 0.75f + 0.5f * hex_burn_noise(at * 0.18f + float2(age * 9.0f, 0.0f), 77u);
    float hot = rim * rim;
    float3 edge = lerp(corona * 0.8f, core * 1.2f, hot * hot) * rim * 1.2f;
    float4 ember = hex_burn_emit(edge * flicker * on, dark);
    float soot = 1.0f - pow(max(1.0f - 0.8f * max(scorch - rim, 0.0f) * on, 0.0f), 2.2f);
    float3 rgb = corona * shadow.w * soot + ember.rgb;
    float a = max(soot, ember.a);

    // Where it has burned, the page shows again.
    rgb = rgb * keep + fill.rgb * inv_shown * (1.0f - keep);
    a = a * keep + (1.0f - keep);

    float outside = length(at - clamp(at, float2(0.0f, 0.0f), size));
    float near_glow = exp(-lead * lead / (HEX_BURN_EDGE * HEX_BURN_EDGE * 4.0f)) * exp(-outside / 2.5f);
    float live = 1.0f - smoothstep(HEX_BURN_SECS * 0.85f, HEX_BURN_SECS * 1.1f, age);
    float4 halo = hex_burn_emit(corona * near_glow * live * (dark ? 0.3f : 0.15f), dark);
    rgb = halo.rgb + rgb * (1.0f - halo.a);
    a = halo.a + a * (1.0f - halo.a);
    return float4(rgb, a) * (clip_cov * shown);
}
