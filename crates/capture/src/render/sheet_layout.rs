use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_rows_cover_every_frame_once() {
        let rows = plan_contact_sheet_rows(&[1.6; 25]);
        assert_eq!(
            rows.into_iter().flatten().collect::<Vec<_>>(),
            (0..25).collect::<Vec<_>>()
        );
    }
}

/// Partition `aspects` (in chronological order) into justified rows of 1..=6 frames so that
/// per-frame displayed areas are balanced across wide and tall crops and the overall sheet aspect
/// ratio sits near the vision-model sweet spot.
#[allow(clippy::single_range_in_vec_init)]
pub(super) fn plan_contact_sheet_rows(aspects: &[f32]) -> Vec<std::ops::Range<usize>> {
    let n = aspects.len();
    // Overflow is exceptional (distinct marked screens), but must never silently lose ink.
    // Plan bounded batches instead of extending the exponential search or its fixed arrays.
    if n > MAX_KEYFRAMES {
        return aspects
            .chunks(MAX_KEYFRAMES)
            .enumerate()
            .flat_map(|(batch, chunk)| {
                plan_contact_sheet_rows(chunk)
                    .into_iter()
                    .map(move |r| r.start + batch * MAX_KEYFRAMES..r.end + batch * MAX_KEYFRAMES)
            })
            .collect();
    }
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![0..1];
    }
    if n == 2 {
        return if aspects[0] + aspects[1] > 3.6 {
            vec![0..1, 1..2]
        } else {
            vec![0..2]
        };
    }

    let avg_a = aspects.iter().sum::<f32>() / n as f32;
    let total_a = aspects.iter().sum::<f32>();
    let target_sheet = if avg_a < 0.7 { 1.05 } else { 1.25 };
    let target_row_a = (total_a * target_sheet).sqrt().max(avg_a);
    let max_cols = 6usize;

    let mut best_rows = Vec::new();
    let mut best_cost = f32::INFINITY;
    let mut current = Vec::with_capacity(n);

    #[allow(clippy::too_many_arguments)]
    fn search(
        idx: usize,
        n: usize,
        max_cols: usize,
        aspects: &[f32],
        avg_a: f32,
        target_sheet: f32,
        target_row_a: f32,
        current: &mut Vec<std::ops::Range<usize>>,
        best_cost: &mut f32,
        best_rows: &mut Vec<std::ops::Range<usize>>,
    ) {
        if idx == n {
            let r_count = current.len() as f32;
            let mut row_aspects = [0.0f32; MAX_KEYFRAMES];
            let mut inv_sum = 0.0f32;
            let mut log_row_sum = 0.0f32;
            for (r_idx, row) in current.iter().enumerate() {
                let a: f32 = aspects[row.clone()].iter().sum();
                row_aspects[r_idx] = a;
                inv_sum += 1.0 / a;
                log_row_sum += a.ln();
            }
            let sheet_aspect = 1.0 / inv_sum;
            let sheet_pen = (sheet_aspect / target_sheet).ln().powi(2) * 1.8;

            // Relative displayed area of frame `i` in row `r` is `a_i / A_r^2`.
            let mut areas = [0.0f32; MAX_KEYFRAMES];
            let mut log_areas = [0.0f32; MAX_KEYFRAMES];
            let mut log_area_sum = 0.0f32;
            for (r_idx, row) in current.iter().enumerate() {
                let a_r = row_aspects[r_idx];
                let inv_a_r2 = 1.0 / (a_r * a_r);
                for i in row.clone() {
                    let ar = aspects[i] * inv_a_r2;
                    areas[i] = ar;
                    let la = ar.ln();
                    log_areas[i] = la;
                    log_area_sum += la;
                }
            }
            let mean_log_area = log_area_sum / n as f32;
            let area_var = log_areas[..n]
                .iter()
                .map(|&la| (la - mean_log_area).powi(2))
                .sum::<f32>()
                / n as f32;

            let mut sorted_areas = areas;
            sorted_areas[..n].sort_by(f32::total_cmp);
            let median_area = (sorted_areas[(n - 1) / 2] + sorted_areas[n / 2]).max(1e-6) * 0.5;
            let mut under_pen = 0.0f32;
            for &ar in &areas[..n] {
                let ratio = ar / median_area;
                if ratio < 0.58 {
                    under_pen += ((0.58 - ratio) / 0.58).powi(2) * 18.0;
                }
                if ratio > 2.3 {
                    under_pen += ((ratio - 2.3) / 2.3).powi(2) * 4.0;
                }
            }

            let mean_log_a = log_row_sum / r_count;
            let mut row_var = 0.0f32;
            let mut row_pen = 0.0f32;
            let mut cramp_pen = 0.0f32;
            if current.len() > 4 {
                cramp_pen += (current.len() - 4) as f32 * 2.5;
            }
            let mut tie = 0.0f32;

            for (r_idx, row) in current.iter().enumerate() {
                let a_r = row_aspects[r_idx];
                let dl = a_r.ln() - mean_log_a;
                row_var += dl * dl;
                let dt = (a_r / target_row_a).ln();
                row_pen += dt * dt;

                for &a_i in &aspects[row.clone()] {
                    let w_frac = (a_i / a_r) * sheet_aspect.min(1.0);
                    if w_frac < 0.16 {
                        cramp_pen += ((0.16 - w_frac) / 0.16).powi(2) * 8.0;
                    }
                }
                let cols = row.len();
                if cols > 4 && avg_a > 0.75 {
                    cramp_pen += (cols - 4) as f32 * 2.0;
                }
                if cols > 3 && avg_a > 1.15 {
                    cramp_pen += (cols - 3) as f32 * 2.0;
                }
                tie += r_idx as f32 * 1e-4 * cols as f32;
            }
            let cost = sheet_pen
                + area_var * 8.0
                + under_pen
                + (row_var / r_count) * 0.6
                + (row_pen / r_count) * 0.4
                + cramp_pen
                + tie;
            if cost < *best_cost {
                *best_cost = cost;
                *best_rows = current.clone();
            }
            return;
        }

        let limit = max_cols.min(n - idx);
        for k in 1..=limit {
            if k == 1 && n >= 3 && aspects[idx] < 1.85 {
                continue;
            }
            current.push(idx..idx + k);
            search(
                idx + k,
                n,
                max_cols,
                aspects,
                avg_a,
                target_sheet,
                target_row_a,
                current,
                best_cost,
                best_rows,
            );
            current.pop();
        }
    }

    search(
        0,
        n,
        max_cols,
        aspects,
        avg_a,
        target_sheet,
        target_row_a,
        &mut current,
        &mut best_cost,
        &mut best_rows,
    );
    best_rows
}
