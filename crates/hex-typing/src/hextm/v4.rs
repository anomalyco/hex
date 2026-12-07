use super::{
    Alphabet, HEXTM_MAGIC, HEXTM_V4, HextmError, MAX_WORD_CODES, MissedSpaceJoin,
    SENTENCE_START_TOKEN, V4_HEADER_BYTES, V4_JOIN_RECORD_BYTES, V4_TRIGRAM_RECORD_BYTES, fnv1a64,
    pack_trigram_key, read_u16_le, read_u24_le, read_u32_le, read_u64_le,
};

/// Zero-copy `.hextm` v4 reader:
/// - Front-coded 4-word lexicon blocks (`u24` offsets) across frequency-tiered sorted ranges
///   (`0 = <s>`, `[1..tier1_end)` top-20k `.hxnm`-aligned, `[tier1_end..tier2_end)` top-65k `u16`)
/// - Per-word Modified Kneser-Ney backoff `α(u)` (`u8`, eighths-of-nat; Stanley F. Chen and
///   Joshua Goodman, "An empirical study of smoothing techniques for language modeling,"
///   *Computer Speech & Language*, 13(4):359–394, 1999)
/// - `u24` CSR bigram tables
/// - Packed `(u16 w1, u16 w2, u16 w3, u8 cost_q3)` sorted trigram table
/// - Packed `(u64 hash, u24 w1, u24 w2, u8 cost_q3)` missed-space join table
pub struct HextmV4<'a> {
    data: &'a [u8],
    word_count: usize,
    bigram_count: usize,
    trigram_count: usize,
    join_count: usize,
    sentence_start_id: u32,
    tier1_end: u32,
    tier2_end: u32,
    language: [u8; 4],
    lang_len: usize,
    alphabet: Alphabet,
    block_offsets_at: usize,
    lex_blob_at: usize,
    lex_blob_len: usize,
    unigram_at: usize,
    backoff_at: usize,
    pair_rows_at: usize,
    pair_words_at: usize,
    pair_costs_at: usize,
    trigrams_at: usize,
    joins_at: usize,
}

