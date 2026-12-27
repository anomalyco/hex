// App-icon gallery plate and thumbnail filter (D3D12 SM 5.1 / SM 6.0 port of shaders/app_icon.metal).
// The full-resolution app mark lives on a shallow glass plate. Inverse-project the artwork
// instead of resampling a rotated screenshot. Coordinates are in units of the PNG (the opaque
// icon occupies 412 of its 512 pixels).
// Dispatch flag bits (IMAGE_ICON_PREVIEW / IMAGE_ICON_THUMB) are interpolated directly from
// src/app_icon.blood by src/hud/shaders.blood so this file stays in sync with ImageInst.flags.

float4 hex_mark_sample(Texture2D<float4> art, float2 uv) {
    // Static sampler s1 (image_samp) uses CLAMP; guard [0, 1] explicitly to match MSL
    // address::clamp_to_zero (and reject NaN UVs). SampleLevel stays valid in varying branches.
    float4 out_col = float4(0.0f, 0.0f, 0.0f, 0.0f);
    if (all(uv >= 0.0f) && all(uv <= 1.0f)) {
        float4 c = art.SampleLevel(image_samp, uv, 0.0f);
        out_col = ((image_flags & 1u) != 0u) ? c : float4(c.rgb * c.a, c.a);
    }
    return out_col;
}

// The same native texture also has to read at 18-52 pt. Integrate across a screen pixel in
// linear light so the thin rails survive the reduction. Callers compute dx = ddx(uv) and
// dy = ddy(uv) in uniform control flow before any clip discard or flag branch.
float4 hex_mark_small(Texture2D<float4> art, float2 uv, float2 dx, float2 dy) {
    float4 c = float4(0.0f, 0.0f, 0.0f, 0.0f);
    [unroll]
    for (int i = 0; i < 4; ++i) {
        [unroll]
        for (int j = 0; j < 4; ++j) {
            c += hex_mark_sample(art, uv + (((float)i - 1.5f) * dx + ((float)j - 1.5f) * dy) * 0.25f);
        }
    }
    return c * 0.0625f;
}

float hex_falloff(float2 q, float2 width) {
    float2 a = q / width;
    return exp2(-dot(a, a));
}

float4 hex_mark_glass(Texture2D<float4> art, float2 pt, float4 rect, float4 pose) {
    float side_pt = max(pose.z, 1e-4f);
    float2 p = (pt - rect.xy - 0.5f * rect.zw) / side_pt;
    float2 tilt = pose.xy;
    // Perspective projection of a plane through its center. Pull the nearer
    // edge toward the eye, foreshorten across the hinge, and expose the edge.
    float2 local = p / max(1.0f + dot(p, tilt) * 0.42f, 1e-3f);
    local += tilt * dot(local, tilt) * 0.5f;
    float2 uv = local + 0.5f;
    float4 face = hex_mark_sample(art, uv);
    float4 side = hex_mark_sample(art, uv - tilt * 0.046f);
    side.rgb *= 0.42f;

    // A dim wash of the stone's own light, bounded within the stage.
    float3 stone = hex_mark_sample(art, float2(0.5f, 0.5f)).rgb;
    float3 tint = stone / max(0.14f, max(stone.r, max(stone.g, stone.b)));
    float fade = 1.0f - smoothstep(0.69f, 0.98f, length(p * side_pt / max(rect.zw * 0.5f, float2(1e-4f, 1e-4f))));
    float wash = hex_falloff(p - float2(0.0f, 0.21f), float2(0.398f, 0.32f));
    float4 room = float4(tint * 0.023f * wash, 0.0f);

    // Shadow and a soft, foreshortened reflection meet at the same ground plane.
    float2 foot = p - float2(tilt.x * 0.025f, 0.431f);
    float shade = 0.63f * hex_falloff(foot, float2(0.296f, 0.024f))
                + 0.21f * hex_falloff(foot, float2(0.40f, 0.073f));
    room.rgb *= 1.0f - shade;
    room.a = shade;
    if (foot.y > 0.0f && abs(foot.x) < 0.52f) {
        float2 mirror = float2(uv.x, 0.903f - foot.y * 1.68f);
        float blur = 0.003f + 0.13f * foot.y;
        float4 bounced = float4(0.0f, 0.0f, 0.0f, 0.0f);
        [unroll]
        for (int i = -2; i <= 2; i++) {
            bounced += hex_mark_sample(art, mirror + float2((float)i * blur, 0.0f));
        }
        bounced *= 0.022f * exp2(-foot.y * 29.0f) * smoothstep(0.0f, 0.012f, foot.y);
        room = bounced + room * (1.0f - bounced.a);
    }
    room *= fade;

    // A single softbox crosses the curved glass. Keep the engraved linework
    // and the white porcelain variant legible even at grazing incidence.
    float2 lamp = float2(-0.3f, -0.46f) + tilt * 1.7f;
    float light = hex_falloff(local - lamp, float2(0.36f, 0.22f));
    float strip = local.x + 0.57f * local.y - lerp(-0.78f, 0.78f, pose.w);
    float sheen = exp2(-strip * strip * 36.0f) * 0.046f;
    float edge = max(0.0f, face.a - hex_mark_sample(art, uv - float2(0.002f, 0.003f)).a);
    face.rgb += (1.0f - face.rgb) * (face.a * (0.036f * light + sheen) + 0.14f * light * edge);
    float4 plate = face + side * (1.0f - face.a);
    return plate + room * (1.0f - plate.a);
}
