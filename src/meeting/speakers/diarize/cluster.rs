//! Unlabeled session channel debiasing, in-meeting adaptive S-norm, and
//! constrained Agglomerative Hierarchical Clustering (AHC) with conservative
//! explained-split stopping and spectral eigengap cross-checking.
//!
//! Biometric privacy invariant: [`VoiceClusterProfile`] and [`ClusteredVoices`]
//! hold embeddings strictly in RAM, implement neither `Serialize` nor `Debug`,
//! and zeroize on drop.

use zeroize::Zeroize;

use super::super::campplus::Embedding;
use super::seeds::Seed;

/// Minimum purity-verified seeds required for a voice cluster to stand on its own.
pub(super) const MIN_CLUSTER_SEEDS: usize = 3;
/// Maximum voice clusters tracked in a single recording.
const MAX_CLUSTERS: usize = 12;

const IMPOSTOR_CEIL: f32 = 0.45;
const PRIOR_MEAN: f32 = 0.12;
const PRIOR_STD: f32 = 0.10;
const PRIOR_KAPPA: f32 = 4.0;
const MIN_COHORT_STD: f32 = 0.08;

#[derive(Clone)]
pub(super) struct VoiceClusterProfile {
    pub(super) first_seed_ms: u64,
    pub(super) seed_count: usize,
    pub(super) seed_speech_ms: u64,
    raw_centroid: Embedding,
    raw_sub_centroids: Vec<Embedding>,
    centroid: Embedding,
    sub_centroids: Vec<Embedding>,
    cohort_mean: f32,
    cohort_std: f32,
}

impl Drop for VoiceClusterProfile {
    fn drop(&mut self) {
        self.raw_sub_centroids.clear();
        self.sub_centroids.clear();
        self.cohort_mean.zeroize();
        self.cohort_std.zeroize();
        self.first_seed_ms.zeroize();
        self.seed_count.zeroize();
        self.seed_speech_ms.zeroize();
    }
}

#[derive(Clone, Copy)]
pub(super) struct ClusterMatch {
    pub(super) cluster_index: usize,
    pub(super) raw_cos: f32,
    pub(super) disc_cos: f32,
    pub(super) as_norm: f32,
}

#[derive(Clone, Default)]
pub(super) struct ClusteredVoices {
    pub(super) profiles: Vec<VoiceClusterProfile>,
    channel_axis: Option<(Embedding, f32)>,
}

impl Drop for ClusteredVoices {
    fn drop(&mut self) {
        self.profiles.clear();
        if let Some((_, ref mut gamma)) = self.channel_axis {
            gamma.zeroize();
        }
        self.channel_axis = None;
    }
}

impl ClusteredVoices {
    pub(super) fn raw_centroid_cosine(&self, a: usize, b: usize) -> f32 {
        match (self.profiles.get(a), self.profiles.get(b)) {
            (Some(pa), Some(pb)) => pa.raw_centroid.cosine(&pb.raw_centroid),
            _ => 0.0,
        }
    }

    pub(super) fn rank(&self, emb: &Embedding) -> Vec<ClusterMatch> {
        if self.profiles.is_empty() {
            return Vec::new();
        }
        let debiased;
        let query = if let Some((ref axis, gamma)) = self.channel_axis
            && let Some(clean) = debias_embedding(emb, axis, gamma)
        {
            debiased = clean;
            &debiased
        } else {
            emb
        };

        let scores: Vec<(usize, f32, f32)> = self
            .profiles
            .iter()
            .enumerate()
            .map(|(idx, p)| {
                (
                    idx,
                    score_against(emb, &p.raw_centroid, &p.raw_sub_centroids),
                    score_against(query, &p.centroid, &p.sub_centroids),
                )
            })
            .collect();
        let mut sorted_disc: Vec<f32> = scores.iter().map(|&(_, _, d)| d).collect();
        sorted_disc.sort_by(|a, b| b.total_cmp(a));
        let (utt_mean, utt_std) = shrunk_impostor_stats(&sorted_disc[1..]);

        let mut ranked: Vec<ClusterMatch> = scores
            .into_iter()
            .map(|(cluster_index, raw_cos, disc_cos)| {
                let p = &self.profiles[cluster_index];
                let z_spk = (disc_cos - p.cohort_mean) / p.cohort_std;
                let z_utt = (disc_cos - utt_mean) / utt_std;
                ClusterMatch {
                    cluster_index,
                    raw_cos,
                    disc_cos,
                    as_norm: 0.5 * (z_spk + z_utt),
                }
            })
            .collect();
        ranked.sort_by(|a, b| {
            let sa = a.disc_cos + 0.03 * a.as_norm;
            let sb = b.disc_cos + 0.03 * b.as_norm;
            sb.total_cmp(&sa)
        });
        ranked
    }
}

