use super::{
    HEXTM_MAGIC, HEXTM_V4, HextmError, MAX_WORD_CODES, SENTENCE_START_TOKEN, V4_HEADER_BYTES,
    fnv1a64, pack_trigram_key,
};
use std::collections::BTreeMap;
use std::string::String;
use std::vec::Vec;

struct WordSpec {
    text: String,
    rank_weight: u64,
    unigram_q3: u8,
    alpha_q3: u8,
}

/// Builder & binary writer for `.hextm` v4 (supports both direct quantized tables and
/// Chen & Goodman 1999 Interpolated Modified Kneser-Ney count estimation).
pub struct HextmV4Builder {
    language: String,
    letters: Vec<(char, char)>,
    words: BTreeMap<String, WordSpec>,
    bos_alpha_q3: u8,
    bigrams: BTreeMap<(String, String), u8>,
    trigrams: BTreeMap<(String, String, String), u8>,
    joins: BTreeMap<(String, String), u8>,
}

impl HextmV4Builder {
    pub fn new(language: &str, alphabet_chars: &str) -> Self {
        let letters: Vec<(char, char)> = alphabet_chars.chars().map(|c| (c, c)).collect();
        Self {
            language: String::from(language),
            letters,
            words: BTreeMap::new(),
            bos_alpha_q3: 0,
            bigrams: BTreeMap::new(),
            trigrams: BTreeMap::new(),
            joins: BTreeMap::new(),
        }
    }

    pub fn set_base_char(&mut self, ch: char, base: char) {
        for entry in &mut self.letters {
            if entry.0 == ch {
                entry.1 = base;
            }
        }
    }

    pub fn set_sentence_start_backoff_q3(&mut self, alpha_q3: u8) {
        self.bos_alpha_q3 = alpha_q3;
    }

    pub fn add_word(&mut self, word: &str, rank_weight: u64, unigram_q3: u8, alpha_q3: u8) {
        if word == SENTENCE_START_TOKEN {
            self.bos_alpha_q3 = alpha_q3;
            return;
        }
        self.words.insert(
            String::from(word),
            WordSpec {
                text: String::from(word),
                rank_weight,
                unigram_q3,
                alpha_q3,
            },
        );
    }

    pub fn add_bigram_q3(&mut self, w1: &str, w2: &str, cost_q3: u8) {
        self.bigrams
            .insert((String::from(w1), String::from(w2)), cost_q3);
    }

    pub fn add_trigram_q3(&mut self, w1: &str, w2: &str, w3: &str, cost_q3: u8) {
        self.trigrams.insert(
            (String::from(w1), String::from(w2), String::from(w3)),
            cost_q3,
        );
    }

    pub fn add_missed_space_join_q3(&mut self, w1: &str, w2: &str, cost_q3: u8) {
        self.joins
            .insert((String::from(w1), String::from(w2)), cost_q3);
    }

