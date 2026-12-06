//! Single-plane spatial filters. All of them treat the plane edge by shrinking the window
//! (the mean is taken over the pixels that exist), so a strip that carries enough real padding
//! produces exactly what the whole image would.

use rayon::prelude::*;

/// Box mean with the given radius (window `2r + 1`), separable, O(n) regardless of radius.
pub fn box_mean(src: &[f32], w: usize, h: usize, r: usize) -> Vec<f32> {
    if r == 0 || w == 0 || h == 0 {
        return src.to_vec();
    }
    // Horizontal pass: rows are independent.
    let mut tmp = vec![0.0f32; src.len()];
    tmp.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(out, row)| {
        let mut sum = 0.0f64;
        let mut count = 0usize;
        // Window for x = 0 covers 0..=r.
        for &v in row.iter().take(r.min(w - 1) + 1) {
            sum += v as f64;
            count += 1;
        }
        for x in 0..w {
            out[x] = (sum / count as f64) as f32;
            let add = x + r + 1;
            if add < w {
                sum += row[add] as f64;
                count += 1;
            }
            if x >= r {
                sum -= row[x - r] as f64;
                count -= 1;
            }
        }
    });
    // Vertical pass: slide a row of column sums down the image.
    let mut out = vec![0.0f32; src.len()];
    let mut sums = vec![0.0f64; w];
    let mut count = 0usize;
    for y in 0..=r.min(h - 1) {
        let row = &tmp[y * w..(y + 1) * w];
        for (s, &v) in sums.iter_mut().zip(row) {
            *s += v as f64;
        }
        count += 1;
    }
    for y in 0..h {
        let inv = 1.0 / count as f64;
        let dst = &mut out[y * w..(y + 1) * w];
        for (d, &s) in dst.iter_mut().zip(&sums) {
            *d = (s * inv) as f32;
        }
        let add = y + r + 1;
        if add < h {
            let row = &tmp[add * w..(add + 1) * w];
            for (s, &v) in sums.iter_mut().zip(row) {
                *s += v as f64;
            }
            count += 1;
        }
        if y >= r {
            let row = &tmp[(y - r) * w..(y - r + 1) * w];
            for (s, &v) in sums.iter_mut().zip(row) {
                *s -= v as f64;
            }
            count -= 1;
        }
    }
    out
}

/// Radius of the box that, applied three times, approximates a Gaussian of this sigma.
pub fn box_radius_for_sigma(sigma: f32) -> usize {
    (((4.0 * sigma * sigma + 1.0).sqrt() - 1.0) / 2.0).round().max(1.0) as usize
}

/// Gaussian blur: exact kernel for small sigma, three box passes otherwise.
pub fn gaussian(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.05 || w == 0 || h == 0 {
        return src.to_vec();
    }
    if sigma >= 2.5 {
        let r = box_radius_for_sigma(sigma);
        let a = box_mean(src, w, h, r);
        let b = box_mean(&a, w, h, r);
        return box_mean(&b, w, h, r);
    }
    let radius = (sigma * 3.0).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    let mut tmp = vec![0.0f32; src.len()];
    tmp.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(out, row)| {
        for x in 0..w as isize {
            let (mut acc, mut wsum) = (0.0f32, 0.0f32);
            for (k, &kv) in kernel.iter().enumerate() {
                let xx = x + k as isize - radius;
                if xx >= 0 && xx < w as isize {
                    acc += row[xx as usize] * kv;
                    wsum += kv;
                }
            }
            out[x as usize] = acc / wsum;
        }
    });
    let mut out = vec![0.0f32; src.len()];
    out.par_chunks_mut(w).enumerate().for_each(|(y, dst)| {
        let y = y as isize;
        let mut wsum = 0.0f32;
        for (k, &kv) in kernel.iter().enumerate() {
            let yy = y + k as isize - radius;
            if yy >= 0 && yy < h as isize {
                let row = &tmp[yy as usize * w..(yy as usize + 1) * w];
                for (d, &v) in dst.iter_mut().zip(row) {
                    *d += v * kv;
                }
                wsum += kv;
            }
        }
        let inv = 1.0 / wsum;
        for d in dst.iter_mut() {
            *d *= inv;
        }
    });
    out
}

/// Vertical padding (in rows) that [`gaussian`] needs for an exact result.
pub fn gaussian_pad(sigma: f32) -> usize {
    if sigma >= 2.5 { 3 * box_radius_for_sigma(sigma) } else { (sigma * 3.0).ceil().max(0.0) as usize }
}

