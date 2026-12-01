//! Liquid Coalesce's start (`Juice::Coalesce` / Labs › Liquid Glass HUD):
//! the field wakes as one phosphor display. A seed lights in the middle and a
//! bright, warm front blooms out from it, revealing the live trace behind it.
//! Nothing is swapped in on a frame: the light is charge per dot that decays
//! exponentially, so it cools and never cuts.
//!
//! Processing, release, and done stay stock, so letting go of the shortcut is
//! quiet.
//!
//! Coordinates are dots: `u` across from the middle column, `v` down from
//! the middle row.

/// The pack's phosphor persistence, s: short, so the crest stays crisp.
const PERSISTENCE: f32 = 0.09;

fn g(x: f32, width: f32) -> f32 {
    (-(x / width) * (x / width)).exp()
}

/// 0 at `a` to 1 at `b` (either way round), smoothly.
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A critically damped step from 0 to 1 with time constant `tau`: no
/// overshoot and no corner, leaving 0 with zero speed.
fn settle(t: f32, tau: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    let k = t / tau;
    1.0 - (1.0 + k) * (-k).exp()
}

/// How much of the unlit dot lattice shows `e` s into recording: lit
/// quickly, so the wake arrives on a bright field instead of a dark one.
pub(super) fn wake_grid(e: f32) -> f32 {
    settle(e, 0.055)
}

/// How the start shows at one dot: how much of the trace stays (`keep`)
/// and the pack's own phosphor light there.
struct Look {
    keep: f32,
    light: f32,
}

fn look(u: f32, v: f32, e: f32, span: f32) -> Look {
    // A seed lights in the middle, and a warm front blooms out from it on a
    // damped curve, brighter and tighter than a plain reveal.
    let front = (span + 3.0) * settle(e, 0.065);
    let r = u.hypot(2.2 * v);
    let seed = 0.95 * g(r, 0.95) * smooth(0.0, 0.015, e) * (-e / 0.06).exp();
    let bead = 0.85 * g(r - front, 1.05) * (1.0 - smooth(0.2, 0.36, e));
    Look {
        keep: smooth(front + 0.4, front - 2.6, r),
        light: seed.max(bead),
    }
}

/// One draw: Dot scope's picture this step, which the wake redraws.
pub(super) struct Field<'a> {
    /// The wake's phosphor charge per dot.
    pub glyph: &'a mut [f32],
    /// (brightness, freshness) per dot, row by row: the trace in, the
    /// wake's picture out.
    pub dots: &'a mut [[f32; 2]],
    pub columns: usize,
    pub rows: usize,
    /// How far right of the plate's middle the dots sit, in dots.
    pub shift: f32,
    /// The plate's reach either side of the middle now, in dots.
    pub span: f32,
}

/// The trace at fractional dot (`x`, `y`), zero off the field.
fn sample(trace: &[[f32; 2]], columns: usize, rows: usize, x: f32, y: f32) -> [f32; 2] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut out = [0.0; 2];
    for (dx, dy, w) in [
        (0.0, 0.0, (1.0 - fx) * (1.0 - fy)),
        (1.0, 0.0, fx * (1.0 - fy)),
        (0.0, 1.0, (1.0 - fx) * fy),
        (1.0, 1.0, fx * fy),
    ] {
        let (i, j) = (x0 + dx, y0 + dy);
        if i < 0.0 || j < 0.0 || i >= columns as f32 || j >= rows as f32 {
            continue;
        }
        let dot = trace[j as usize * columns + i as usize];
        out[0] += w * dot[0];
        out[1] += w * dot[1] * dot[0];
    }
    out[1] /= out[0].max(1e-4);
    out
}

/// Redraws `field` for Liquid Coalesce's start, `t` s into recording,
/// `hb` s since the last draw.
pub(super) fn draw(field: Field<'_>, t: f32, hb: f32) {
    const SUB: usize = 4;
    let keep = (-hb / PERSISTENCE).exp();
    let (columns, rows) = (field.columns, field.rows);
    let middle = ((columns as f32 - 1.0) / 2.0, (rows as f32 - 1.0) / 2.0);
    let trace = field.dots.to_vec();
    for j in 0..rows {
        for i in 0..columns {
            let n = j * columns + i;
            let (u, v) = (i as f32 - middle.0 + field.shift, j as f32 - middle.1);
            let now = look(u, v, t, field.span);
            // The light between this draw and the last, so the moving crest
            // leaves a continuous trail.
            let mut excite = now.light;
            for k in 1..SUB {
                let back = hb * k as f32 / SUB as f32;
                let then = look(u, v, t - back, field.span);
                excite = excite.max((-back / PERSISTENCE).exp() * then.light);
            }
            let glow = (field.glyph[n] * keep).max(excite);
            field.glyph[n] = glow;
            let [power, fresh] = sample(
                &trace,
                columns,
                rows,
                u + middle.0 - field.shift,
                v + middle.1,
            );
            let voice = (power * now.keep).min(1.0);
            let total = 1.0 - (1.0 - glow.min(1.0)) * (1.0 - voice);
            let fresh = (excite + voice * fresh) / (glow + voice + 1e-4);
            field.dots[n] = [total.clamp(0.0, 1.0), fresh.clamp(0.0, 1.0)];
        }
    }
}
