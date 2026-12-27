// App-icon gallery plate and thumbnail filter (WGSL port of shaders/app_icon.metal / app_icon.hlsl).
// The full-resolution app mark lives on a shallow glass plate. Inverse-project the artwork
// instead of resampling a rotated screenshot. Coordinates are in units of the PNG (the opaque
// icon occupies 412 of its 512 pixels).
// Dispatch flag bits (IMAGE_ICON_PREVIEW / IMAGE_ICON_THUMB) are interpolated directly from
// src/app_icon.blood by src/hud/shaders_wgsl.blood so this file stays in sync with ImageInst.flags.
// Only called from image_fs (image_pl, group 0 + group 1), so image_tex / image_samp stay scoped
// to the image pipeline.

fn hex_mark_sample(uv: vec2<f32>) -> vec4<f32> {
    // image_samp uses clamp-to-edge; guard [0, 1] explicitly to match MSL address::clamp_to_zero
    // (and reject NaN UVs). textureSampleLevel stays valid in non-uniform control flow.
    // pkg/ui/linux uploads straight-alpha sRGB texels (RGBA8UnormSrgb), read back linear here.
    if (all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))) {
        let c = textureSampleLevel(image_tex, image_samp, uv, 0.0);
        return vec4<f32>(c.rgb * c.a, c.a);
    }
    return vec4<f32>(0.0);
}

// The same native texture also has to read at 18-52 pt. Integrate across a screen pixel in
// linear light so the thin rails survive the reduction. Callers compute dx = dpdx(uv) and
// dy = dpdy(uv) in uniform control flow before any clip discard or flag branch.
fn hex_mark_small(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    var c = vec4<f32>(0.0);
    for (var i = 0; i < 4; i = i + 1) {
        for (var j = 0; j < 4; j = j + 1) {
            c = c + hex_mark_sample(uv + ((f32(i) - 1.5) * dx + (f32(j) - 1.5) * dy) * 0.25);
        }
    }
    return c * 0.0625;
}

fn hex_falloff(q: vec2<f32>, width: vec2<f32>) -> f32 {
    let a = q / width;
    return exp2(-dot(a, a));
}

fn hex_mark_glass(pt: vec2<f32>, rect: vec4<f32>, pose: vec4<f32>) -> vec4<f32> {
    let side_pt = max(pose.z, 1e-4);
    let p = (pt - rect.xy - 0.5 * rect.zw) / side_pt;
    let tilt = pose.xy;
    // Perspective projection of a plane through its center. Pull the nearer
    // edge toward the eye, foreshorten across the hinge, and expose the edge.
    var local = p / max(1.0 + dot(p, tilt) * 0.42, 1e-3);
    local = local + tilt * dot(local, tilt) * 0.5;
    let uv = local + vec2<f32>(0.5);
    var face = hex_mark_sample(uv);
    var side = hex_mark_sample(uv - tilt * 0.046);
    side = vec4<f32>(side.rgb * 0.42, side.a);

    // A dim wash of the stone's own light, bounded within the stage.
    let stone = hex_mark_sample(vec2<f32>(0.5, 0.5)).rgb;
    let tint = stone / max(0.14, max(stone.r, max(stone.g, stone.b)));
    let fade = 1.0 - smoothstep(0.69, 0.98, length(p * side_pt / max(rect.zw * 0.5, vec2<f32>(1e-4))));
    let wash = hex_falloff(p - vec2<f32>(0.0, 0.21), vec2<f32>(0.398, 0.32));
    var room = vec4<f32>(tint * 0.023 * wash, 0.0);

    // Shadow and a soft, foreshortened reflection meet at the same ground plane.
    let foot = p - vec2<f32>(tilt.x * 0.025, 0.431);
    let shade = 0.63 * hex_falloff(foot, vec2<f32>(0.296, 0.024))
              + 0.21 * hex_falloff(foot, vec2<f32>(0.40, 0.073));
    room = vec4<f32>(room.rgb * (1.0 - shade), shade);
    if (foot.y > 0.0 && abs(foot.x) < 0.52) {
        let mirror = vec2<f32>(uv.x, 0.903 - foot.y * 1.68);
        let blur = 0.003 + 0.13 * foot.y;
        var bounced = vec4<f32>(0.0);
        for (var i = -2; i <= 2; i = i + 1) {
            bounced = bounced + hex_mark_sample(mirror + vec2<f32>(f32(i) * blur, 0.0));
        }
        bounced = bounced * (0.022 * exp2(-foot.y * 29.0) * smoothstep(0.0, 0.012, foot.y));
        room = bounced + room * (1.0 - bounced.a);
    }
    room = room * fade;

    // A single softbox crosses the curved glass. Keep the engraved linework
    // and the white porcelain variant legible even at grazing incidence.
    let lamp = vec2<f32>(-0.3, -0.46) + tilt * 1.7;
    let light = hex_falloff(local - lamp, vec2<f32>(0.36, 0.22));
    let strip = local.x + 0.57 * local.y - mix(-0.78, 0.78, pose.w);
    let sheen = exp2(-strip * strip * 36.0) * 0.046;
    let edge = max(0.0, face.a - hex_mark_sample(uv - vec2<f32>(0.002, 0.003)).a);
    let face_rgb = face.rgb + (vec3<f32>(1.0) - face.rgb) * (face.a * (0.036 * light + sheen) + 0.14 * light * edge);
    face = vec4<f32>(face_rgb, face.a);
    let plate = face + side * (1.0 - face.a);
    return plate + room * (1.0 - plate.a);
}