/// Edge-preserving smoothing (He, Sun, Tang: "Guided Image Filtering").
///
/// `guide` decides where edges are; `src` is what gets smoothed. With `guide == src` it is a
/// self-guided filter: flat regions (variance well below `eps`) are averaged, edges are kept,
/// and there are no gradient reversals, which is what prevents halos in tone operations.
pub fn guided(guide: &[f32], src: &[f32], w: usize, h: usize, r: usize, eps: f32) -> Vec<f32> {
    let n = guide.len();
    let mean_i = box_mean(guide, w, h, r);
    let mean_p = box_mean(src, w, h, r);
    let prod_ii: Vec<f32> = guide.par_iter().map(|&v| v * v).collect();
    let prod_ip: Vec<f32> = guide.par_iter().zip(src.par_iter()).map(|(&i, &p)| i * p).collect();
    let corr_ii = box_mean(&prod_ii, w, h, r);
    let corr_ip = box_mean(&prod_ip, w, h, r);
    drop(prod_ii);
    drop(prod_ip);
    let mut a = vec![0.0f32; n];
    let mut b = vec![0.0f32; n];
    a.par_iter_mut().zip(b.par_iter_mut()).enumerate().for_each(|(i, (a, b))| {
        let var = (corr_ii[i] - mean_i[i] * mean_i[i]).max(0.0);
        let cov = corr_ip[i] - mean_i[i] * mean_p[i];
        *a = cov / (var + eps);
        *b = mean_p[i] - *a * mean_i[i];
    });
    let mean_a = box_mean(&a, w, h, r);
    let mean_b = box_mean(&b, w, h, r);
    guide.par_iter().enumerate().map(|(i, &g)| mean_a[i] * g + mean_b[i]).collect()
}

/// Vertical padding that [`guided`] needs: statistics within `r`, then their mean within `r`.
pub fn guided_pad(r: usize) -> usize {
    2 * r
}

/// Minimum and maximum over each pixel's 3x3 neighbourhood.
pub fn local_min_max(src: &[f32], w: usize, h: usize) -> (Vec<f32>, Vec<f32>) {
    let mut lo = vec![0.0f32; src.len()];
    let mut hi = vec![0.0f32; src.len()];
    lo.par_chunks_mut(w).zip(hi.par_chunks_mut(w)).enumerate().for_each(|(y, (lo, hi))| {
        let y0 = y.saturating_sub(1);
        let y1 = (y + 1).min(h - 1);
        for x in 0..w {
            let x0 = x.saturating_sub(1);
            let x1 = (x + 1).min(w - 1);
            let (mut mn, mut mx) = (f32::INFINITY, f32::NEG_INFINITY);
            for yy in y0..=y1 {
                for &v in &src[yy * w + x0..=yy * w + x1] {
                    mn = mn.min(v);
                    mx = mx.max(v);
                }
            }
            lo[x] = mn;
            hi[x] = mx;
        }
    });
    (lo, hi)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Vec<f32> {
        (0..w * h).map(|i| ((i % w) as f32 * 0.37 + (i / w) as f32 * 0.11).sin() * 0.5 + 0.5).collect()
    }

    #[test]
    fn box_mean_of_constant_is_constant() {
        let src = vec![0.42f32; 31 * 17];
        for r in [1, 3, 40] {
            let out = box_mean(&src, 31, 17, r);
            assert!(out.iter().all(|&v| (v - 0.42).abs() < 1e-6), "r={r}");
        }
    }

    #[test]
    fn box_mean_matches_brute_force() {
        let (w, h, r) = (23usize, 19usize, 4usize);
        let src = ramp(w, h);
        let out = box_mean(&src, w, h, r);
        for y in 0..h {
            for x in 0..w {
                let (mut s, mut c) = (0.0f64, 0);
                for yy in y.saturating_sub(r)..=(y + r).min(h - 1) {
                    for xx in x.saturating_sub(r)..=(x + r).min(w - 1) {
                        s += src[yy * w + xx] as f64;
                        c += 1;
                    }
                }
                assert!((out[y * w + x] as f64 - s / c as f64).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn gaussian_preserves_mean_of_constant_and_is_finite() {
        let src = vec![0.3f32; 40 * 30];
        for sigma in [0.6, 1.5, 4.0, 20.0] {
            let out = gaussian(&src, 40, 30, sigma);
            assert!(out.iter().all(|&v| v.is_finite() && (v - 0.3).abs() < 1e-5), "sigma={sigma}");
        }
    }

    #[test]
    fn guided_keeps_a_hard_edge() {
        let (w, h) = (64usize, 32usize);
        let src: Vec<f32> = (0..w * h).map(|i| if i % w < w / 2 { 0.2 } else { 0.8 }).collect();
        let out = guided(&src, &src, w, h, 6, 1e-4);
        // Far from the edge the value is unchanged; at the edge it is still a clear step.
        assert!((out[10 * w + 5] - 0.2).abs() < 1e-3 && (out[10 * w + 58] - 0.8).abs() < 1e-3);
        assert!(out[10 * w + w / 2 - 1] < 0.3 && out[10 * w + w / 2] > 0.7);
    }
}
