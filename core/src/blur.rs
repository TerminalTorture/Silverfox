//! Gaussian blurs on one plane, with mirrored edges so borders keep their brightness (2).

use rayon::prelude::*;

/// Blur in place. Below 0.3 px it would do nothing visible, so it is skipped.
pub fn gaussian(a: &mut Vec<f32>, w: usize, h: usize, sigma: f64) {
    if sigma >= 0.3 {
        sampled(a, w, h, sigma);
    }
}

/// The same for any width.
pub(crate) fn sampled(a: &mut Vec<f32>, w: usize, h: usize, sigma: f64) {
    rows(a, w, sigma);
    let mut t = transpose(a, w, h);
    rows(&mut t, h, sigma);
    *a = transpose(&t, h, w);
}

/// Position `i` reflected into 0..n: d c b a | a b c d | d c b a.
pub(crate) fn mirror(i: isize, n: usize) -> usize {
    let p = 2 * n as isize;
    let k = i.rem_euclid(p);
    (if k < n as isize { k } else { p - 1 - k }) as usize
}

pub(crate) fn transpose<T: Copy + Default + Send + Sync>(a: &[T], w: usize, h: usize) -> Vec<T> {
    const B: usize = 16;
    let mut out = vec![T::default(); a.len()];
    out.par_chunks_mut(h * B).enumerate().for_each(|(b, dst)| {
        let x0 = b * B;
        let cols = dst.len() / h;
        for y in 0..h {
            let src = &a[y * w + x0..y * w + x0 + cols];
            for (k, v) in src.iter().enumerate() {
                dst[k * h + y] = *v;
            }
        }
    });
    out
}

pub(crate) fn rows(a: &mut [f32], w: usize, sigma: f64) {
    if sigma < 2.0 {
        let r = (4.0 * sigma).ceil() as usize;
        let k: Vec<f64> = (0..=r).map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp()).collect();
        let s = k[0] + 2.0 * k[1..].iter().sum::<f64>();
        let k: Vec<f32> = k.iter().map(|v| (v / s) as f32).collect();
        a.par_chunks_mut(w).for_each_init(Vec::new, |pad: &mut Vec<f32>, row| {
            padded(row, r, pad);
            for (x, v) in row.iter_mut().enumerate() {
                let c = x + r;
                *v = k[0] * pad[c] + (1..=r).map(|i| k[i] * (pad[c - i] + pad[c + i])).sum::<f32>();
            }
        });
    } else {
        // Three box filters with fractional ends: cost does not grow with sigma (Gwosdek et al. 2011).
        let s = sigma * sigma / 3.0;
        let r = (0.5 * (12.0 * s + 1.0).sqrt() - 0.5).floor();
        let alpha = (2.0 * r + 1.0) * (r * (r + 1.0) - 3.0 * s) / (6.0 * (s - (r + 1.0).powi(2)));
        let norm = 1.0 / (2.0 * r + 1.0 + 2.0 * alpha);
        let r = r as usize;
        a.par_chunks_mut(w).for_each_init(Vec::new, |pad: &mut Vec<f32>, row| {
            for _ in 0..3 {
                padded(row, r + 1, pad);
                let mut sum: f64 = pad[1..=2 * r + 1].iter().map(|v| *v as f64).sum();
                for (x, v) in row.iter_mut().enumerate() {
                    *v = (norm * (sum + alpha * (pad[x] + pad[x + 2 * r + 2]) as f64)) as f32;
                    sum += pad[x + 2 * r + 2] as f64 - pad[x + 1] as f64;
                }
            }
        });
    }
}

fn padded(row: &[f32], r: usize, out: &mut Vec<f32>) {
    out.clear();
    let (r, n) = (r as isize, row.len());
    out.extend((-r..0).map(|i| row[mirror(i, n)]));
    out.extend_from_slice(row);
    out.extend((n as isize..n as isize + r).map(|i| row[mirror(i, n)]));
}
