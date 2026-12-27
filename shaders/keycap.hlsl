// Orthographic, 22 degrees off the normal (D3D12 SM 5.1 / SM 6.0 port of shaders/keycap.metal).
// Coordinates are in points, +Z out of the keyboard. Each cap has its own projection,
// independent of chord width.
//   fill.rgb       resin color (linear RGB)
//   second_ink.rgb bounce color (linear RGB, pal.accent)
//   border         (travel_pt, cap_scale, lamp_x, lamp_y)
//   shadow.y       warmth (press when blood_theme, else 0)

static const float kKeySin = 0.375f;
static const float kKeyCos = 0.927025f;

float key_footprint(float2 xy, float2 halfSize) {
    const float r = 10.0f;
    float2 d = abs(xy) - halfSize + r;
    return length(max(d, float2(0.0f, 0.0f))) + min(max(d.x, d.y), 0.0f) - r;
}

// Draft the wall inward towards a rolled shoulder. Cut a shallow cylindrical
// dish through the top, with a gentler curve under the legend front to back.
float key_field(float3 p, float2 halfSize, float top) {
    float2 uv = p.xy / halfSize;
    float dish = 0.86f * max(0.0f, 1.0f - dot(uv * uv, float2(0.77f, 0.23f)));
    float taper = 0.125f * (p.z - top);
    float side = key_footprint(p.xy, halfSize - 1.1f - taper);
    float bevel = min(2.35f, 0.48f * top);
    float2 d = float2(side, max(p.z - top + dish, -p.z - 1.15f)) + bevel;
    return min(max(d.x, d.y), 0.0f) + length(max(d, float2(0.0f, 0.0f))) - bevel;
}

float3 key_normal(float3 p, float2 size, float top) {
    float3 e = float3(0.035f, 0.0f, 0.0f);
    return normalize(float3(
        key_field(p + e, size, top) - key_field(p - e, size, top),
        key_field(p + e.yxz, size, top) - key_field(p - e.yxz, size, top),
        key_field(p + e.zyx, size, top) - key_field(p - e.zyx, size, top)
    ));
}

float key_lobe(float3 reflected, float3 axis, float sharpness) {
    return exp2(sharpness * (dot(reflected, normalize(axis)) - 1.0f));
}

float4 key_sample(
    float2 pixel, float2 size, float3 resin, float3 bounce,
    float travel, float2 lamp, float warmth
) {
    // Travel is the projected motion of the legend in points.
    float top = 10.5f - travel / kKeySin;
    pixel.y -= 2.0f;
    float2 floorXY = float2(pixel.x, pixel.y / kKeyCos);
    float footprint = key_footprint(floorXY, size);
    float cast_d = key_footprint(floorXY - float2(0.07f, 0.15f) * top, size);
    float shade = 0.38f * exp2(-max(0.0f, footprint) * 1.48f)
                + 0.36f * exp2(-max(0.0f, cast_d) / (0.42f + top * 0.16f));
    float4 out_col = float4(bounce * warmth * 0.14f * shade, shade);

    if (footprint <= 4.6f) {
        float3 view = float3(0.0f, kKeySin, kKeyCos);
        float3 p = float3(floorXY, 0.0f) + view * ((top + 0.1f) / kKeyCos);
        bool missed = false;
        [loop]
        for (int i = 0; i < 22; i++) {
            float stepSize = key_field(p, size, top);
            if (stepSize < 0.014f) {
                break;
            }
            p -= stepSize * 0.93f * view;
            if (p.z < 0.0f) {
                missed = true;
                break;
            }
        }
        if (!missed && key_field(p, size, top) <= 0.025f) {
            float3 n = key_normal(p, size, top);
            float3 refl = reflect(-view, n);
            float2 uv = p.xy / size;
            float3 light = normalize(float3(-0.42f, -0.77f, 0.82f));
            float v = saturate(dot(n, view));
            float diffuse = 0.30f + 0.66f * saturate(dot(n, light)) + 0.12f * saturate(n.z);
            float ao = smoothstep(-1.2f, 3.7f, p.z);
            float3 base = resin * diffuse * (0.42f + 0.58f * ao);
            float3 panel = float3(-0.38f + lamp.x, -0.85f + lamp.y, 0.68f);
            // Broad, diffused overhead source and a narrow pearl strip. Reflection
            // position follows the pointer while the switch stays mechanically fixed.
            float satin = key_lobe(refl, panel, 5.0f);
            float3 strip = float3(-0.33f + lamp.x, -0.94f, 0.12f + lamp.y);
            float spec = key_lobe(refl, strip, 23.0f);
            float rim = key_lobe(refl, float3(0.92f, -0.60f, 0.10f), 18.0f);
            float grazing = (1.0f - v) * (1.0f - v);
            float3 c = base * (1.0f - 0.088f * uv.y - 0.085f * travel)
                     + (0.010f + 0.018f * satin) * saturate(n.z)
                     + 0.164f * spec + 0.053f * rim
                     + 0.075f * grazing * ao;
            c += 0.006f * smoothstep(0.12f, 0.95f, n.y) * ao;
            c += bounce * warmth * (0.08f + 0.39f * saturate(n.y) * ao);
            out_col = float4(c, 1.0f);
        }
    }
    return out_col;
}

float4 hex_keycap(QuadInst q, float2 p, float pixelSize) {
    float4 params = unpack_f16x4(q.border);
    float3 resin = unpack_f16x4(q.fill).rgb;
    float3 bounce = unpack_f16x4(q.second_ink).rgb;
    float warmth = unpack_f16x4(q.shadow).y;
    float cap_scale = max(params.y, 1e-4f);
    float2 size = q.rect.zw * (0.5f / cap_scale) - 12.0f;
    size.y = (size.y - 2.0f) / kKeyCos;
    size = max(size, float2(1.0f, 1.0f));
    float4 result = float4(0.0f, 0.0f, 0.0f, 0.0f);
    // A rotated grid keeps the bevel stable during sub-point key travel.
    [loop]
    for (int i = 0; i < 4; i++) {
        float2 offset = float2(0.125f, 0.375f);
        if (i == 1) { offset = float2(-0.375f, 0.125f); }
        if (i == 2) { offset = float2(-0.125f, -0.375f); }
        if (i == 3) { offset = float2(0.375f, -0.125f); }
        result += key_sample((p + pixelSize * offset) / cap_scale, size, resin,
                             bounce, params.x, params.zw, warmth);
    }
    result *= 0.25f;
    result.rgb = max(result.rgb + ign_dither(p / pixelSize) * 0.42f * result.a, float3(0.0f, 0.0f, 0.0f));
    return result;
}
