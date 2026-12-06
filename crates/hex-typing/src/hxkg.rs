//! Zero-copy reader and Mahalanobis tap/endpoint scorer for `.hxkg` (608 B Empirical Bayes
//! per-key 2D anisotropic Gaussians).
//!
//! Layout (`HXKG` v1, little-endian, 608 bytes):
//! - Header (`0..128`):
//!   - `0..4`:   magic `0x474B_5848` (`"HXKG"`)
//!   - `4..6`:   `version: u16 = 1`
//!   - `6..8`:   `key_count: u16` (`1..=40` in v1)
//!   - `8..12`:  `nu_0: f32` (Empirical Bayes shrinkage prior pseudocount, e.g. `30.0`)
//!   - `12..72`: `row_priors: [[f32; 5]; 3]` (`(mu_x, mu_y, sigma_x, sigma_y, rho)` per row)
//!   - `72..80`: `fallback_sigma: [f32; 2]` (`(0.29, 0.26)`)
//!   - `80..128`: reserved zeros
//! - Records (`128 .. 128 + 12 * key_count`):
//!   - `0..2`:   `scalar: u16` (Unicode BMP scalar)
//!   - `2..4`:   `mu_x_q12: i16` (`mu_x = val / 4096.0`)
//!   - `4..6`:   `mu_y_q12: i16` (`mu_y = val / 4096.0`)
//!   - `6..8`:   `sigma_x_q12: u16` (`sigma_x = val / 4096.0`)
//!   - `8..10`:  `sigma_y_q12: u16` (`sigma_y = val / 4096.0`)
//!   - `10..12`: `rho_q14: i16` (`rho = val / 16384.0`)

pub const HXKG_MAGIC: u32 = 0x474B_5848;
pub const HXKG_VERSION_V1: u16 = 1;
pub const HXKG_HEADER_BYTES: usize = 128;
pub const HXKG_RECORD_BYTES: usize = 12;
pub const HXKG_EXPECTED_V1_BYTES: usize = 608;
pub const HXKG_MAX_KEYS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HxkgError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u16),
    InvalidKeyCount(u16),
}

/// Empirical Bayes per-key 2D touch offset and anisotropic spread in key pitches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyGaussian {
    pub mu_x: f64,
    pub mu_y: f64,
    pub sigma_x: f64,
    pub sigma_y: f64,
    pub rho: f64,
}

impl Default for KeyGaussian {
    #[inline]
    fn default() -> Self {
        Self {
            mu_x: 0.0,
            mu_y: 0.0,
            sigma_x: 0.29,
            sigma_y: 0.26,
            rho: 0.0,
        }
    }
}

impl KeyGaussian {
    /// Squared anisotropic 2D Mahalanobis distance for pitch-normalized `(dx, dy)` relative to
    /// the key's shifted mean, matching `SwipeDecoder.KeyGaussian.mahalanobisSq` in Swift.
    #[inline]
    pub fn mahalanobis_sq(&self, dx_pitch: f64, dy_pitch: f64, scale: f64) -> f64 {
        let sx = (self.sigma_x * scale).max(0.10);
        let sy = (self.sigma_y * scale).max(0.10);
        let r = self.rho.clamp(-0.85, 0.85);
        let zx = dx_pitch / sx;
        let zy = dy_pitch / sy;
        (zx * zx - 2.0 * r * zx * zy + zy * zy) / (1.0 - r * r)
    }

    /// Spatial tap cost in nats (`0.5 * d_M^2`) for a tap `(tap_x, tap_y)` against a key whose
    /// physical centre is `(key_x, key_y)` on a grid with pitch `(pitch_w, pitch_h)`.
    #[inline]
    pub fn tap_cost(
        &self,
        tap_x: f64,
        tap_y: f64,
        key_x: f64,
        key_y: f64,
        pitch_w: f64,
        pitch_h: f64,
    ) -> f64 {
        if pitch_w <= 0.0 || pitch_h <= 0.0 {
            return f64::INFINITY;
        }
        let dx_pitch = (tap_x - key_x) / pitch_w - self.mu_x;
        let dy_pitch = (tap_y - key_y) / pitch_h - self.mu_y;
        0.5 * self.mahalanobis_sq(dx_pitch, dy_pitch, 1.0)
    }
}

/// Zero-copy view over a read-only `.hxkg` binary buffer.
#[derive(Debug, Clone, Copy)]
pub struct Hxkg<'a> {
    data: &'a [u8],
    count: usize,
    nu_0: f32,
    fallback_sigma: (f32, f32),
}