pub(super) fn cluster_seeds(raw_seeds: &[Seed]) -> ClusteredVoices {
    if raw_seeds.is_empty() {
        return ClusteredVoices::default();
    }
    let clean_indices = non_chimeric_seed_indices(raw_seeds);
    let seeds: Vec<&Seed> = if clean_indices.len() >= 2 * MIN_CLUSTER_SEEDS {
        clean_indices.into_iter().map(|i| &raw_seeds[i]).collect()
    } else {
        raw_seeds.iter().collect()
    };
    let seeds = seeds.as_slice();
    let n = seeds.len();
    if n < 2 * MIN_CLUSTER_SEEDS {
        let all: Vec<usize> = (0..n).collect();
        return build_clustered_voices(seeds, &[all], None);
    }

    let mut raw_cos = vec![1.0_f32; n * n];
    let mut off_diag = Vec::with_capacity(n * (n - 1) / 2);
    for i in 0..n {
        for j in (i + 1)..n {
            let c = seeds[i].embedding.cosine(&seeds[j].embedding);
            raw_cos[i * n + j] = c;
            raw_cos[j * n + i] = c;
            off_diag.push(c);
        }
    }
    off_diag.sort_by(f32::total_cmp);

    let channel_axis = estimate_unlabeled_channel_axis(seeds, &raw_cos, &off_diag);
    let debiased: Vec<Embedding> = seeds
        .iter()
        .map(|s| apply_channel_debias(&s.embedding, &channel_axis))
        .collect();

    let mut cos_mat = vec![1.0_f32; n * n];
    let mut imp_pool = Vec::new();
    for i in 0..n {
        for j in (i + 1)..n {
            let c = debiased[i].cosine(&debiased[j]);
            cos_mat[i * n + j] = c;
            cos_mat[j * n + i] = c;
            if c < IMPOSTOR_CEIL {
                imp_pool.push(c);
            }
        }
    }
    let (mu_imp, sigma_imp) = shrunk_impostor_stats(&imp_pool);

    let seed_stats: Vec<(f32, f32)> = (0..n)
        .map(|i| {
            let mut row_imp = Vec::with_capacity(n);
            for j in 0..n {
                if i != j && cos_mat[i * n + j] < IMPOSTOR_CEIL {
                    row_imp.push(cos_mat[i * n + j]);
                }
            }
            shrunk_impostor_stats(&row_imp)
        })
        .collect();

    let mut snorm_mat = vec![1.0_f32; n * n];
    for i in 0..n {
        let (mi, si) = seed_stats[i];
        for j in (i + 1)..n {
            let (mj, sj) = seed_stats[j];
            let c = cos_mat[i * n + j];
            let z = 0.5 * ((c - mi) / si + (c - mj) / sj);
            let calibrated = (mu_imp + sigma_imp * z).clamp(-1.0, 1.0);
            let s = 0.5 * c + 0.5 * calibrated;
            snorm_mat[i * n + j] = s;
            snorm_mat[j * n + i] = s;
        }
    }

    let threshold = (mu_imp + 2.5 * sigma_imp).clamp(0.55, 0.85);
    let mut clusters: Vec<Vec<usize>> = (0..n).map(|i| vec![i]).collect();

    // Phase A: constrained average-linkage AHC down to adaptive S-norm threshold.
    loop {
        if clusters.len() <= 1 {
            break;
        }
        let mut best: Option<(f32, usize, usize)> = None;
        for a in 0..clusters.len() {
            for b in (a + 1)..clusters.len() {
                if cannot_merge(&clusters[a], &clusters[b], seeds) {
                    continue;
                }
                let sim = avg_linkage(&clusters[a], &clusters[b], &snorm_mat, n);
                if best.is_none_or(|(b_sim, _, _)| sim > b_sim) {
                    best = Some((sim, a, b));
                }
            }
        }
        let Some((best_sim, a, b)) = best else {
            break;
        };
        if best_sim < threshold && clusters.len() <= MAX_CLUSTERS * 3 {
            break;
        }
        let merged_b = clusters.remove(b);
        clusters[a].extend(merged_b);
        clusters[a].sort_unstable();
    }

    // Phase B: prune < MIN_CLUSTER_SEEDS splinters without poisoning centroids.
    let mut valid: Vec<Vec<usize>> = Vec::new();
    let mut splinters: Vec<Vec<usize>> = Vec::new();
    for c in clusters {
        if c.len() >= MIN_CLUSTER_SEEDS {
            valid.push(c);
        } else {
            splinters.push(c);
        }
    }
    if valid.is_empty() {
        let all: Vec<usize> = (0..n).collect();
        return build_clustered_voices(seeds, &[all], channel_axis);
    }
    for sp in splinters {
        let mut nearest: Option<(f32, usize)> = None;
        for (v_idx, v) in valid.iter().enumerate() {
            if cannot_merge(&sp, v, seeds) {
                continue;
            }
            let c = avg_linkage(&sp, v, &cos_mat, n);
            if nearest.is_none_or(|(best_c, _)| c > best_c) {
                nearest = Some((c, v_idx));
            }
        }
        if let Some((c, v_idx)) = nearest
            && c >= 0.48
        {
            valid[v_idx].extend(sp);
            valid[v_idx].sort_unstable();
        }
    }

    // Phase C: conservative explained-split consolidation + spectral eigengap tiebreaker.
    let spectral_k = if valid.len() >= 2 {
        estimate_spectral_k(&cos_mat, n, mu_imp)
    } else {
        1
    };

    while valid.len() >= 2 {
        let mut closest: Option<(f32, usize, usize)> = None;
        for a in 0..valid.len() {
            for b in (a + 1)..valid.len() {
                if cannot_merge(&valid[a], &valid[b], seeds) {
                    continue;
                }
                let avg_c = avg_linkage(&valid[a], &valid[b], &cos_mat, n);
                if closest.is_none_or(|(best_c, _, _)| avg_c > best_c) {
                    closest = Some((avg_c, a, b));
                }
            }
        }
        let Some((avg_c, a, b)) = closest else {
            break;
        };
        let d_between = (1.0 - avg_c).max(0.0);
        let d_within_a = mean_within_distance(&valid[a], &cos_mat, n).max(0.04);
        let d_within_b = mean_within_distance(&valid[b], &cos_mat, n).max(0.04);
        let max_within = d_within_a.max(d_within_b);
        let reduction = dispersion_reduction(&valid[a], &valid[b], &debiased);

        let unexplained = d_between <= 1.5 * max_within || reduction < 0.15;
        let route_switch_step = (avg_c >= 0.56 || (avg_c >= 0.46 && imp_pool.is_empty()))
            && !clusters_alternate(&valid[a], &valid[b], seeds);
        let ambiguous =
            (d_between < 2.0 * max_within || reduction < 0.24) && valid.len() > spectral_k;

        if unexplained || route_switch_step || ambiguous || valid.len() > MAX_CLUSTERS {
            let merged_b = valid.remove(b);
            valid[a].extend(merged_b);
            valid[a].sort_unstable();
        } else {
            break;
        }
    }

    valid.sort_by_key(|c| seeds[c[0]].span.start_ms());
    build_clustered_voices(seeds, &valid, channel_axis)
}

