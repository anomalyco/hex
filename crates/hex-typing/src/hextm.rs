//! Zero-copy `.hextm` v3 & v4 binary lexicon/n-gram readers + `.hextm` v4 builder/writer.
//!
//! Zero heap allocations are performed when opening or querying `HextmV3` or `HextmV4`.

#[cfg(feature = "std")]
mod builder;
mod v3;
mod v4;

#[cfg(feature = "std")]
pub use builder::HextmV4Builder;
pub use v3::HextmV3;
pub use v4::HextmV4;

pub const HEXTM_MAGIC: u32 = 0x4D54_5848; // "HXTM"
pub const HEXTM_V3: u32 = 3;
pub const HEXTM_V4: u32 = 4;
pub const V4_HEADER_BYTES: usize = 64;
pub const V4_TRIGRAM_RECORD_BYTES: usize = 7;
pub const V4_JOIN_RECORD_BYTES: usize = 15;
pub const MAX_WORD_CODES: usize = 127;
pub const SENTENCE_START_TOKEN: &str = "<s>";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HextmError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u32),
    InvalidAlphabet,
    SizeMismatch,
    CorruptOffsets,
    InvalidWord,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MissedSpaceJoin {
    pub w1: u32,
    pub w2: u32,
    pub cost_q3: u8,
    pub cost_nats: f32,
}

/// Fixed-capacity stack alphabet table (`0 B` heap).
#[derive(Clone)]
pub struct Alphabet {
    len: usize,
    chars: [char; 256],
    base_codes: [u8; 256],
    ascii_to_code: [u8; 128],
    non_ascii: [(u32, u8); 255],
    non_ascii_len: usize,
    apostrophe_code: Option<u8>,
}

impl Alphabet {
    pub(crate) fn parse(data: &[u8], at: usize, letters: usize) -> Result<Self, HextmError> {
        if letters == 0 || letters >= 255 {
            return Err(HextmError::InvalidAlphabet);
        }
        let end = letters
            .checked_mul(8)
            .and_then(|n| at.checked_add(n))
            .ok_or(HextmError::TooShort)?;
        if end > data.len() {
            return Err(HextmError::TooShort);
        }
        let mut chars = ['\0'; 256];
        let mut base_codes = [0u8; 256];
        let mut ascii_to_code = [0u8; 128];
        let mut non_ascii = [(0u32, 0u8); 255];
        let mut non_ascii_len = 0usize;
        let mut seen = [false; 256];

        for i in 0..letters {
            let off = at + 8 * i;
            let scalar = read_u32_le(data, off);
            let ch = char::from_u32(scalar).ok_or(HextmError::InvalidAlphabet)?;
            let code = data[off + 4];
            let base = data[off + 5];
            let c_idx = usize::from(code);
            let b_idx = usize::from(base);
            if c_idx == 0 || c_idx > letters || b_idx == 0 || b_idx > letters || seen[c_idx] {
                return Err(HextmError::InvalidAlphabet);
            }
            seen[c_idx] = true;
            chars[c_idx] = ch;
            base_codes[c_idx] = base;
            if scalar < 128 {
                ascii_to_code[scalar as usize] = code;
            } else {
                non_ascii[non_ascii_len] = (scalar, code);
                non_ascii_len += 1;
            }
        }
        for i in 1..non_ascii_len {
            let mut j = i;
            while j > 0 && non_ascii[j - 1].0 > non_ascii[j].0 {
                non_ascii.swap(j - 1, j);
                j -= 1;
            }
        }
        let apostrophe_code = match ascii_to_code[b'\'' as usize] {
            0 => None,
            c => Some(c),
        };
        Ok(Self {
            len: letters,
            chars,
            base_codes,
            ascii_to_code,
            non_ascii,
            non_ascii_len,
            apostrophe_code,
        })
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn apostrophe_code(&self) -> Option<u8> {
        self.apostrophe_code
    }

    #[inline]
    pub fn char_for_code(&self, code: u8) -> Option<char> {
        let idx = usize::from(code);
        (idx >= 1 && idx <= self.len).then(|| self.chars[idx])
    }

    #[inline]
    pub fn base_code(&self, code: u8) -> u8 {
        self.base_codes[usize::from(code)]
    }

    #[inline]
    pub fn encode_char(&self, ch: char) -> Option<u8> {
        let s = u32::from(ch);
        if s < 128 {
            let c = self.ascii_to_code[s as usize];
            return (c != 0).then_some(c);
        }
        let slice = &self.non_ascii[..self.non_ascii_len];
        let idx = slice.binary_search_by_key(&s, |&(k, _)| k).ok()?;
        Some(slice[idx].1)
    }

    pub fn encode_str(&self, word: &str, out: &mut [u8]) -> Option<usize> {
        let mut n = 0usize;
        for ch in word.chars() {
            if n >= out.len() {
                return None;
            }
            out[n] = self.encode_char(ch)?;
            n += 1;
        }
        Some(n)
    }

    pub fn decode_codes(&self, codes: &[u8], out_utf8: &mut [u8]) -> Option<usize> {
        let mut pos = 0usize;
        let mut tmp = [0u8; 4];
        for &code in codes {
            let ch = self.char_for_code(code)?;
            let enc = ch.encode_utf8(&mut tmp);
            if pos + enc.len() > out_utf8.len() {
                return None;
            }
            out_utf8[pos..pos + enc.len()].copy_from_slice(enc.as_bytes());
            pos += enc.len();
        }
        Some(pos)
    }
}

/// Unified zero-copy handle for either `.hextm` v3 or `.hextm` v4.
pub enum Hextm<'a> {
    V3(HextmV3<'a>),
    V4(HextmV4<'a>),
}

impl<'a> Hextm<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, HextmError> {
        if data.len() < 8 {
            return Err(HextmError::TooShort);
        }
        if read_u32_le(data, 0) != HEXTM_MAGIC {
            return Err(HextmError::BadMagic);
        }
        match read_u32_le(data, 4) {
            HEXTM_V3 => Ok(Self::V3(HextmV3::open(data)?)),
            HEXTM_V4 => Ok(Self::V4(HextmV4::open(data)?)),
            other => Err(HextmError::UnsupportedVersion(other)),
        }
    }
}

#[inline]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[inline]
pub(crate) fn pack_trigram_key(w1: u16, w2: u16, w3: u16) -> u64 {
    (u64::from(w1) << 32) | (u64::from(w2) << 16) | u64::from(w3)
}

#[inline]
pub(crate) fn read_u16_le(data: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([data[off], data[off + 1]])
}

#[inline]
pub(crate) fn read_u24_le(data: &[u8], off: usize) -> u32 {
    u32::from(data[off]) | (u32::from(data[off + 1]) << 8) | (u32::from(data[off + 2]) << 16)
}

#[inline]
pub(crate) fn read_u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

#[inline]
pub(crate) fn read_u64_le(data: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        data[off],
        data[off + 1],
        data[off + 2],
        data[off + 3],
        data[off + 4],
        data[off + 5],
        data[off + 6],
        data[off + 7],
    ])
}