impl<'a> Hxkg<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, HxkgError> {
        if data.len() < HXKG_HEADER_BYTES {
            return Err(HxkgError::TooShort);
        }
        let magic = read_u32_le(data, 0);
        if magic != HXKG_MAGIC {
            return Err(HxkgError::BadMagic);
        }
        let version = read_u16_le(data, 4);
        if version != HXKG_VERSION_V1 {
            return Err(HxkgError::UnsupportedVersion(version));
        }
        let raw_count = read_u16_le(data, 6);
        let count = usize::from(raw_count);
        if count == 0 || count > HXKG_MAX_KEYS {
            return Err(HxkgError::InvalidKeyCount(raw_count));
        }
        let needed = HXKG_HEADER_BYTES + count * HXKG_RECORD_BYTES;
        if data.len() < needed {
            return Err(HxkgError::TooShort);
        }
        let nu_0 = read_f32_le(data, 8);
        let sx = read_f32_le(data, 72);
        let sy = read_f32_le(data, 76);
        let fallback_sigma = if sx > 0.0 && sy > 0.0 {
            (sx, sy)
        } else {
            (0.29, 0.26)
        };
        Ok(Self {
            data,
            count,
            nu_0,
            fallback_sigma,
        })
    }

    #[inline]
    pub fn key_count(&self) -> usize {
        self.count
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn nu_0(&self) -> f32 {
        self.nu_0
    }

    #[inline]
    pub fn fallback_gaussian(&self) -> KeyGaussian {
        KeyGaussian {
            mu_x: 0.0,
            mu_y: 0.0,
            sigma_x: f64::from(self.fallback_sigma.0),
            sigma_y: f64::from(self.fallback_sigma.1),
            rho: 0.0,
        }
    }

    /// Prior Gaussian for keyboard row `row` (`0 = top`, `1 = home`, `2 = bottom`).
    pub fn row_prior(&self, row: usize) -> Option<KeyGaussian> {
        if row >= 3 {
            return None;
        }
        let off = 12 + row * 20;
        Some(KeyGaussian {
            mu_x: f64::from(read_f32_le(self.data, off)),
            mu_y: f64::from(read_f32_le(self.data, off + 4)),
            sigma_x: f64::from(read_f32_le(self.data, off + 8)),
            sigma_y: f64::from(read_f32_le(self.data, off + 12)),
            rho: f64::from(read_f32_le(self.data, off + 16)),
        })
    }

    #[inline]
    pub fn record_at(&self, index: usize) -> Option<(u16, KeyGaussian)> {
        if index >= self.count {
            return None;
        }
        let off = HXKG_HEADER_BYTES + index * HXKG_RECORD_BYTES;
        let scalar = read_u16_le(self.data, off);
        let mx = read_i16_le(self.data, off + 2);
        let my = read_i16_le(self.data, off + 4);
        let sx = read_u16_le(self.data, off + 6);
        let sy = read_u16_le(self.data, off + 8);
        let rho = read_i16_le(self.data, off + 10);
        Some((
            scalar,
            KeyGaussian {
                mu_x: f64::from(mx) / 4096.0,
                mu_y: f64::from(my) / 4096.0,
                sigma_x: f64::from(sx) / 4096.0,
                sigma_y: f64::from(sy) / 4096.0,
                rho: f64::from(rho) / 16384.0,
            },
        ))
    }

    /// Look up a key's Empirical Bayes 2D Gaussian by character (`O(1)` direct slot for `'a'..='z'`).
    #[inline]
    pub fn entry(&self, ch: char) -> Option<KeyGaussian> {
        let code = u32::from(ch);
        let target = u16::try_from(code).ok()?;
        if (97..=122).contains(&target) {
            let idx = usize::from(target - 97);
            if let Some((scalar, g)) = self.record_at(idx)
                && scalar == target
            {
                return Some(g);
            }
        }
        for idx in 0..self.count {
            if let Some((scalar, g)) = self.record_at(idx)
                && scalar == target
            {
                return Some(g);
            }
        }
        None
    }

    /// Compute anisotropic 2D Mahalanobis tap cost for `ch` (falling back to header isotropic
    /// sigmas when `ch` has no fitted record).
    #[inline]
    pub fn tap_cost_for_char(
        &self,
        ch: char,
        tap: (f64, f64),
        key_centre: (f64, f64),
        pitch: (f64, f64),
    ) -> f64 {
        let g = self.entry(ch).unwrap_or_else(|| self.fallback_gaussian());
        g.tap_cost(tap.0, tap.1, key_centre.0, key_centre.1, pitch.0, pitch.1)
    }
}

#[inline]
fn read_u16_le(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([data[off], data[off + 1]])
}

#[inline]
fn read_i16_le(data: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([data[off], data[off + 1]])
}

#[inline]
fn read_u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

#[inline]
fn read_f32_le(data: &[u8], off: usize) -> f32 {
    f32::from_bits(read_u32_le(data, off))
}