    /// Estimate Interpolated Modified Kneser-Ney continuation unigram costs, per-word backoff
    /// penalties `α(u)`, and bigram costs from raw pair counts (Stanley F. Chen and Joshua
    /// Goodman, "An empirical study of smoothing techniques for language modeling," *Computer
    /// Speech & Language*, 13(4):359–394, 1999).
    pub fn fit_mkn_from_counts(
        &mut self,
        unigram_counts: &[(&str, u64)],
        bigram_counts: &[(&str, &str, u64)],
    ) {
        let mut uni_map: BTreeMap<String, u64> = BTreeMap::new();
        for &(w, c) in unigram_counts {
            if w != SENTENCE_START_TOKEN && c > 0 {
                *uni_map.entry(String::from(w)).or_insert(0) += c;
            }
        }
        let mut bi_map: BTreeMap<(String, String), u64> = BTreeMap::new();
        for &(u, w, c) in bigram_counts {
            if c > 0 && w != SENTENCE_START_TOKEN {
                *bi_map
                    .entry((String::from(u), String::from(w)))
                    .or_insert(0) += c;
                if u != SENTENCE_START_TOKEN {
                    uni_map.entry(String::from(u)).or_insert(c);
                }
                uni_map.entry(String::from(w)).or_insert(c);
            }
        }

        let (mut n1, mut n2, mut n3, mut n4) = (0f64, 0f64, 0f64, 0f64);
        let mut left_contexts: BTreeMap<String, usize> = BTreeMap::new();
        let mut out_stats: BTreeMap<String, (u64, usize, usize, usize)> = BTreeMap::new();

        for ((u, w), &c) in &bi_map {
            match c {
                1 => n1 += 1.0,
                2 => n2 += 1.0,
                3 => n3 += 1.0,
                4 => n4 += 1.0,
                _ => {}
            }
            *left_contexts.entry(w.clone()).or_insert(0) += 1;
            let st = out_stats.entry(u.clone()).or_insert((0, 0, 0, 0));
            st.0 += c;
            if c == 1 {
                st.1 += 1;
            } else if c == 2 {
                st.2 += 1;
            } else {
                st.3 += 1;
            }
        }

        let y = if n1 + 2.0 * n2 > 0.0 {
            n1 / (n1 + 2.0 * n2)
        } else {
            0.5
        };
        let d1 = if n1 > 0.0 && n2 > 0.0 {
            (1.0 - 2.0 * y * (n2 / n1)).clamp(0.10, 0.90)
        } else {
            0.55
        };
        let d2 = if n2 > 0.0 && n3 > 0.0 {
            (2.0 - 3.0 * y * (n3 / n2)).clamp(0.20, 1.85)
        } else {
            1.00
        };
        let d3p = if n3 > 0.0 && n4 > 0.0 {
            (3.0 - 4.0 * y * (n4 / n3)).clamp(0.30, 2.85)
        } else {
            1.35
        };

        let mut cont_weights: BTreeMap<String, f64> = BTreeMap::new();
        let mut total_cont = 0.0f64;
        for w in uni_map.keys() {
            let lc = *left_contexts.get(w).unwrap_or(&0) as f64 + 0.1;
            cont_weights.insert(w.clone(), lc);
            total_cont += lc;
        }
        total_cont = total_cont.max(1.0);

        let gamma_for = |u: &str| -> f64 {
            let Some(&(total_c, c1, c2, c3p)) = out_stats.get(u) else {
                return 1.0;
            };
            if total_c == 0 {
                return 1.0;
            }
            let disc = d1 * (c1 as f64) + d2 * (c2 as f64) + d3p * (c3p as f64);
            (disc / (total_c as f64)).clamp(1e-6, 1.0)
        };

        self.bos_alpha_q3 = quantize_q3(-gamma_for(SENTENCE_START_TOKEN).ln());
        for (w, &raw_u) in &uni_map {
            let p_cont = cont_weights[w] / total_cont;
            let uni_q3 = quantize_q3(-p_cont.ln());
            let alpha_q3 = quantize_q3(-gamma_for(w).ln());
            self.add_word(w, raw_u, uni_q3, alpha_q3);
        }

        for ((u, w), &c) in &bi_map {
            let total_c = out_stats[u].0 as f64;
            let d = if c == 1 {
                d1
            } else if c == 2 {
                d2
            } else {
                d3p
            };
            let p_cont = cont_weights[w] / total_cont;
            let gamma = gamma_for(u);
            let p_mkn = ((c as f64 - d).max(0.0) / total_c) + gamma * p_cont;
            self.add_bigram_q3(u, w, quantize_q3(-p_mkn.ln()));
        }
    }

