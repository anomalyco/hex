#include <metal_stdlib>
using namespace metal;

// Meetings' waveform: a fixed grid of round dots that loudness passes through. Everything it
// draws reaches zero before the view's edge, so there is never a box around it.
//
// grid:  x pitch, y rows above the middle, z the column "now" is on, w one pixel (points)
// state: x loudness now, y calm (1 = paused), z progress (points from the left, < 0 for none)
// fade:  x left, y right (points), z strength of the unlit grid, w 1 when nothing is heard yet
//        to the right of now
[[ stitchable ]] half4 meetingWave(
    float2 p, float2 size, float4 grid, float4 state, float4 fade,
    half4 ink, half4 hot, half4 rest,
    device const float *levels, int count
) {
    float pitch = grid.x, reach = grid.y, now = grid.z, px = grid.w;
    float middle = size.y * 0.5;
    float calm = state.y;

    float column = round((p.x - now) / pitch);
    float row = round((p.y - middle) / pitch);
    float2 center = float2(now + column * pitch, middle + row * pitch);
    int first = int(floor(now / pitch));
    int index = clamp(int(column) + first, 0, max(count - 1, 0));
    bool ahead = fade.w > 0.5 && column > 0.5;

    float edge = smoothstep(0.0, max(fade.x, 1.0), p.x) * (1.0 - smoothstep(size.x - max(fade.y, 1.0), size.x, p.x));
    // Older sound is quieter to the eye.
    edge *= edge;

    float level = ahead ? 0.0 : levels[index];
    float height = level * reach;
    float up = abs(row);
    float off = up / reach;

    float lit = smoothstep(up - 0.55, up + 0.55, height);
    // The middle row is always there: the line the sound sits on.
    lit = max(lit, up < 0.5 ? (ahead ? 0.16 : 0.42) : 0.0);

    float window = up > reach + 0.5 ? 0.0 : pow(max(0.0, cos(1.5708 * min(1.0, up / (reach + 1.0)))), 1.15);
    float nearD = (p.x - now) / (pitch * 7.0);
    float nearness = fade.w > 0.5 ? exp(-(nearD * nearD)) : 0.0;

    float shown = 1.0;
    float head = 0.0;
    if (state.z >= 0.0) {
        shown = mix(0.26, 1.0, 1.0 - smoothstep(state.z - pitch, state.z + pitch * 0.5, center.x));
        float headD = (center.x - state.z) / (pitch * 2.6);
        head = exp(-(headD * headD));
    }

    float radius = pitch * mix(0.15, 0.355, smoothstep(0.0, 0.7, lit));
    float spot = 1.0 - smoothstep(radius - px * 0.6, radius + px * 0.6, distance(p, center));

    float light = lit * (0.98 - 0.34 * off) * shown * mix(1.0, 0.42, calm);
    light = min(1.0, light * (1.0 + 0.22 * nearness * (1.0 - calm)) + head * lit * 0.25);
    float alpha = max(light, fade.z * window * mix(0.6, 1.0, shown)) * edge * spot;

    half heat = half(smoothstep(0.34, 0.92, off) * lit * (1.0 - calm) * 0.85);
    half3 color = mix(mix(ink.rgb, rest.rgb, half(calm)), hot.rgb, heat);

    // The bloom: what is lit warms the dark around it, softly, inside the same window.
    float soft = 1.0 - abs(p.y - middle) / middle;
    soft = soft * soft * (3.0 - 2.0 * soft);
    float across = (p.x - now) / pitch + float(first);
    int low = clamp(int(floor(across)), 0, max(count - 1, 0));
    int high = min(low + 1, max(count - 1, 0));
    float around = mix(levels[low], levels[high], fract(across));
    if (fade.w > 0.5) around *= 1.0 - smoothstep(-pitch, pitch * 1.5, p.x - now);
    float beyond = max(0.0, abs(p.y - middle) - around * reach * pitch);
    float bloom = around * exp(-beyond / (pitch * 2.4)) * 0.075 * soft * edge * shown * (1.0 - 0.8 * calm);

    // And a wide, slow glow where now is, that breathes with the voice.
    if (fade.w > 0.5) {
        float2 away = float2((p.x - now) / (size.x * 0.40), (p.y - middle) / middle);
        float near = max(0.0, 1.0 - length(away));
        bloom += near * near * (0.018 + 0.085 * state.x) * (1.0 - calm);
    }
    // Under one step of an 8-bit screen a gradient bands; noise breaks it up.
    float noise = fract(52.9829189 * fract(dot(p / px, float2(0.06711056, 0.00583715)))) - 0.5;
    bloom = max(0.0, bloom + noise / 255.0 * step(0.0005, bloom));

    half3 halo = mix(ink.rgb, hot.rgb, 0.45h);
    half a = half(alpha);
    half b = half(bloom) * (1.0h - a);
    return half4(color * a + halo * b, a + b);
}