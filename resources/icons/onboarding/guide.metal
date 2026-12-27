// What the first-run guide adds to the companion window's quads: a box's colored light, and the fire
// that eats an answered message. src/hud_shaders.blood splices this into pkg/ui's library ahead of
// quad_fs. Both kinds know what lies behind them, so they can mix with it in sRGB the way the guide
// was designed. A faded group carries its fade in the alpha of fill.

static inline float3 hex_from_srgb(float3 c) {
    return select(pow((c + 0.055f) / 1.055f, float3(2.4f)), c / 12.92f, c <= 0.04045f);
}

static inline float3 hex_to_srgb(float3 c) {
    return select(1.055f * pow(max(c, 0.0f), float3(1.0f / 2.4f)) - 0.055f, c * 12.92f, c <= 0.0031308f);
}

// How much of a rounded box, blurred by sigma, is left at p: exact along x and summed along y.
static inline float hex_blurred_box(float2 p, float2 half_sz, float corner, float sigma) {
    float from = clamp(-3.0f * sigma, p.y - half_sz.y, p.y + half_sz.y);
    float gap = (clamp(3.0f * sigma, p.y - half_sz.y, p.y + half_sz.y) - from) / 8.0f;
    float sum = 0.0f;
    for (uint i = 0u; i < 8u; i++) {
        float y = from + gap * (float(i) + 0.5f);
        float past = min(half_sz.y - corner - abs(p.y - y), 0.0f);
        float reach = half_sz.x - corner + sqrt(max(corner * corner - past * past, 0.0f));
        float across = 0.5f * (poly_erf((p.x + reach) * 0.70710678f / sigma) - poly_erf((p.x - reach) * 0.70710678f / sigma));
        sum += across * exp(-0.5f * y * y / (sigma * sigma)) * gap;
    }
    return sum / (2.5066283f * sigma);
}

// Light around a box, blurred like a shadow (onb_halo in src/onboarding_kit.blood).
//
//   radii        the box's corner radius, the blur, how far the quad reaches past the box
//   border       0, strength
//   fill         what the light falls on
//   second_ink   its color
static QuadFOut hex_halo(device const QuadInst &q, float2 p, float2 half_sz, float2 pixel, float clip_cov) {
    float shown = float(q.fill.a);
    float t = hex_blurred_box(p, half_sz - float(q.radii.z), float(q.radii.x), max(float(q.radii.y) * 0.5f, 0.25f)) * float(q.border.y);
    if (shown <= 0.002f || t <= 0.0005f) discard_fragment();
    float3 on = float3(q.fill.rgb) / shown;
    float3 to = hex_from_srgb(mix(hex_to_srgb(on), hex_to_srgb(float3(q.second_ink.rgb) / shown), t));
    // More alpha than the mix needs leaves the dither room below it.
    float a = min(1.0f - pow(1.0f - min(t, 1.0f), 2.4f) + 0.06f * smoothstep(0.0f, 0.02f, t), 1.0f);
    float3 step = max(2.27488f * pow(max(to, 0.0031308f), float3(7.0f / 12.0f)), 1.0f / 12.92f);
    float3 rgb = max(to + ign_dither(pixel) * step - on * (1.0f - a), 0.0f);
    return quad_over(float4(rgb, a) * (clip_cov * shown));
}

// The fire (onb_burn in src/onboarding_game_fx.blood). It paints what is behind the card back over
// what has burned; the quad reaches 40 points past the card on every side.
//
//   radii        where the lightning hit the card (x, y), its corner radius, the scale it is drawn at
//   border       0, seconds it has burned, the seed's low ten bits, the rest of the seed
//   fill         what is behind the card
//   second_ink   the hot core; alpha 1 on a dark page, 0 on a light one
//   shadow       the fire's glow; alpha is how much of it colors the soot

constant float HEX_BURN_EDGE = 0.04f;
constant float HEX_BURN_SECS = 0.95f;

static inline float hex_burn_hash(uint value, uint salt) {
    uint h = (value * 0x9E3779B1u) ^ (salt * 0x85EBCA77u);
    h = h ^ (h >> 15u);
    h = h * 0x2C1B3C6Du;
    h = h ^ (h >> 12u);
    h = h * 0x297A2D39u;
    h = h ^ (h >> 15u);
    return float(h >> 8u) / 16777216.0f;
}

static inline float hex_burn_cell(int2 cell, uint salt) {
    return hex_burn_hash(as_type<uint>(cell.x) + as_type<uint>(cell.y) * 0x27D4EB2Fu, salt);
}