/// Drops sustained simultaneous-overlap ("chimeric") seeds that bridge two
/// mutually distant speaker neighborhoods (`cos(m, a)` and `cos(m, b)` both high
/// while `cos(a, b)` is much lower across >= 2 neighbors on each side).
fn non_chimeric_seed_indices(seeds: &[Seed]) -> Vec<usize> {
    let n = seeds.len();
    if n < 2 * MIN_CLUSTER_SEEDS + 1 {
        return (0..n).collect();
    }
    let mut mat = vec![1.0_f32; n * n];
    for i in 0..n {
        for j in (i + 1)..n {
            let c = seeds[i].embedding.cosine(&seeds[j].embedding);
            mat[i * n + j] = c;
            mat[j * n + i] = c;
        }
    }
    (0..n).filter(|&m| !is_bridge_seed(m, &mat, n)).collect()
}

fn is_bridge_seed(m: usize, mat: &[f32], n: usize) -> bool {
    const BRIDGE_NBR_COS: f32 = 0.62;
    const BRIDGE_DROP: f32 = 0.15;
    let nbrs: Vec<usize> = (0..n)
        .filter(|&j| j != m && mat[m * n + j] >= BRIDGE_NBR_COS)
        .collect();
    if nbrs.len() < 4 {
        return false;
    }
    for &a in &nbrs {
        for &b in &nbrs {
            if b <= a {
                continue;
            }
            let cab = mat[a * n + b];
            let min_edge = mat[m * n + a].min(mat[m * n + b]);
            if cab < 0.74 && cab + BRIDGE_DROP <= min_edge {
                let side_a = nbrs.iter().filter(|&&x| mat[a * n + x] >= 0.75).count();
                let side_b = nbrs.iter().filter(|&&x| mat[b * n + x] >= 0.75).count();
                if side_a >= 2 && side_b >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

fn cannot_merge(a: &[usize], b: &[usize], seeds: &[&Seed]) -> bool {
    for &i in a {
        let Some(ha) = seeds[i].floor_holder else {
            continue;
        };
        for &j in b {
            if let Some(hb) = seeds[j].floor_holder
                && ha != hb
            {
                return true;
            }
        }
    }
    false
}

fn clusters_alternate(a: &[usize], b: &[usize], seeds: &[&Seed]) -> bool {
    let mut seq: Vec<(u64, u8)> = a
        .iter()
        .map(|&i| (seeds[i].span.start_ms(), 0_u8))
        .chain(b.iter().map(|&j| (seeds[j].span.start_ms(), 1_u8)))
        .collect();
    seq.sort_by_key(|&(t, _)| t);
    let switches = seq.windows(2).filter(|w| w[0].1 != w[1].1).count();
    switches >= 2
}

fn avg_linkage(a: &[usize], b: &[usize], mat: &[f32], n: usize) -> f32 {
    let mut sum = 0.0_f32;
    for &i in a {
        for &j in b {
            sum += mat[i * n + j];
        }
    }
    sum / ((a.len() * b.len()) as f32)
}

fn mean_within_distance(members: &[usize], cos_mat: &[f32], n: usize) -> f32 {
    if members.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0_f32;
    let mut cnt = 0usize;
    for i in 0..members.len() {
        for j in (i + 1)..members.len() {
            sum += (1.0 - cos_mat[members[i] * n + members[j]]).max(0.0);
            cnt += 1;
        }
    }
    sum / (cnt as f32)
}

fn dispersion_reduction(a: &[usize], b: &[usize], embs: &[Embedding]) -> f32 {
    let mut union = Vec::with_capacity(a.len() + b.len());
    union.extend_from_slice(a);
    union.extend_from_slice(b);
    let Some(c_union) = unweighted_centroid(&union, embs) else {
        return 0.0;
    };
    let Some(c_a) = unweighted_centroid(a, embs) else {
        return 0.0;
    };
    let Some(c_b) = unweighted_centroid(b, embs) else {
        return 0.0;
    };
    let disp = |idxs: &[usize], center: &Embedding| -> f32 {
        idxs.iter()
            .map(|&i| (1.0 - embs[i].cosine(center)).max(0.0))
            .sum()
    };
    let d_union = disp(&union, &c_union);
    if d_union <= 1e-6 {
        return 0.0;
    }
    let d_split = disp(a, &c_a) + disp(b, &c_b);
    ((d_union - d_split) / d_union).max(0.0)
}

fn unweighted_centroid(idxs: &[usize], embs: &[Embedding]) -> Option<Embedding> {
    let first = embs.get(*idxs.first()?)?;
    let mut sum = vec![0.0_f32; first.dim()];
    for &i in idxs {
        for (acc, &v) in sum.iter_mut().zip(embs[i].as_slice()) {
            *acc += v;
        }
    }
    Embedding::from_raw(sum)
}

fn estimate_unlabeled_channel_axis(
    seeds: &[&Seed],
    raw_cos: &[f32],
    sorted_off_diag: &[f32],
) -> Option<(Embedding, f32)> {
    let n = seeds.len();
    if n < 6 || sorted_off_diag.len() < 4 {
        return None;
    }
    let lower = &sorted_off_diag[..sorted_off_diag.len() / 2];
    let lower_mean = lower.iter().copied().sum::<f32>() / lower.len() as f32;
    let p85 = sorted_off_diag[(sorted_off_diag.len() * 85 / 100).min(sorted_off_diag.len() - 1)];
    if !(0.18..0.46).contains(&lower_mean) || p85 - lower_mean < 0.16 {
        return None;
    }
    let dim = seeds[0].embedding.dim();
    let mut sum = vec![0.0_f32; dim];
    for i in 0..n {
        let mut density = 1.0_f32;
        for j in 0..n {
            if i != j {
                let c = raw_cos[i * n + j].max(0.0);
                density += c * c;
            }
        }
        let w = 1.0 / density;
        for (acc, &v) in sum.iter_mut().zip(seeds[i].embedding.as_slice()) {
            *acc += w * v;
        }
    }
    let axis = Embedding::from_raw(sum)?;
    let gamma = ((lower_mean - 0.15) / 0.45).clamp(0.0, 0.55);
    (gamma > 0.01).then_some((axis, gamma))
}

fn debias_embedding(emb: &Embedding, axis: &Embedding, gamma: f32) -> Option<Embedding> {
    let proj = emb.cosine(axis);
    if proj <= 0.0 {
        return Some(emb.clone());
    }
    let scale = gamma * proj;
    let adjusted: Vec<f32> = emb
        .as_slice()
        .iter()
        .zip(axis.as_slice())
        .map(|(&v, &a)| v - scale * a)
        .collect();
    Embedding::from_raw(adjusted)
}

fn shrunk_impostor_stats(scores: &[f32]) -> (f32, f32) {
    let m = scores.len() as f32;
    let sum: f32 = scores.iter().copied().sum();
    let mean = (sum + PRIOR_KAPPA * PRIOR_MEAN) / (m + PRIOR_KAPPA);
    let sq: f32 = scores.iter().map(|&s| (s - mean) * (s - mean)).sum();
    let var = (sq + PRIOR_KAPPA * PRIOR_STD * PRIOR_STD) / (m + PRIOR_KAPPA);
    (mean, var.sqrt().max(MIN_COHORT_STD))
}

/// Self-tuning normalized affinity eigengap estimator using cyclic Jacobi sweeps.
fn estimate_spectral_k(cos_mat: &[f32], n: usize, mu_imp: f32) -> usize {
    const CAP: usize = 96;
    let m = n.min(CAP);
    if m < 6 {
        return 1;
    }
    let idxs: Vec<usize> = (0..m).map(|k| k * (n - 1) / (m - 1)).collect();
    let denom = (1.0 - mu_imp).max(0.20);
    let mut a = vec![0.0_f32; m * m];
    let mut deg = vec![0.0_f32; m];
    for r in 0..m {
        for c in 0..m {
            let w = if r == c {
                1.0
            } else {
                let raw = ((cos_mat[idxs[r] * n + idxs[c]] - mu_imp) / denom).clamp(0.0, 1.0);
                raw * raw
            };
            a[r * m + c] = w;
            deg[r] += w;
        }
    }
    let inv_sqrt: Vec<f32> = deg.into_iter().map(|d| 1.0 / d.max(1e-6).sqrt()).collect();
    for r in 0..m {
        for c in 0..m {
            a[r * m + c] *= inv_sqrt[r] * inv_sqrt[c];
        }
    }

    for _ in 0..6 {
        let mut max_off = 0.0_f32;
        for p in 0..m {
            for q in (p + 1)..m {
                let apq = a[p * m + q];
                max_off = max_off.max(apq.abs());
                if apq.abs() < 1e-5 {
                    continue;
                }
                let app = a[p * m + p];
                let aqq = a[q * m + q];
                let tau = (aqq - app) / (2.0 * apq);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let cs = 1.0 / (1.0 + t * t).sqrt();
                let sn = t * cs;
                a[p * m + p] = app - t * apq;
                a[q * m + q] = aqq + t * apq;
                a[p * m + q] = 0.0;
                a[q * m + p] = 0.0;
                for k in 0..m {
                    if k != p && k != q {
                        let akp = a[k * m + p];
                        let akq = a[k * m + q];
                        let np = cs * akp - sn * akq;
                        let nq = sn * akp + cs * akq;
                        a[k * m + p] = np;
                        a[p * m + k] = np;
                        a[k * m + q] = nq;
                        a[q * m + k] = nq;
                    }
                }
            }
        }
        if max_off < 1e-4 {
            break;
        }
    }

    let mut eigs: Vec<f32> = (0..m).map(|i| a[i * m + i]).collect();
    eigs.sort_by(|x, y| y.total_cmp(x));
    a.zeroize();
    if eigs.get(1).copied().unwrap_or(0.0) < 0.32 {
        return 1;
    }
    let max_k = MAX_CLUSTERS.min(m - 1);
    let mut best_k = 1usize;
    let mut best_gap = -1.0_f32;
    for k in 1..=max_k {
        let gap = eigs[k - 1] - eigs[k];
        if gap > best_gap {
            best_gap = gap;
            best_k = k;
        }
    }
    best_k
}

fn build_clustered_voices(
    seeds: &[&Seed],
    groups: &[Vec<usize>],
    channel_axis: Option<(Embedding, f32)>,
) -> ClusteredVoices {
    let mut profiles = Vec::with_capacity(groups.len());
    for members in groups {
        if members.is_empty() {
            continue;
        }
        let turns: Vec<(u64, Embedding)> = members
            .iter()
            .map(|&i| {
                let dur = seeds[i]
                    .span
                    .end_ms()
                    .saturating_sub(seeds[i].span.start_ms());
                (dur, seeds[i].embedding.clone())
            })
            .collect();
        let Some(raw_centroid) = weighted_centroid(&turns) else {
            continue;
        };
        let raw_sub_centroids = fit_sub_centroids(&turns, &raw_centroid);
        let centroid = apply_channel_debias(&raw_centroid, &channel_axis);
        let sub_centroids = raw_sub_centroids
            .iter()
            .map(|sub| apply_channel_debias(sub, &channel_axis))
            .collect();
        let first_seed_ms = members
            .iter()
            .map(|&i| seeds[i].span.start_ms())
            .min()
            .unwrap_or(0);
        let seed_speech_ms = turns.iter().map(|(d, _)| *d).sum();
        profiles.push(VoiceClusterProfile {
            first_seed_ms,
            seed_count: members.len(),
            seed_speech_ms,
            raw_centroid,
            raw_sub_centroids,
            centroid,
            sub_centroids,
            cohort_mean: PRIOR_MEAN,
            cohort_std: PRIOR_STD,
        });
    }

    let centers: Vec<Embedding> = profiles.iter().map(|p| p.centroid.clone()).collect();
    for (i, p) in profiles.iter_mut().enumerate() {
        let others: Vec<f32> = centers
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != i)
            .map(|(_, c)| score_against(c, &p.centroid, &p.sub_centroids))
            .collect();
        let (mean, std) = shrunk_impostor_stats(&others);
        p.cohort_mean = mean;
        p.cohort_std = std;
    }

    ClusteredVoices {
        profiles,
        channel_axis,
    }
}

fn apply_channel_debias(emb: &Embedding, channel_axis: &Option<(Embedding, f32)>) -> Embedding {
    channel_axis
        .as_ref()
        .and_then(|(axis, gamma)| debias_embedding(emb, axis, *gamma))
        .unwrap_or_else(|| emb.clone())
}

fn score_against(emb: &Embedding, center: &Embedding, subs: &[Embedding]) -> f32 {
    subs.iter()
        .fold(emb.cosine(center), |best, sub| best.max(emb.cosine(sub)))
}

fn weighted_centroid(turns: &[(u64, Embedding)]) -> Option<Embedding> {
    let first = turns.first()?;
    let mut sum = vec![0.0_f32; first.1.dim()];
    for (dur_ms, emb) in turns {
        let w = (*dur_ms as f32 / 1_000.0).clamp(1.0, 2.0);
        for (acc, &v) in sum.iter_mut().zip(emb.as_slice()) {
            *acc += w * v;
        }
    }
    Embedding::from_raw(sum)
}

fn fit_sub_centroids(turns: &[(u64, Embedding)], global: &Embedding) -> Vec<Embedding> {
    let n = turns.len();
    if n < 5 {
        return Vec::new();
    }
    let sims: Vec<f32> = turns.iter().map(|(_, e)| e.cosine(global)).collect();
    let mean_sim = sims.iter().sum::<f32>() / n as f32;
    let std_sim = (sims
        .iter()
        .map(|&s| (s - mean_sim) * (s - mean_sim))
        .sum::<f32>()
        / n as f32)
        .sqrt();
    if std_sim <= 0.055 && mean_sim >= 0.88 {
        return Vec::new();
    }
    if n >= 9
        && (std_sim > 0.065 || mean_sim < 0.84)
        && let Some(three) = spherical_kmeans(turns, global, 3)
    {
        return three;
    }
    spherical_kmeans(turns, global, 2).unwrap_or_default()
}

fn spherical_kmeans(
    turns: &[(u64, Embedding)],
    global: &Embedding,
    k: usize,
) -> Option<Vec<Embedding>> {
    let n = turns.len();
    if n < k * 2 {
        return None;
    }
    let seed0 = (0..n).max_by(|&a, &b| {
        let sa: f32 = (0..n).map(|j| turns[a].1.cosine(&turns[j].1)).sum();
        let sb: f32 = (0..n).map(|j| turns[b].1.cosine(&turns[j].1)).sum();
        sa.total_cmp(&sb)
    })?;
    let mut seeds = vec![seed0];
    while seeds.len() < k {
        let next = (0..n).filter(|i| !seeds.contains(i)).min_by(|&a, &b| {
            let ca = seeds
                .iter()
                .map(|&s| turns[a].1.cosine(&turns[s].1))
                .fold(f32::NEG_INFINITY, f32::max);
            let cb = seeds
                .iter()
                .map(|&s| turns[b].1.cosine(&turns[s].1))
                .fold(f32::NEG_INFINITY, f32::max);
            ca.total_cmp(&cb)
        })?;
        seeds.push(next);
    }
    let mut centers: Vec<Embedding> = seeds.into_iter().map(|i| turns[i].1.clone()).collect();
    let mut assign = vec![0usize; n];
    for _ in 0..8 {
        let mut changed = false;
        for (i, (_, emb)) in turns.iter().enumerate() {
            let best_c = (0..k)
                .max_by(|&a, &b| emb.cosine(&centers[a]).total_cmp(&emb.cosine(&centers[b])))?;
            if assign[i] != best_c {
                assign[i] = best_c;
                changed = true;
            }
        }
        for (c, slot) in centers.iter_mut().enumerate().take(k) {
            let members: Vec<(u64, Embedding)> = turns
                .iter()
                .enumerate()
                .filter(|&(i, _)| assign[i] == c)
                .map(|(_, item)| item.clone())
                .collect();
            if members.is_empty() {
                return None;
            }
            *slot = weighted_centroid(&members)?;
        }
        if !changed {
            break;
        }
    }
    for (c, center) in centers.iter().enumerate() {
        if center.cosine(global) < 0.48 {
            return None;
        }
        if assign.iter().filter(|&&x| x == c).count() < 2 {
            return None;
        }
    }
    Some(centers)
}
