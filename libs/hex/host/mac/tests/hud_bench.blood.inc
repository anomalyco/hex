pub fn run_main() -> u8 needs { std.sys.Fs, std.sys.Env, std.sys.Stdio, ui.WindowHost, hex.host.AsrHost, hex.host.StatusHost, hex.host.HotkeyHost } {
    let reveal = env_or("BENCH_REVEAL", "") == "1"
    let _ = hex.host.AsrHost.bench(3, 0, 0, 0, 0)
    for mode in 0..1u64 {
        let w = HUD_WIN_W
        let h = HUD_WIN_H
        let surface = if reveal {
            ui.SurfaceMode.OverlayHud { start_hidden: true, ignores_mouse: true }
        } else { ui.SurfaceMode.Headless {} }
        let sh = ui.Window.open(w.to_f32(), h.to_f32(), "Blood Hex HUD", ui.tokens.Theme.Dark, surface)
        if !sh.is_open() { return 1u8 }
        defer { sh.close() }
        if !reload_hud_shader(mut sh, "hex_hud.metal", ".") || !await_hud_shader(sh) { return 2u8 }
        if !reveal { let _ = hex.host.AsrHost.bench(0, mode, 0, 0, 0) }
        let tb: Vec<u8> = []
        let dt: f32 = 1.0 / 120.0
        let reps = if reveal { 25u64 } else { 5u64 }
        let frames = if reveal { 1u64 } else { 216u64 }
        for rep in 0..reps {
            let scope = DotScope.new(ScopeTuning.default())
            let cap = LiveCaptionState.new()
            let hud = LiveHudState { w, h, shader_ready: true, mode: .Listening }
            let ctrls = HudPillControls {}
            let _ = host_hud_set_glass_pills(0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0)
            for f in 0..frames {
                if reveal {
                    provide { Arena } {
                        let evs: [ui.engine.HostEvent] = std.slice.new<ui.HostEvent>(32, zero_host_event())
                        let _ = sh.poll(4, mut evs)
                    }
                    let _ = hex.host.AsrHost.bench(4, 0, 0, 0, 0)
                    position_hud_on_pointer(mut sh, mut hud)
                }
                let words = f >= 72
                let t = host_now_ns()
                let v = demo_voice_level(f.to_f32() * dt + 0.35)
                let _ = scope.step(dt, .Listening, v)
                hud.optic_v = step_optic_voice(hud.optic_v, v, dt)
                hud.optic_pulse = step_optic_syllable(mut hud.optic_fast, mut hud.optic_slow, v, dt)
                let dock = cap.words.len() > 0 && scope.caption_alpha > 0.05
                let (ang, _) = hud.orb_mom.step(dt, hud.optic_v, hud.optic_pulse, dock)
                hud.pulse_phase = ang
                for k in 0..6u64 {
                    hud.wrap_orbs[k].step(dt, hud.optic_v, hud.optic_pulse, dock, if k == 1 { WrapMode.QuickSweep } else { WrapMode.FullWrap }, if k == 2 { 1.15 } else { 1.0 })
                }
                let text = if words { "making the orb feel completely alive and effortless as every word glides smoothly through the curved glass" } else { "" }
                cap.set_text_measured(sh.host_handle(), text)
                let _ = scope.step_caption(dt, words)
                let _ = cap.step(dt, live_caption_max_w(w.to_f32()))
                let pose = scope.motion_pose()
                let u = scope.uniforms(2.0)
                let cy = h.to_f32() - 38.0 + pose.dy
                let _ = host_hud_poll_hover(ui.Rect.new(200.0, cy, 120.0, 28.0), true)
                if reveal { host_hud_set_alpha(0.0) }
                let t1 = host_now_ns()
                paint_live_hud(mut sh.core.fb, mut tb, hud, scope, pose, u, ctrls, cap, words, cy)
                let t2 = host_now_ns()
                let _ = sh.flush(tb.view_of(), ui.engine.FrameKind.Paint, false)
                if reveal {
                    host_hud_set_alpha(hud_window_alpha(pose))
                    let _ = hex.host.AsrHost.bench(5, mode * 100 + rep, t, t1, t2)
                    host_hud_set_alpha(0.0)
                    continue
                }
                let _ = hex.host.AsrHost.bench(1, rep * 216 + f, t, t1, t2)
                if rep == 0 && (f == 0 || f == 40 || f == 74 || f == 79 || f == 84 || f == 98 || f == 126 || f == 200) {
                    if !sh.screenshot("sample_${mode}_${f}.png") { return 3u8 }
                }
            }
        }
    }
    if !reveal { let _ = hex.host.AsrHost.bench(2, 0, 0, 0, 0) }
    0u8
}