impl<'a> HextmV4<'a> {
    pub fn open(data: &'a [u8]) -> Result<Self, HextmError> {
        if data.len() < V4_HEADER_BYTES {
            return Err(HextmError::TooShort);
        }
        if read_u32_le(data, 0) != HEXTM_MAGIC {
            return Err(HextmError::BadMagic);
        }
        let version = read_u32_le(data, 4);
        if version != HEXTM_V4 {
            return Err(HextmError::UnsupportedVersion(version));
        }
        let words = read_u32_le(data, 8) as usize;
        let bigrams = read_u32_le(data, 12) as usize;
        let trigrams = read_u32_le(data, 16) as usize;
        let joins = read_u32_le(data, 20) as usize;
        let lex_blob_len = read_u32_le(data, 24) as usize;
        let sentence_start_id = read_u32_le(data, 28);
        let tier1_end = read_u32_le(data, 32);
        let tier2_end = read_u32_le(data, 36);
        let letters = read_u32_le(data, 40) as usize;

        if words == 0 || words > 0x00FF_FFFF || bigrams > 0x00FF_FFFF {
            return Err(HextmError::SizeMismatch);
        }
        if (sentence_start_id as usize) >= words
            || tier1_end > tier2_end
            || (tier2_end as usize) > words
        {
            return Err(HextmError::CorruptOffsets);
        }

        let mut language = [0u8; 4];
        let mut lang_len = 0usize;
        for &b in &data[44..48] {
            if b != 0 {
                language[lang_len] = b;
                lang_len += 1;
            }
        }
        if core::str::from_utf8(&language[..lang_len]).is_err() {
            return Err(HextmError::InvalidAlphabet);
        }
        let alphabet = Alphabet::parse(data, V4_HEADER_BYTES, letters)?;

        let num_blocks = words.div_ceil(4);
        let block_offsets_at = letters
            .checked_mul(8)
            .and_then(|n| V4_HEADER_BYTES.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let lex_blob_at = num_blocks
            .checked_add(1)
            .and_then(|n| n.checked_mul(3))
            .and_then(|n| block_offsets_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let unigram_at = lex_blob_at
            .checked_add(lex_blob_len)
            .ok_or(HextmError::SizeMismatch)?;
        let backoff_at = unigram_at
            .checked_add(words)
            .ok_or(HextmError::SizeMismatch)?;
        let pair_rows_at = backoff_at
            .checked_add(words)
            .ok_or(HextmError::SizeMismatch)?;
        let pair_words_at = words
            .checked_add(1)
            .and_then(|n| n.checked_mul(3))
            .and_then(|n| pair_rows_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let pair_costs_at = bigrams
            .checked_mul(3)
            .and_then(|n| pair_words_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let trigrams_at = pair_costs_at
            .checked_add(bigrams)
            .ok_or(HextmError::SizeMismatch)?;
        let joins_at = trigrams
            .checked_mul(V4_TRIGRAM_RECORD_BYTES)
            .and_then(|n| trigrams_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        let total = joins
            .checked_mul(V4_JOIN_RECORD_BYTES)
            .and_then(|n| joins_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        if total != data.len() {
            return Err(HextmError::SizeMismatch);
        }
        let last_block_off = num_blocks
            .checked_mul(3)
            .and_then(|n| block_offsets_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        if read_u24_le(data, last_block_off) as usize != lex_blob_len {
            return Err(HextmError::CorruptOffsets);
        }
        let last_row_off = words
            .checked_mul(3)
            .and_then(|n| pair_rows_at.checked_add(n))
            .ok_or(HextmError::SizeMismatch)?;
        if read_u24_le(data, last_row_off) as usize != bigrams {
            return Err(HextmError::CorruptOffsets);
        }

        Ok(Self {
            data,
            word_count: words,
            bigram_count: bigrams,
            trigram_count: trigrams,
            join_count: joins,
            sentence_start_id,
            tier1_end,
            tier2_end,
            language,
            lang_len,
            alphabet,
            block_offsets_at,
            lex_blob_at,
            lex_blob_len,
            unigram_at,
            backoff_at,
            pair_rows_at,
            pair_words_at,
            pair_costs_at,
            trigrams_at,
            joins_at,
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
    pub fn trigram_count(&self) -> usize {
        self.trigram_count
    }

    #[inline]
    pub fn join_count(&self) -> usize {
        self.join_count
    }

    #[inline]
    pub fn sentence_start_id(&self) -> u32 {
        self.sentence_start_id
    }

    #[inline]
    pub fn language(&self) -> &str {
        core::str::from_utf8(&self.language[..self.lang_len]).unwrap_or("")
    }

    #[inline]
    pub fn alphabet(&self) -> &Alphabet {
        &self.alphabet
    }

    /// Reconstruct `word_id`'s letter codes from its front-coded 4-word lexicon block (`0 B` heap).
    pub fn word_codes(&self, word_id: u32, out: &mut [u8; MAX_WORD_CODES]) -> Option<usize> {
        let idx = word_id as usize;
        if idx >= self.word_count {
            return None;
        }
        let block = idx / 4;
        let slot = idx % 4;
        let b_start = read_u24_le(self.data, self.block_offsets_at + 3 * block) as usize;
        let b_end = read_u24_le(self.data, self.block_offsets_at + 3 * (block + 1)) as usize;
        if b_start > b_end || b_end > self.lex_blob_len {
            return None;
        }
        let blob = &self.data[self.lex_blob_at + b_start..self.lex_blob_at + b_end];
        if blob.is_empty() {
            return None;
        }
        let len0 = usize::from(blob[0]);
        if len0 > MAX_WORD_CODES || 1 + len0 > blob.len() {
            return None;
        }
        out[..len0].copy_from_slice(&blob[1..1 + len0]);
        let mut cur_len = len0;
        let mut pos = 1 + len0;
        for _ in 0..slot {
            if pos + 2 > blob.len() {
                return None;
            }
            let prefix_len = usize::from(blob[pos]);
            let suffix_len = usize::from(blob[pos + 1]);
            pos += 2;
            if prefix_len > cur_len
                || prefix_len + suffix_len > MAX_WORD_CODES
                || pos + suffix_len > blob.len()
            {
                return None;
            }
            out[prefix_len..prefix_len + suffix_len].copy_from_slice(&blob[pos..pos + suffix_len]);
            cur_len = prefix_len + suffix_len;
            pos += suffix_len;
        }
        Some(cur_len)
    }

    pub fn decode_word(&self, word_id: u32, out_utf8: &mut [u8]) -> Option<usize> {
        if word_id == self.sentence_start_id {
            let bytes = SENTENCE_START_TOKEN.as_bytes();
            if out_utf8.len() < bytes.len() {
                return None;
            }
            out_utf8[..bytes.len()].copy_from_slice(bytes);
            return Some(bytes.len());
        }
        let mut codes = [0u8; MAX_WORD_CODES];
        let n = self.word_codes(word_id, &mut codes)?;
        self.alphabet.decode_codes(&codes[..n], out_utf8)
    }

    #[cfg(feature = "std")]
    pub fn word_string(&self, word_id: u32) -> Option<std::string::String> {
        let mut buf = [0u8; 512];
        let n = self.decode_word(word_id, &mut buf)?;
        core::str::from_utf8(&buf[..n])
            .ok()
            .map(std::string::String::from)
    }

    fn search_tier(&self, tier_lo: u32, tier_hi: u32, target: &[u8]) -> Option<u32> {
        if tier_lo >= tier_hi {
            return None;
        }
        let mut lo = tier_lo;
        let mut hi = tier_hi;
        let mut buf = [0u8; MAX_WORD_CODES];
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let n = self.word_codes(mid, &mut buf)?;
            match buf[..n].cmp(target) {
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Equal => return Some(mid),
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    pub fn word_id_by_codes(&self, codes: &[u8]) -> Option<u32> {
        if codes.is_empty() {
            return Some(self.sentence_start_id);
        }
        let start = u32::from(self.sentence_start_id == 0);
        self.search_tier(start, self.tier1_end, codes)
            .or_else(|| self.search_tier(self.tier1_end, self.tier2_end, codes))
            .or_else(|| self.search_tier(self.tier2_end, self.word_count as u32, codes))
    }

    pub fn word_id(&self, word: &str) -> Option<u32> {
        if word == SENTENCE_START_TOKEN {
            return Some(self.sentence_start_id);
        }
        let mut codes = [0u8; MAX_WORD_CODES];
        let n = self.alphabet.encode_str(word, &mut codes)?;
        if n == 0 {
            return None;
        }
        self.word_id_by_codes(&codes[..n])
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

    #[inline]
    pub fn backoff_alpha_q3(&self, context_word_id: u32) -> Option<u8> {
        let i = context_word_id as usize;
        (i < self.word_count).then(|| self.data[self.backoff_at + i])
    }

    #[inline]
    pub fn backoff_alpha(&self, context_word_id: u32) -> Option<f32> {
        self.backoff_alpha_q3(context_word_id)
            .map(|q| f32::from(q) * 0.125)
    }

    /// Look up observed MKN bigram cost `-ln P_MKN(word_id | prev_id)` in eighths-of-nat (`u24` CSR).
    pub fn bigram_cost_q3(&self, prev_id: u32, word_id: u32) -> Option<u8> {
        let a = prev_id as usize;
        if a >= self.word_count || (word_id as usize) >= self.word_count {
            return None;
        }
        let mut lo = read_u24_le(self.data, self.pair_rows_at + 3 * a) as usize;
        let end = read_u24_le(self.data, self.pair_rows_at + 3 * (a + 1)) as usize;
        if lo > end || end > self.bigram_count {
            return None;
        }
        let mut hi = end;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let cand = read_u24_le(self.data, self.pair_words_at + 3 * mid);
            if cand < word_id {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        (lo < end && read_u24_le(self.data, self.pair_words_at + 3 * lo) == word_id)
            .then(|| self.data[self.pair_costs_at + lo])
    }

    #[inline]
    pub fn bigram_cost(&self, prev_id: u32, word_id: u32) -> Option<f32> {
        self.bigram_cost_q3(prev_id, word_id)
            .map(|q| f32::from(q) * 0.125)
    }

    /// Exact Modified Kneser-Ney bigram cost `-ln P_MKN(word_id | prev_id)`:
    /// returns the observed interpolated MKN cost when `(prev_id, word_id)` is in CSR, or
    /// `backoff_alpha(prev_id) + unigram_cost(word_id)` when backing off.
    #[inline]
    pub fn mkn_bigram_cost(&self, prev_id: Option<u32>, word_id: u32) -> Option<f32> {
        let uni = self.unigram_cost(word_id)?;
        let Some(u) = prev_id else {
            return Some(uni);
        };
        if let Some(obs) = self.bigram_cost(u, word_id) {
            return Some(obs);
        }
        let alpha = self.backoff_alpha(u)?;
        Some(alpha + uni)
    }

    /// Binary search packed 7-byte `(u16 w1, u16 w2, u16 w3, u8 cost_q3)` trigram table.
    pub fn trigram_cost_q3(&self, w1: u16, w2: u16, w3: u16) -> Option<u8> {
        let key = pack_trigram_key(w1, w2, w3);
        let mut lo = 0usize;
        let mut hi = self.trigram_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = self.trigrams_at + mid * V4_TRIGRAM_RECORD_BYTES;
            let cand = pack_trigram_key(
                read_u16_le(self.data, off),
                read_u16_le(self.data, off + 2),
                read_u16_le(self.data, off + 4),
            );
            match cand.cmp(&key) {
                core::cmp::Ordering::Less => lo = mid + 1,
                core::cmp::Ordering::Equal => return Some(self.data[off + 6]),
                core::cmp::Ordering::Greater => hi = mid,
            }
        }
        None
    }

    #[inline]
    pub fn trigram_cost(&self, w1: u32, w2: u32, w3: u32) -> Option<f32> {
        let a = u16::try_from(w1).ok()?;
        let b = u16::try_from(w2).ok()?;
        let c = u16::try_from(w3).ok()?;
        self.trigram_cost_q3(a, b, c).map(|q| f32::from(q) * 0.125)
    }

    /// Full `.hextm` v4 n-gram cost: conversational trigram when `(w1, w2, w3)` hits,
    /// otherwise MKN bigram/backoff `mkn_bigram_cost(w2, w3)`.
    #[inline]
    pub fn lm_cost(&self, w1: Option<u32>, w2: Option<u32>, w3: u32) -> Option<f32> {
        if let (Some(a), Some(b)) = (w1, w2)
            && let Some(tri) = self.trigram_cost(a, b, w3)
        {
            return Some(tri);
        }
        self.mkn_bigram_cost(w2, w3)
    }

    /// Look up an empirical missed-space split (`"inthe" -> ("in", "the")`, `"alot" -> ("a", "lot")`)
    /// by binary searching the sorted 64-bit hash table and verifying exact letter-code equality.
    pub fn lookup_missed_space_codes(&self, joined_codes: &[u8]) -> Option<MissedSpaceJoin> {
        if joined_codes.len() < 2 || self.join_count == 0 {
            return None;
        }
        let target_hash = fnv1a64(joined_codes);
        let mut lo = 0usize;
        let mut hi = self.join_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = self.joins_at + mid * V4_JOIN_RECORD_BYTES;
            if read_u64_le(self.data, off) < target_hash {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut best: Option<MissedSpaceJoin> = None;
        let mut codes1 = [0u8; MAX_WORD_CODES];
        let mut codes2 = [0u8; MAX_WORD_CODES];
        let mut idx = lo;
        while idx < self.join_count {
            let off = self.joins_at + idx * V4_JOIN_RECORD_BYTES;
            if read_u64_le(self.data, off) != target_hash {
                break;
            }
            let w1 = read_u24_le(self.data, off + 8);
            let w2 = read_u24_le(self.data, off + 11);
            let cost_q3 = self.data[off + 14];
            if let (Some(n1), Some(n2)) = (
                self.word_codes(w1, &mut codes1),
                self.word_codes(w2, &mut codes2),
            ) && n1 + n2 == joined_codes.len()
                && codes1[..n1] == joined_codes[..n1]
                && codes2[..n2] == joined_codes[n1..]
                && best.is_none_or(|b| cost_q3 < b.cost_q3)
            {
                best = Some(MissedSpaceJoin {
                    w1,
                    w2,
                    cost_q3,
                    cost_nats: f32::from(cost_q3) * 0.125,
                });
            }
            idx += 1;
        }
        best
    }

    pub fn lookup_missed_space_join(&self, joined: &str) -> Option<MissedSpaceJoin> {
        let mut codes = [0u8; MAX_WORD_CODES];
        let n = self.alphabet.encode_str(joined, &mut codes)?;
        self.lookup_missed_space_codes(&codes[..n])
    }

    /// Return up to 3 lexicographically sorted `(lo, hi)` word-ID tier intervals (excluding `<s>`).
    #[inline]
    pub fn sorted_tiers(&self) -> ([(u32, u32); 3], usize) {
        let start = u32::from(self.sentence_start_id == 0);
        let total = self.word_count as u32;
        let candidates = [
            (start, self.tier1_end),
            (self.tier1_end, self.tier2_end),
            (self.tier2_end, total),
        ];
        let mut out = [(0u32, 0u32); 3];
        let mut n = 0usize;
        for (lo, hi) in candidates {
            if lo < hi {
                out[n] = (lo, hi);
                n += 1;
            }
        }
        (out, n)
    }

    #[inline]
    pub fn word_code_len(&self, word_id: u32) -> Option<usize> {
        if word_id == self.sentence_start_id {
            return Some(0);
        }
        let mut codes = [0u8; MAX_WORD_CODES];
        self.word_codes(word_id, &mut codes)
    }

    #[inline]
    pub fn code_at(&self, word_id: u32, depth: usize) -> i32 {
        if word_id == self.sentence_start_id {
            return -1;
        }
        let mut codes = [0u8; MAX_WORD_CODES];
        match self.word_codes(word_id, &mut codes) {
            Some(len) if depth < len => i32::from(codes[depth]),
            _ => -1,
        }
    }

    /// Narrow a lexicographically sorted sub-range `[lo, hi)` within a single V4 tier at `depth`.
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

    /// Top `out_ids.len()` MKN bigram followers of `prev_id` ranked by `(pair_cost_q3 * 256 + unigram_q3)`.
    pub fn top_next_words(&self, prev_id: u32, out_ids: &mut [u32]) -> usize {
        if out_ids.is_empty() || (prev_id as usize) >= self.word_count {
            return 0;
        }
        let a = prev_id as usize;
        let start = read_u24_le(self.data, self.pair_rows_at + 3 * a) as usize;
        let end = read_u24_le(self.data, self.pair_rows_at + 3 * (a + 1)) as usize;
        if start > end || end > self.bigram_count {
            return 0;
        }
        let cap = out_ids.len().min(16);
        let mut best_ranks = [u32::MAX; 16];
        let mut count = 0usize;
        for i in start..end {
            let b = read_u24_le(self.data, self.pair_words_at + 3 * i);
            if b == self.sentence_start_id || (b as usize) >= self.word_count {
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

    /// Top `out_ids.len()` trigram followers `w3` of `(w1, w2)` by binary-searching the contiguous
    /// `(w1, w2, *)` slice in the packed 7-byte trigram table.
    pub fn top_trigram_next_words(&self, w1: u32, w2: u32, out_ids: &mut [u32]) -> usize {
        if out_ids.is_empty() || self.trigram_count == 0 {
            return 0;
        }
        let (Ok(a), Ok(b)) = (u16::try_from(w1), u16::try_from(w2)) else {
            return 0;
        };
        let lo_key = pack_trigram_key(a, b, 0);
        let hi_key = pack_trigram_key(a, b, u16::MAX);
        let mut lo = 0usize;
        let mut hi = self.trigram_count;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let off = self.trigrams_at + mid * V4_TRIGRAM_RECORD_BYTES;
            let cand = pack_trigram_key(
                read_u16_le(self.data, off),
                read_u16_le(self.data, off + 2),
                read_u16_le(self.data, off + 4),
            );
            if cand < lo_key {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let cap = out_ids.len().min(16);
        let mut best_ranks = [u32::MAX; 16];
        let mut count = 0usize;
        let mut idx = lo;
        while idx < self.trigram_count {
            let off = self.trigrams_at + idx * V4_TRIGRAM_RECORD_BYTES;
            let k = pack_trigram_key(
                read_u16_le(self.data, off),
                read_u16_le(self.data, off + 2),
                read_u16_le(self.data, off + 4),
            );
            if k > hi_key {
                break;
            }
            let w3 = u32::from(read_u16_le(self.data, off + 4));
            if w3 != self.sentence_start_id && (w3 as usize) < self.word_count {
                let cost = u32::from(self.data[off + 6]);
                let uni = u32::from(self.data[self.unigram_at + w3 as usize]);
                let rank = cost * 256 + uni;
                if !(count == cap && rank >= best_ranks[count - 1]) {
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
                    out_ids[pos] = w3;
                }
            }
            idx += 1;
        }
        count
    }
}
