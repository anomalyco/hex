//! Pure `no_std` IEEE-754 elementary functions (`sqrt`, `ln`, `exp`), QWERTY `KeyLayout`,
//! and normalized 50/50 isotropic + `.hxkg` anisotropic 2D Gaussian tap-cost mixture.

use crate::hextm::Alphabet;
use crate::hxkg::Hxkg;

pub const MAX_LAYOUT_KEYS: usize = 64;
pub const MAX_TAP_CHOICES: usize = 16;

#[inline]
pub(crate) fn sqrt_f64(mut x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 || x.is_infinite() {
        return x;
    }
    let mut scale_out = 1.0f64;
    if x < f64::MIN_POSITIVE {
        x *= 18_014_398_509_481_984.0; // 2^54
        scale_out = 1.0 / 134_217_728.0; // 2^-27
    }
    let bits = x.to_bits();
    let exp_unbiased = ((bits >> 52) & 0x7FF) as i32 - 1023;
    let half_exp = ((exp_unbiased >> 1) + 1023) as u64;
    let odd_bump = if (exp_unbiased & 1) != 0 {
        0x0006_A09E_667F_3BCDu64
    } else {
        0
    };
    let guess_bits = (half_exp << 52)
        | (((bits & 0x000F_FFFF_FFFF_FFFF) >> 1).wrapping_add(odd_bump) & 0x000F_FFFF_FFFF_FFFF);
    let mut y = f64::from_bits(guess_bits);
    for _ in 0..5 {
        y = 0.5 * (y + x / y);
    }
    y * scale_out
}

#[inline]
pub(crate) fn ln_f64(mut x: f64) -> f64 {
    if x.is_nan() || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return f64::NEG_INFINITY;
    }
    if x.is_infinite() {
        return f64::INFINITY;
    }
    let mut k: i32 = 0;
    if x < f64::MIN_POSITIVE {
        x *= 18_014_398_509_481_984.0; // 2^54
        k -= 54;
    }
    let bits = x.to_bits();
    k += ((bits >> 52) & 0x7FF) as i32 - 1023;
    let mut m = f64::from_bits((bits & 0x000F_FFFF_FFFF_FFFF) | (1023u64 << 52));
    if m > core::f64::consts::SQRT_2 {
        m *= 0.5;
        k += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let poly = 1.0
        + s2 * (1.0 / 3.0
            + s2 * (1.0 / 5.0
                + s2 * (1.0 / 7.0
                    + s2 * (1.0 / 9.0
                        + s2 * (1.0 / 11.0 + s2 * (1.0 / 13.0 + s2 * (1.0 / 15.0)))))));
    2.0 * s * poly + f64::from(k) * core::f64::consts::LN_2
}

#[inline]
pub(crate) fn exp_f64(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x >= 709.782_712_893_384 {
        return f64::INFINITY;
    }
    if x <= -745.133_219_101_941 {
        return 0.0;
    }
    let inv_ln2 = core::f64::consts::LOG2_E;
    let kf = x * inv_ln2;
    let k = if kf >= 0.0 {
        (kf + 0.5) as i32
    } else {
        (kf - 0.5) as i32
    };
    const LN2_HI: f64 = 0.693_147_180_369_123_8;
    const LN2_LO: f64 = 1.908_214_929_270_587_7e-10;
    let r = (x - f64::from(k) * LN2_HI) - f64::from(k) * LN2_LO;
    let mut p = 1.0 / 479_001_600.0;
    for &inv in &[
        1.0 / 39_916_800.0,
        1.0 / 3_628_800.0,
        1.0 / 362_880.0,
        1.0 / 40_320.0,
        1.0 / 5_040.0,
        1.0 / 720.0,
        1.0 / 120.0,
        1.0 / 24.0,
        1.0 / 6.0,
        0.5,
        1.0,
        1.0,
    ] {
        p = p * r + inv;
    }
    if k >= -1022 {
        let scale = f64::from_bits(((k + 1023) as u64) << 52);
        p * scale
    } else {
        let k1 = -1022;
        let k2 = k - k1; // negative, >= -53
        let s1 = f64::from_bits(((k1 + 1023) as u64) << 52);
        let s2 = f64::from_bits(((k2 + 1023) as u64) << 52);
        (p * s1) * s2
    }
}

