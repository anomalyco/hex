// The full-resolution app mark lives on a shallow glass plate. Inverse-project
// the artwork instead of resampling a rotated screenshot. Coordinates are in
// units of the PNG (the opaque icon occupies 412 of its 512 pixels).
static inline float4 hex_mark_sample(texture2d<float> art, float2 uv) {
    constexpr sampler s(filter::linear, address::clamp_to_zero);
    float4 c = art.sample(s, uv);
    return float4(c.rgb * c.a, c.a);
}

// The same native texture also has to read at 18–52 pt. Integrate across
// a screen pixel in linear light so the thin rails survive the reduction.
static inline float4 hex_mark_small(texture2d<float> art, float2 uv) {
    float2 dx = dfdx(uv), dy = dfdy(uv);
    float4 c = 0.f;
    for (int i = 0; i < 4; ++i) {
        for (int j = 0; j < 4; ++j) {
            c += hex_mark_sample(art, uv + ((i - 1.5f)*dx + (j - 1.5f)*dy)*.25f);
        }
    }
    return c * .0625f;
}

static inline float hex_falloff(float2 q, float2 width) {
    float2 a = q / width;
    return exp2(-dot(a, a));
}

static inline float4 hex_mark_glass(texture2d<float> art, float2 pt, float4 rect, float4 pose) {
    float side_pt = max(pose.z, 1e-4f);
    float2 p = (pt - rect.xy - .5f*rect.zw) / side_pt;
    float2 tilt = pose.xy;
    // Perspective projection of a plane through its centre. Pull the nearer
    // edge toward the eye, foreshorten across the hinge and expose the edge.
    float2 local = p / max(1.f + dot(p, tilt)*.42f, 1e-3f);
    local += tilt * dot(local, tilt) * .5f;
    float2 uv = local + .5f;
    float4 face = hex_mark_sample(art, uv);
    float4 side = hex_mark_sample(art, uv - tilt * .046f);
    side.rgb *= .42f;

    // A dim wash of the stone's own light, bounded within the stage.
    float3 stone = hex_mark_sample(art, float2(.5f)).rgb;
    float3 tint = stone / max(.14f, max(stone.r, max(stone.g, stone.b)));
    float fade = 1.f - smoothstep(.69f, .98f, length(p*side_pt / max(rect.zw*.5f, float2(1e-4f))));
    float wash = hex_falloff(p - float2(.0f,.21f),float2(.398f,.32f));
    float4 room = float4(tint*.023f*wash, 0.f);
    // Shadow and a soft, foreshortened reflection meet at the same ground plane.
    float2 foot = p - float2(tilt.x*.025f,.431f);
    float shade = .63f*hex_falloff(foot,float2(.296f,.024f))
                + .21f*hex_falloff(foot,float2(.40f,.073f));
    room.rgb *= 1.f - shade;
    room.a = shade;
    if (foot.y > 0.f && abs(foot.x) < .52f) {
        float2 mirror = float2(uv.x, .903f - foot.y*1.68f);
        float blur = .003f + .13f*foot.y;
        float4 bounced = 0.f;
        for (int i = -2; i <= 2; i++) {
            bounced += hex_mark_sample(art, mirror + float2(i*blur,0.f));
        }
        bounced *= .022f * exp2(-foot.y*29.f) * smoothstep(0.f,.012f,foot.y);
        room = bounced + room * (1.f - bounced.a);
    }
    room *= fade;

    // A single softbox crosses the curved glass. Keep the engraved linework
    // and the white porcelain variant legible even at grazing incidence.
    float2 lamp = float2(-.3f,-.46f) + tilt * 1.7f;
    float light = hex_falloff(local - lamp,float2(.36f,.22f));
    float strip = local.x + .57f*local.y - mix(-.78f,.78f,pose.w);
    float sheen = exp2(-strip*strip*36.f) * .046f;
    float edge = max(0.f, face.a - hex_mark_sample(art, uv - float2(.002f,.003f)).a);
    face.rgb += (1.f - face.rgb) * (face.a * (.036f*light + sheen) + .14f*light*edge);
    float4 object = face + side * (1.f - face.a);
    return object + room * (1.f - object.a);
}
