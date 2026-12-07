use super::{Alphabet, HEXTM_MAGIC, HEXTM_V3, HextmError, MAX_WORD_CODES, read_u32_le};

/// Zero-copy `.hextm` v3 reader matching `TypingDecoderModel` in `TypingDecoder.swift`.
pub struct HextmV3<'a> {
    data: &'a [u8],
    word_count: usize,
    bigram_count: usize,
    language: [u8; 4],
    lang_len: usize,
    alphabet: Alphabet,
    offsets_at: usize,
    unigram_at: usize,
    pair_rows_at: usize,
    pair_words_at: usize,
    pair_costs_at: usize,
    blob_at: usize,
    blob_len: usize,
}

impl<'a> HextmV3<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, HextmError> {
        if data.len() < 28 {
            return Err(HextmError::TooShort);
        }
        if read_u32_le(data, 0) != HEXTM_MAGIC {
            return Err(HextmError::BadMagic);
        }
        let version = read_u32_le(data, 4);
        if version != HEXTM_V3 {
            return Err(HextmError::UnsupportedVersion(version));
        }
        let words = read_u32_le(data, 8) as usize;
        let bigrams = read_u32_le(data, 12) as usize;
        let blob_len = read_u32_le(data, 16) as usize;
        let letters = read_u32_le(data, 20) as usize;

        let mut language = [0u8; 4];
        let mut lang_len = 0usize;
        for &b in &data[24..28] {
            if b != 0 {
                language[lang_len] = b;
                lang_len += 1;
            }
        }
        if core::str::from_utf8(&language[..lang_len]).is_err() {
            return Err(HextmError::InvalidAlphabet);
        }
        let alphabet = Alphabet::parse(data, 28, letters)?;

        let words_plus_one = words.checked_add(1).ok_or(HextmError::SizeMismatch)?;
        let word_index_bytes = words_plus_one
            .checked_mul(4)
            .ok_or(HextmError::SizeMismatch)?;
        let offsets_at = letters
            .checked_mul(8)
            .and_then(|n| 28usize.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let unigram_at = offsets_at
            .checked_add(word_index_bytes)
            .ok_or(HextmError::SizeMismatch)?;
        let rows_unaligned = unigram_at
            .checked_add(words)
            .ok_or(HextmError::SizeMismatch)?;
        let pair_rows_at = rows_unaligned
            .checked_add(3)
            .ok_or(HextmError::SizeMismatch)?
            & !3;
        let pair_words_at = pair_rows_at
            .checked_add(word_index_bytes)
            .ok_or(HextmError::SizeMismatch)?;
        let pair_costs_at = bigrams
            .checked_mul(4)
            .and_then(|n| pair_words_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let blob_at = pair_costs_at
            .checked_add(bigrams)
            .ok_or(HextmError::SizeMismatch)?;
        let total = blob_at
            .checked_add(blob_len)
            .ok_or(HextmError::SizeMismatch)?;
        if total != data.len() {
            return Err(HextmError::SizeMismatch);
        }

        Ok(Self {
            data,
            word_count: words,
            bigram_count: bigrams,
            language,
            lang_len,
            alphabet,
            offsets_at,
            unigram_at,
            pair_rows_at,
            pair_words_at,
            pair_costs_at,
            blob_at,
            blob_len,
        })
    }

    #[inline]
    pub fn word_count(&self) -> usize {
        self.word_count
    }

    #[inline]
    pub fn bigram_count(&self) -> usize {
        self.bigram_count
    }

    #[inline]
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn language(&self) -> &str {
        core::str::from_utf8(&self.language[..self.lang_len]).unwrap_or("")
    }

    #[inline]
    pub fn alphabet(&self) -> &Alphabet {
        &self.alphabet
    }

    #[inline]
    fn start(&self, i: usize) -> usize {
        read_u32_le(self.data, self.offsets_at + 4 * i) as usize
    }

    #[inline]
    pub fn word_codes(&self, word_id: u32) -> Option<&'a [u8]> {
        let i = word_id as usize;
        if i >= self.word_count {
            return None;
        }
        let s = self.start(i);
        let e = self.start(i + 1);
        if s > e || e > self.blob_len {
            return None;
        }
        Some(&self.data[self.blob_at + s..self.blob_at + e])
    }

    #[inline]
    pub fn code_at(&self, word_id: u32, depth: usize) -> i32 {
        match self.word_codes(word_id) {
            Some(codes) if depth < codes.len() => i32::from(codes[depth]),
            _ => -1,
        }
    }

    pub fn narrow(&self, lo: u32, hi: u32, depth: usize, target_code: u8) -> (u32, u32) {
        let target = i32::from(target_code);
        let (mut a, mut b) = (lo, hi);
        while a < b {
            let mid = a + (b - a) / 2;
            if self.code_at(mid, depth) < target {
                a = mid + 1;
            } else {
                b = mid;
            }
        }
        let (mut c, mut d) = (a, hi);
        while c < d {
            let mid = c + (d - c) / 2;
            if self.code_at(mid, depth) <= target {
                c = mid + 1;
            } else {
                d = mid;
            }
        }
        (a, c)
    }

    pub fn word_id_by_codes(&self, codes: &[u8]) -> Option<u32> {
        if codes.is_empty() {
            return None;
        }
        let mut lo = 0u32;
        let mut hi = self.word_count as u32;
        for (depth, &b) in codes.iter().enumerate() {
            (lo, hi) = self.narrow(lo, hi, depth, b);
            if lo >= hi {
                return None;
            }
        }
        (self.word_codes(lo)?.len() == codes.len()).then_some(lo)
    }

    pub fn word_id(&self, word: &str) -> Option<u32> {
        let mut buf = [0u8; MAX_WORD_CODES];
        let n = self.alphabet.encode_str(word, &mut buf)?;
        self.word_id_by_codes(&buf[..n])
    }

    pub fn decode_word(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize> {
        let codes = self.word_codes(word_id)?;
        self.alphabet.decode_codes(codes, out_utf8)
    }

    #[cfg(feature = "std")]
    pub fn word_string(&self, word_id: u32) -> Option<std::string::String> {
        let mut buf = [0u8; 512];
        let n = self.decode_word(word_id, &mut buf)?;
        core::str::from_utf8(&buf[..n])
            .ok()
            .map(std::string::String::from)
    }

    #[inline]
    pub fn unigram_cost_q3(&self, word_id: u32) -> Option<u8> {
        let i = word_id as usize;
        (i < self.word_count).then(|| self.data[self.unigram_at + i])
    }

    #[inline]
    pub fn unigram_cost(&self, word_id: u32) -> Option<f32> {
        self.unigram_cost_q3(word_id).map(|q| f32::from(q) * 0.125)
    }

    pub fn bigram_cost_q3(&self, prev_id: u32, word_id: u32) -> Option<u8> {
        let a = prev_id as usize;
        if a >= self.word_count || (word_id as usize) >= self.word_count {
            return None;
        }
        let mut lo = read_u32_le(self.data, self.pair_rows_at + 4 * a) as usize;
        let end = read_u32_le(self.data, self.pair_rows_at + 4 * (a + 1)) as usize;
        if lo > end || end > self.bigram_count {
            return None;
        }
        let mut hi = end;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let cand = read_u32_le(self.data, self.pair_words_at + 4 * mid);
            if cand < word_id {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        (lo < end && read_u32_le(self.data, self.pair_words_at + 4 * lo) == word_id)
            .then(|| self.data[self.pair_costs_at + lo])
    }

    #[inline]
    pub fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32> {
        self.bigram_cost_q3(prev_id, word_id)
            .map(|q| f32::from(q) * 0.125)
    }

    /// `.hextm` v3 stupid backoff cost `min(pair, 0.92 + unigram)`.
    #[inline]
    pub fn stupid_backoff_cost(&self, prev_id: Option<u32>, word_id: u32) -> Option<f32> {
        let backoff = 0.92 + self.unigram_cost(word_id)?;
        if let Some(p) = prev_id
            && let Some(pair) = self.bigram_cost(p, word_id)
        {
            return Some(pair.min(backoff));
        }
        Some(backoff)
    }

    /// Top `out_ids.len()` next-word follower IDs ranked by `(pair_cost_q3 * 256 + unigram_q3)`.
    pub fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize {
        if out_ids.is_empty() || (prev_id as usize) >= self.word_count {
            return 0;
        }
        let a = prev_id as usize;
        let start = read_u32_le(self.data, self.pair_rows_at + 4 * a) as usize;
        let end = read_u32_le(self.data, self.pair_rows_at + 4 * (a + 1)) as usize;
        if start > end || end > self.bigram_count {
            return 0;
        }
        let cap = out_ids.len().min(16);
        let mut best_ranks = [u32::MAX; 16];
        let mut count = 0usize;
        for i in start..end {
            let b = read_u32_le(self.data, self.pair_words_at + 4 * i);
            if (b as usize) >= self.word_count {
                continue;
            }
            let cost = u32::from(self.data[self.pair_costs_at + i]);
            let uni = u32::from(self.data[self.unigram_at + b as usize]);
            let rank = cost * 256 + uni;
            if count == cap && rank >= best_ranks[count - 1] {
                continue;
            }
            let mut pos = count;
            while pos > 0 && rank < best_ranks[pos - 1] {
                pos -= 1;
            }
            if count < cap {
                count += 1;
            }
            let mut shift = count - 1;
            while shift > pos {
                best_ranks[shift] = best_ranks[shift - 1];
                out_ids[shift] = out_ids[shift - 1];
                shift -= 1;
            }
            best_ranks[pos] = rank;
            out_ids[pos] = b;
        }
        count
    }
}