    pub fn build(&self) -> Result<Vec<u8>, HextmError> {
        if self.letters.is_empty() || self.letters.len() >= 255 {
            return Err(HextmError::InvalidAlphabet);
        }
        let mut sorted_letters = self.letters.clone();
        sorted_letters.sort_by_key(|&(c, _)| u32::from(c));
        sorted_letters.dedup_by_key(|&mut (c, _)| c);

        let mut char_to_code: BTreeMap<char, u8> = BTreeMap::new();
        for (i, &(c, _)) in sorted_letters.iter().enumerate() {
            char_to_code.insert(c, (i + 1) as u8);
        }

        let encode_word = |s: &str| -> Result<Vec<u8>, HextmError> {
            let mut codes = Vec::with_capacity(s.len());
            for ch in s.chars() {
                let &c = char_to_code.get(&ch).ok_or(HextmError::InvalidWord)?;
                codes.push(c);
            }
            if codes.is_empty() || codes.len() > MAX_WORD_CODES {
                return Err(HextmError::InvalidWord);
            }
            Ok(codes)
        };

        let mut ranked: Vec<(&WordSpec, Vec<u8>)> = Vec::with_capacity(self.words.len());
        for spec in self.words.values() {
            ranked.push((spec, encode_word(&spec.text)?));
        }
        ranked.sort_by(|a, b| {
            b.0.rank_weight
                .cmp(&a.0.rank_weight)
                .then_with(|| a.1.cmp(&b.1))
        });

        let t0_cap = ranked.len().min(19_999);
        let t1_cap = ranked.len().min(65_535);
        ranked[..t0_cap].sort_by(|a, b| a.1.cmp(&b.1));
        ranked[t0_cap..t1_cap].sort_by(|a, b| a.1.cmp(&b.1));
        ranked[t1_cap..].sort_by(|a, b| a.1.cmp(&b.1));

        let word_count = 1 + ranked.len();
        let tier1_end = (1 + t0_cap) as u32;
        let tier2_end = (1 + t1_cap) as u32;

        let mut id_map: BTreeMap<String, u32> = BTreeMap::new();
        id_map.insert(String::from(SENTENCE_START_TOKEN), 0);
        let mut all_codes: Vec<Vec<u8>> = Vec::with_capacity(word_count);
        let mut unigram_vec: Vec<u8> = Vec::with_capacity(word_count);
        let mut backoff_vec: Vec<u8> = Vec::with_capacity(word_count);

        all_codes.push(Vec::new());
        unigram_vec.push(255);
        backoff_vec.push(self.bos_alpha_q3);

        for (idx, (spec, codes)) in ranked.into_iter().enumerate() {
            let wid = (idx + 1) as u32;
            id_map.insert(spec.text.clone(), wid);
            all_codes.push(codes);
            unigram_vec.push(spec.unigram_q3);
            backoff_vec.push(spec.alpha_q3);
        }

        let num_blocks = word_count.div_ceil(4);
        let mut block_offsets: Vec<u32> = Vec::with_capacity(num_blocks + 1);
        let mut lex_blob: Vec<u8> = Vec::new();
        for b in 0..num_blocks {
            block_offsets.push(lex_blob.len() as u32);
            let start = b * 4;
            let end = (start + 4).min(word_count);
            let first = &all_codes[start];
            lex_blob.push(first.len() as u8);
            lex_blob.extend_from_slice(first);
            for w in (start + 1)..end {
                let prev = &all_codes[w - 1];
                let cur = &all_codes[w];
                let prefix = prev
                    .iter()
                    .zip(cur.iter())
                    .take_while(|&(x, y)| x == y)
                    .count();
                let suffix = &cur[prefix..];
                lex_blob.push(prefix as u8);
                lex_blob.push(suffix.len() as u8);
                lex_blob.extend_from_slice(suffix);
            }
        }
        block_offsets.push(lex_blob.len() as u32);

        let mut rows: Vec<Vec<(u32, u8)>> = (0..word_count).map(|_| Vec::new()).collect();
        for ((s1, s2), &cost) in &self.bigrams {
            let &u = id_map.get(s1).ok_or(HextmError::InvalidWord)?;
            let &w = id_map.get(s2).ok_or(HextmError::InvalidWord)?;
            rows[u as usize].push((w, cost));
        }
        let mut pair_rows: Vec<u32> = Vec::with_capacity(word_count + 1);
        let mut pair_words: Vec<u32> = Vec::new();
        let mut pair_costs: Vec<u8> = Vec::new();
        for row in &mut rows {
            row.sort_by_key(|&(w, _)| w);
            pair_rows.push(pair_words.len() as u32);
            for &(w, c) in row.iter() {
                pair_words.push(w);
                pair_costs.push(c);
            }
        }
        pair_rows.push(pair_words.len() as u32);

        let mut tri_recs: Vec<(u16, u16, u16, u8)> = Vec::with_capacity(self.trigrams.len());
        for ((s1, s2, s3), &cost) in &self.trigrams {
            let &w1 = id_map.get(s1).ok_or(HextmError::InvalidWord)?;
            let &w2 = id_map.get(s2).ok_or(HextmError::InvalidWord)?;
            let &w3 = id_map.get(s3).ok_or(HextmError::InvalidWord)?;
            if let (Ok(a), Ok(b), Ok(c)) = (u16::try_from(w1), u16::try_from(w2), u16::try_from(w3))
            {
                tri_recs.push((a, b, c, cost));
            }
        }
        tri_recs.sort_by_key(|&(a, b, c, _)| pack_trigram_key(a, b, c));

        let mut join_recs: Vec<(u64, u32, u32, u8)> = Vec::with_capacity(self.joins.len());
        for ((s1, s2), &cost) in &self.joins {
            let &w1 = id_map.get(s1).ok_or(HextmError::InvalidWord)?;
            let &w2 = id_map.get(s2).ok_or(HextmError::InvalidWord)?;
            let mut joined = all_codes[w1 as usize].clone();
            joined.extend_from_slice(&all_codes[w2 as usize]);
            join_recs.push((fnv1a64(&joined), w1, w2, cost));
        }
        join_recs.sort_by_key(|&(h, w1, w2, _)| (h, w1, w2));

        let mut out = Vec::new();
        out.extend_from_slice(&HEXTM_MAGIC.to_le_bytes());
        out.extend_from_slice(&HEXTM_V4.to_le_bytes());
        out.extend_from_slice(&(word_count as u32).to_le_bytes());
        out.extend_from_slice(&(pair_words.len() as u32).to_le_bytes());
        out.extend_from_slice(&(tri_recs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(join_recs.len() as u32).to_le_bytes());
        out.extend_from_slice(&(lex_blob.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&tier1_end.to_le_bytes());
        out.extend_from_slice(&tier2_end.to_le_bytes());
        out.extend_from_slice(&(sorted_letters.len() as u32).to_le_bytes());
        let mut lang_bytes = [0u8; 4];
        for (i, b) in self.language.as_bytes().iter().take(4).enumerate() {
            lang_bytes[i] = *b;
        }
        out.extend_from_slice(&lang_bytes);
        out.extend_from_slice(&[0u8; 16]);
        debug_assert_eq!(out.len(), V4_HEADER_BYTES);

        for (i, &(ch, base_ch)) in sorted_letters.iter().enumerate() {
            let code = (i + 1) as u8;
            let base_code = *char_to_code.get(&base_ch).unwrap_or(&code);
            out.extend_from_slice(&u32::from(ch).to_le_bytes());
            out.push(code);
            out.push(base_code);
            out.extend_from_slice(&0u16.to_le_bytes());
        }

        for &off in &block_offsets {
            push_u24_le(&mut out, off);
        }
        out.extend_from_slice(&lex_blob);
        out.extend_from_slice(&unigram_vec);
        out.extend_from_slice(&backoff_vec);
        for &r in &pair_rows {
            push_u24_le(&mut out, r);
        }
        for &w in &pair_words {
            push_u24_le(&mut out, w);
        }
        out.extend_from_slice(&pair_costs);
        for &(w1, w2, w3, cost) in &tri_recs {
            out.extend_from_slice(&w1.to_le_bytes());
            out.extend_from_slice(&w2.to_le_bytes());
            out.extend_from_slice(&w3.to_le_bytes());
            out.push(cost);
        }
        for &(hash, w1, w2, cost) in &join_recs {
            out.extend_from_slice(&hash.to_le_bytes());
            push_u24_le(&mut out, w1);
            push_u24_le(&mut out, w2);
            out.push(cost);
        }

        Ok(out)
    }
}

#[inline]
fn push_u24_le(out: &mut Vec<u8>, v: u32) {
    out.push((v & 0xFF) as u8);
    out.push(((v >> 8) & 0xFF) as u8);
    out.push(((v >> 16) & 0xFF) as u8);
}

#[inline]
fn quantize_q3(nats: f64) -> u8 {
    if !nats.is_finite() || nats <= 0.0 {
        0
    } else {
        (nats * 8.0).round().clamp(0.0, 255.0) as u8
    }
}
