// Orthographic, 22 degrees off the normal. Coordinates are in points, +Z out
// of the keyboard. Each cap has its own projection, independent of chord width.
constant float kKeySin = .375f;
constant float kKeyCos = .927025f;

static inline float key_footprint(float2 xy, float2 halfSize) {
    const float r = 10.f;
    float2 d = abs(xy) - halfSize + r;
    return length(max(d, 0.f)) + min(max(d.x, d.y), 0.f) - r;
}

// Draft the wall inward towards a rolled shoulder. Cut a shallow cylindrical
// dish through the top, with a gentler curve under the legend front to back.
static inline float key_field(float3 p, float2 halfSize, float top) {
    float2 uv = p.xy / halfSize;
    float dish = .86f * max(0.f, 1.f - dot(uv*uv, float2(.77f, .23f)));
    float taper = .125f * (p.z - top);
    float side = key_footprint(p.xy, halfSize - 1.1f - taper);
    float bevel = min(2.35f, .48f * top);
    float2 d = float2(side, max(p.z - top + dish, -p.z - 1.15f)) + bevel;
    return min(max(d.x, d.y), 0.f) + length(max(d, 0.f)) - bevel;
}

static inline float3 key_normal(float3 p, float2 size, float top) {
    float3 e = float3(.035f, 0.f, 0.f);
    return normalize(float3(
        key_field(p+e, size, top) - key_field(p-e, size, top),
        key_field(p+e.yxz, size, top) - key_field(p-e.yxz, size, top),
        key_field(p+e.zyx, size, top) - key_field(p-e.zyx, size, top)));
}

static inline float key_lobe(float3 reflected, float3 axis, float sharpness) {
    return exp2(sharpness * (dot(reflected, normalize(axis)) - 1.f));
}

static inline float4 key_sample(float2 pixel, float2 size, float3 resin, float3 bounce,
                                float travel, float2 lamp, float warmth) {
    // Travel is the projected motion of the legend in points.
    float top = 10.5f - travel / kKeySin;
    pixel.y -= 2.f;
    float2 floorXY = float2(pixel.x, pixel.y / kKeyCos);
    float footprint = key_footprint(floorXY, size);
    float cast = key_footprint(floorXY - float2(.07f,.15f)*top, size);
    float shade = .38f * exp2(-max(0.f, footprint) * 1.48f)
                + .36f * exp2(-max(0.f, cast) / (.42f + top*.16f));
    float4 floorColor = float4(bounce * warmth * .14f * shade, shade);
    if (footprint > 4.6f) return floorColor;

    float3 view = float3(0.f, kKeySin, kKeyCos);
    float3 p = float3(floorXY, 0.f) + view * ((top + .1f) / kKeyCos);
    for (int i = 0; i < 22; i++) {
        float stepSize = key_field(p, size, top);
        if (stepSize < .014f) break;
        p -= stepSize * .93f * view;
        if (p.z < 0.f) return floorColor;
    }
    if (key_field(p, size, top) > .025f) return floorColor;

    float3 n = key_normal(p, size, top);
    float3 refl = reflect(-view, n);
    float2 uv = p.xy / size;
    float3 light = normalize(float3(-.42f, -.77f, .82f));
    float v = saturate(dot(n, view));
    float diffuse = .30f + .66f*saturate(dot(n, light)) + .12f*saturate(n.z);
    float ao = smoothstep(-1.2f, 3.7f, p.z);
    float3 base = resin * diffuse * (.42f + .58f * ao);
    float3 panel = float3(-.38f + lamp.x, -.85f + lamp.y, .68f);
    // Broad, diffused overhead source and a narrow pearl strip. Reflection
    // position follows the pointer while the switch stays mechanically fixed.
    float satin = key_lobe(refl, panel, 5.f);
    float3 strip = float3(-.33f + lamp.x, -.94f, .12f + lamp.y);
    float spec = key_lobe(refl, strip, 23.f);
    float rim = key_lobe(refl, float3(.92f, -.60f, .10f), 18.f);
    float grazing = (1.f-v)*(1.f-v);
    float3 c = base * (1.f - .088f*uv.y - .085f*travel)
             + (.010f + .018f*satin) * saturate(n.z)
             + .164f*spec + .053f*rim
             + .075f*grazing*ao;
    c += .006f * smoothstep(.12f,.95f, n.y) * ao;
    c += bounce * warmth * (.08f + .39f*saturate(n.y) * ao);
    return float4(c, 1.f);
}

static inline QuadFOut hex_keycap(device const QuadInst &q, float2 p, float pixelSize) {
    float4 params = float4(q.border);
    float scale = max(params.y, 1e-4f);
    float2 size = float2(q.rect.zw) * (.5f / scale) - 12.f;
    size.y = (size.y - 2.f) / kKeyCos;
    size = max(size, float2(1.f));
    float4 result = 0.f;
    // A rotated grid keeps the bevel stable during sub-point key travel.
    for (int i = 0; i < 4; i++) {
        float2 offset = float2(.125f, .375f);
        if (i == 1) offset = float2(-.375f, .125f);
        if (i == 2) offset = float2(-.125f, -.375f);
        if (i == 3) offset = float2(.375f, -.125f);
        result += key_sample((p + pixelSize*offset)/scale, size, float3(q.fill.rgb),
                             float3(q.second_ink.rgb), params.x, params.zw, float(q.shadow.y));
    }
    result *= .25f;
    result.rgb = max(result.rgb + ign_dither(p / pixelSize) * .42f * result.a, float3(0.f));
    return quad_over(result);
}