/// 2D touch coordinate in keyboard layout units (points/dp or pitch-normalized units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TapPoint {
    pub x: f32,
    pub y: f32,
}

impl TapPoint {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Space-bar bounding rectangle `(left, top, right, bottom)` in keyboard layout coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpaceRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl SpaceRect {
    #[inline]
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[inline]
    pub fn mid_y(&self) -> f32 {
        0.5 * (self.top + self.bottom)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyCenter {
    pub ch: char,
    pub x: f32,
    pub y: f32,
}

/// Fixed-capacity `no_std` physical/virtual keyboard layout (`0 B` heap).
#[derive(Debug, Clone, Copy)]
pub struct KeyLayout {
    keys: [KeyCenter; MAX_LAYOUT_KEYS],
    key_count: usize,
    pub pitch_x: f32,
    pub pitch_y: f32,
    pub bottom_row_y: f32,
    pub space_rect: Option<SpaceRect>,
    pub sigma_x: f32,
    pub sigma_y: f32,
    pub accent_cost: f32,
    pub space_tap_cost: f32,
    pub space_tap_weight: f32,
    pub is_standard_qwerty: bool,
}

impl Default for KeyLayout {
    fn default() -> Self {
        Self::qwerty_english()
    }
}

impl KeyLayout {
    /// Standard 402 pt portrait English QWERTY geometry (`pitch = 39.5 × 56.0`).
    pub fn qwerty_english() -> Self {
        Self::from_rows(
            &["qwertyuiop", "asdfghjkl", "zxcvbnm"],
            39.5,
            56.0,
            201.0,
            66.5,
            Some(SpaceRect::new(64.76, 212.0, 303.1, 257.0)),
            true,
            5.0,
        )
    }

    /// Pitch-normalized standard English QWERTY geometry (`pitch = 1.0 × 1.0`).
    pub fn qwerty_unit_pitch() -> Self {
        Self::from_rows(
            &["qwertyuiop", "asdfghjkl", "zxcvbnm"],
            1.0,
            1.0,
            4.5,
            0.0,
            Some(SpaceRect::new(1.5, 2.6, 7.5, 3.4)),
            true,
            5.0,
        )
    }

    /// Language-tuned portrait layout matching mobile evaluation geometries.
    pub fn for_language(language: &str) -> Self {
        match language {
            "de" => Self::from_rows(
                &["qwertzuiopü", "asdfghjklöä", "yxcvbnm"],
                36.0,
                56.0,
                201.0,
                66.5,
                Some(SpaceRect::new(64.76, 212.0, 303.1, 257.0)),
                false,
                5.0,
            ),
            "nb" => Self::from_rows(
                &["qwertyuiopå", "asdfghjkløæ", "zxcvbnm"],
                36.0,
                56.0,
                201.0,
                66.5,
                Some(SpaceRect::new(64.76, 212.0, 303.1, 257.0)),
                false,
                5.0,
            ),
            "fr" => Self::from_rows(
                &["azertyuiop", "qsdfghjklm", "wxcvbn"],
                39.5,
                56.0,
                201.0,
                66.5,
                Some(SpaceRect::new(64.76, 212.0, 303.1, 257.0)),
                false,
                5.0,
            ),
            "es" => Self::from_rows(
                &["qwertyuiop", "asdfghjklñ", "zxcvbnm"],
                39.5,
                56.0,
                201.0,
                66.5,
                Some(SpaceRect::new(64.76, 212.0, 303.1, 257.0)),
                false,
                f32::INFINITY,
            ),
            _ => Self::qwerty_english(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_rows(
        rows: &[&str],
        pitch_x: f32,
        pitch_y: f32,
        center_x: f32,
        top_row_y: f32,
        space_rect: Option<SpaceRect>,
        is_standard_qwerty: bool,
        space_tap_cost: f32,
    ) -> Self {
        let mut keys = [KeyCenter {
            ch: '\0',
            x: 0.0,
            y: 0.0,
        }; MAX_LAYOUT_KEYS];
        let mut key_count = 0usize;
        let mut bottom_row_y = top_row_y;

        for (r, &row) in rows.iter().enumerate() {
            let n_chars = row.chars().count();
            if n_chars == 0 {
                continue;
            }
            let y = top_row_y + (r as f32) * pitch_y;
            if y > bottom_row_y {
                bottom_row_y = y;
            }
            let mid = (n_chars as f32 - 1.0) * 0.5;
            for (i, ch) in row.chars().enumerate() {
                if ch == '\'' || key_count >= MAX_LAYOUT_KEYS {
                    continue;
                }
                let x = center_x + (i as f32 - mid) * pitch_x;
                keys[key_count] = KeyCenter { ch, x, y };
                key_count += 1;
            }
        }

        Self {
            keys,
            key_count,
            pitch_x,
            pitch_y,
            bottom_row_y,
            space_rect,
            sigma_x: 0.29,
            sigma_y: 0.26,
            accent_cost: 1.0,
            space_tap_cost,
            space_tap_weight: 0.25,
            is_standard_qwerty,
        }
    }

    #[inline]
    pub fn keys(&self) -> &[KeyCenter] {
        &self.keys[..self.key_count]
    }

    #[inline]
    pub fn center_of(&self, ch: char) -> Option<TapPoint> {
        let lower = ch.to_ascii_lowercase();
        for entry in self.keys() {
            if entry.ch == ch || entry.ch == lower {
                return Some(TapPoint::new(entry.x, entry.y));
            }
        }
        None
    }

    /// Cost of reading a tap on the bottom row's upper half above the space bar as an omitted space.
    pub fn missed_space_tap_cost(&self, tap: TapPoint) -> Option<f32> {
        if !self.space_tap_cost.is_finite() {
            return None;
        }
        let bar = self.space_rect?;
        if bar.right <= bar.left || self.pitch_x <= 0.0 || self.pitch_y <= 0.0 {
            return None;
        }
        let slack = 0.5 * self.pitch_x;
        if tap.x < bar.left - slack
            || tap.x > bar.right + slack
            || tap.y <= self.bottom_row_y - 0.5 * self.pitch_y
            || tap.y > self.bottom_row_y
        {
            return None;
        }
        let sy = f64::from(self.pitch_y) * f64::from(self.sigma_y);
        if sy <= 0.0 {
            return None;
        }
        let to_bar = (f64::from(tap.y) - f64::from(bar.mid_y())) / sy;
        let to_row = (f64::from(tap.y) - f64::from(self.bottom_row_y)) / sy;
        let likelier_row = (0.5 * (to_bar * to_bar - to_row * to_row)).max(0.0);
        Some(self.space_tap_cost + self.space_tap_weight * (likelier_row as f32))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ScoredTap {
    pub costs: [f32; 256],
    pub choices: [(u8, f32); MAX_TAP_CHOICES],
    pub choice_len: u8,
    pub below_letters: bool,
    pub space_tap_cost: f32,
}

impl ScoredTap {
    pub fn compute(
        layout: &KeyLayout,
        tap: TapPoint,
        alphabet: &Alphabet,
        hxkg: Option<&Hxkg<'_>>,
        max_tap_cost: f32,
    ) -> Option<Self> {
        if !tap.x.is_finite()
            || !tap.y.is_finite()
            || layout.pitch_x <= 0.0
            || layout.pitch_y <= 0.0
            || layout.sigma_x <= 0.0
            || layout.sigma_y <= 0.0
        {
            return None;
        }
        let pw = f64::from(layout.pitch_x);
        let ph = f64::from(layout.pitch_y);
        let sx = pw * f64::from(layout.sigma_x);
        let sy = ph * f64::from(layout.sigma_y);
        let iso_norm = f64::from(layout.sigma_x) * f64::from(layout.sigma_y);
        let use_hxkg = layout.is_standard_qwerty && hxkg.is_some();

        let mut raw = [f32::INFINITY; 256];
        for key in layout.keys() {
            let Some(code) = alphabet.encode_char(key.ch) else {
                continue;
            };
            let dx_pts = f64::from(tap.x) - f64::from(key.x);
            let dy_pts = f64::from(tap.y) - f64::from(key.y);
            let z_iso_x = dx_pts / sx;
            let z_iso_y = dy_pts / sy;
            let legacy = 0.5 * (z_iso_x * z_iso_x + z_iso_y * z_iso_y);

            let cost_f64 = if use_hxkg
                && let Some(kg) = hxkg
                && let Some(g) = kg.entry(key.ch)
                && g.sigma_x > 0.0
                && g.sigma_y > 0.0
            {
                let g_sx = g.sigma_x.max(0.10);
                let g_sy = g.sigma_y.max(0.10);
                let rho = g.rho.clamp(-0.85, 0.85);
                let dx_pitch = dx_pts / pw - g.mu_x;
                let dy_pitch = dy_pts / ph - g.mu_y;
                let det_term = ln_f64(g_sx * g_sy * sqrt_f64(1.0 - rho * rho) / iso_norm);
                let fitted = 0.5 * g.mahalanobis_sq(dx_pitch, dy_pitch, 1.0) + det_term;
                let best = legacy.min(fitted);
                best - ln_f64(0.5 * exp_f64(best - legacy) + 0.5 * exp_f64(best - fitted))
            } else {
                legacy
            };
            raw[usize::from(code)] = cost_f64 as f32;
        }

        let mut costs = raw;
        let alpha_len = alphabet.len();
        for code_idx in 1..=alpha_len {
            let code = code_idx as u8;
            let base = alphabet.base_code(code);
            if base != code && raw[usize::from(base)].is_finite() {
                costs[code_idx] = raw[code_idx].min(raw[usize::from(base)] + layout.accent_cost);
            } else if !raw[code_idx].is_finite()
                && let Some(ch) = alphabet.char_for_code(code)
            {
                let fallback_ch = match ch {
                    'ß' => Some('s'),
                    'œ' => Some('o'),
                    'æ' => Some('a'),
                    _ => None,
                };
                if let Some(fch) = fallback_ch
                    && let Some(fc) = alphabet.encode_char(fch)
                    && raw[usize::from(fc)].is_finite()
                {
                    costs[code_idx] = raw[usize::from(fc)] + layout.accent_cost;
                }
            }
        }

        let mut row_min = f32::INFINITY;
        for &c in &costs[1..=alpha_len] {
            if c < row_min {
                row_min = c;
            }
        }
        if !row_min.is_finite() {
            return None;
        }
        for c in &mut costs[1..=alpha_len] {
            if c.is_finite() {
                *c = (*c - row_min).max(0.0);
            }
        }

        let apos = alphabet.apostrophe_code();
        let mut choices = [(0u8, f32::INFINITY); MAX_TAP_CHOICES];
        let mut choice_len = 0usize;
        for (code_idx, &c) in costs.iter().enumerate().take(alpha_len + 1).skip(1) {
            let code = code_idx as u8;
            if Some(code) == apos {
                continue;
            }
            if !c.is_finite() || c > max_tap_cost {
                continue;
            }
            if choice_len == MAX_TAP_CHOICES && c >= choices[choice_len - 1].1 {
                continue;
            }
            let mut pos = choice_len;
            while pos > 0 && c < choices[pos - 1].1 {
                pos -= 1;
            }
            if choice_len < MAX_TAP_CHOICES {
                choice_len += 1;
            }
            let mut s = choice_len - 1;
            while s > pos {
                choices[s] = choices[s - 1];
                s -= 1;
            }
            choices[pos] = (code, c);
        }

        Some(Self {
            costs,
            choices,
            choice_len: choice_len as u8,
            below_letters: tap.y > layout.bottom_row_y,
            space_tap_cost: layout.missed_space_tap_cost(tap).unwrap_or(f32::INFINITY),
        })
    }
}