static inline float hex_burn_noise(float2 p, uint salt) {
    float2 c = floor(p);
    float2 f = p - c;
    int2 i = int2(c);
    float2 u = f * f * (3.0f - 2.0f * f);
    float above = mix(hex_burn_cell(i, salt), hex_burn_cell(i + int2(1, 0), salt), u.x);
    float below = mix(hex_burn_cell(i + int2(0, 1), salt), hex_burn_cell(i + int2(1, 1), salt), u.x);
    return mix(above, below, u.y);
}

// When, in 0..1 of the burn, the fire reaches a point of the card.
static inline float hex_burn_field(float2 at, float2 size, float2 hit, uint seed) {
    float far = max(length(max(hit, size - hit)), 1.0f);
    float2 q = at * 0.035f;
    float sum = 0.0f;
    float part = 0.5f;
    for (uint octave = 0u; octave < 4u; octave++) {
        sum += hex_burn_noise(q, seed + octave) * part;
        q = q * 2.03f + float2(17.0f, 5.0f);
        part *= 0.5f;
    }
    float noise = clamp((sum / 0.9375f - 0.2f) / 0.6f, 0.0f, 1.0f);
    return clamp(0.75f * length(at - hit) / far + 0.25f * noise, 0.0f, 1.0f);
}

// Light is added on a dark page and painted on a light one.
static inline float4 hex_burn_emit(float3 light, bool dark) {
    if (dark) return float4(light, 0.0f);
    float peak = max(light.r, max(light.g, light.b));
    if (peak <= 1e-5f) return float4(0.0f);
    float a = clamp(peak * 1.6f, 0.0f, 1.0f);
    return float4(light / peak * 0.85f * a, a);
}

static QuadFOut hex_burn(device const QuadInst &q, float2 p, float2 half_sz, float aa, float clip_cov) {
    float shown = float(q.fill.a);
    if (shown <= 0.002f) discard_fragment();
    float k = max(float(q.radii.w), 0.01f);
    float2 size = half_sz * 2.0f / k - 80.0f;
    float2 at = p / k + size * 0.5f;
    uint seed = uint(float(q.border.z) + 0.5f) | (uint(float(q.border.w) + 0.5f) << 10u);
    float age = float(q.border.y);
    bool dark = float(q.second_ink.w) > 0.5f * shown;
    float3 core = float3(q.second_ink.rgb) / shown;
    float3 corona = float3(q.shadow.rgb);

    float f = hex_burn_field(at, size, float2(q.radii.xy) / k, seed);
    float soft = max(fwidth(f), 1e-4f);
    float u = clamp(age / HEX_BURN_SECS, 0.0f, 1.0f);
    float lead = f - ((1.0f - pow(1.0f - u, 1.35f)) * (1.0f + 2.0f * HEX_BURN_EDGE) - HEX_BURN_EDGE);
    float keep = smoothstep(-soft, soft, lead);
    float rim = keep * (1.0f - smoothstep(0.0f, HEX_BURN_EDGE, lead));
    float scorch = keep * (1.0f - smoothstep(HEX_BURN_EDGE, HEX_BURN_EDGE * 3.0f, lead));

    // Soot and embers only lie on the card itself.
    float d = sdf_rrect(at - size * 0.5f, size * 0.5f, float(q.radii.z) / k, true) * k;
    float on = clamp(0.5f - d / (2.0f * aa), 0.0f, 1.0f);
    float flicker = 0.75f + 0.5f * hex_burn_noise(at * 0.18f + float2(age * 9.0f, 0.0f), 77u);
    float hot = rim * rim;
    float3 edge = mix(corona * 0.8f, core * 1.2f, hot * hot) * rim * 1.2f;
    float4 ember = hex_burn_emit(edge * flicker * on, dark);
    float soot = 1.0f - pow(1.0f - 0.8f * max(scorch - rim, 0.0f) * on, 2.2f);
    float3 rgb = corona * float(q.shadow.w) * soot + ember.rgb;
    float a = max(soot, ember.a);

    // Where it has burned, the page shows again.
    rgb = rgb * keep + float3(q.fill.rgb) / shown * (1.0f - keep);
    a = a * keep + (1.0f - keep);

    float outside = length(at - clamp(at, float2(0.0f), size));
    float near = exp(-lead * lead / (HEX_BURN_EDGE * HEX_BURN_EDGE * 4.0f)) * exp(-outside / 2.5f);
    float live = 1.0f - smoothstep(HEX_BURN_SECS * 0.85f, HEX_BURN_SECS * 1.1f, age);
    float4 halo = hex_burn_emit(corona * near * live * (dark ? 0.3f : 0.15f), dark);
    rgb = halo.rgb + rgb * (1.0f - halo.a);
    a = halo.a + a * (1.0f - halo.a);
    return quad_over(float4(rgb, a) * (clip_cov * shown));
}
