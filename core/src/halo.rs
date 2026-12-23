//! Scatter in the emulsion (4.2), as its measured sharpness curve, and halation (4.3), both in one Fourier transform.
//! Halation: light that passes the emulsion, reflects at the back of the film base and exposes the film again from below.
//! One bounce at angle t lands 2 x thickness x tan t away. Beyond about 42 degrees the base reflects everything,
//! so a bare base puts a bright ring around a dim disc. The light then bounces again, weaker and wider.

use crate::{
    blur::{mirror, transpose},
    profile::{Backing, Base},
};
use rayon::prelude::*;
use rustfft::{FftPlanner, num_complex::Complex};
use std::f64::consts::PI;

/// [inferred] Diffuse reflection of the undeveloped emulsion seen from the base, and of the camera's black pressure plate.
const EMULSION: f32 = 0.35;
const PLATE: f64 = 0.05;

/// Share of light that comes back, for a direction with this tangent to the upright. `density` is what it passes twice on its way.
fn back(tan: f64, base: &Base, density: f64) -> f64 {
    if base.backing == Backing::Remjet {
        return 0.01;
    }
    let n = base.index;
    let c1 = 1.0 / (1.0 + tan * tan).sqrt();
    let s = n * tan * c1;
    let r = if s >= 1.0 {
        1.0
    } else {
        let c2 = (1.0 - s * s).sqrt();
        let (rs, rp) = ((n * c1 - c2) / (n * c1 + c2), (c1 - n * c2) / (c1 + n * c2));
        (rs * rs + rp * rp) / 2.0
    };
    (r + (1.0 - r).powi(2) * PLATE / (1.0 - PLATE * r)) * 10f64.powf(-2.0 * density / c1)
}

/// How one layer's light spreads before it exposes crystals.
#[derive(Debug, Clone, Copy)]
pub struct Optics<'a> {
    pub base: &'a Base,
    /// What halation passes twice on its way to the back of the base and up again.
    pub density: f64,
    /// Halation relative to the light from above. `None`: the halo alone, without the light that made it.
    pub halation: Option<f64>,
    /// Scatter in the emulsion: share of contrast left at each of these cycles per mm. May be empty.
    pub cycles: &'a [f64],
    pub mtf: &'a [f64],
    /// Blur by dye clouds that are simulated one by one later, um. It is part of the measured sharpness and must not count twice.
    pub cloud_um: f64,
}

impl Optics<'_> {
    /// Contrast left by scatter, every 1 / `PER_CYCLE` cycles per mm. Beyond the last measurement it keeps falling at the same rate.
    fn scatter(&self, top: f64) -> Vec<f32> {
        let n = self.mtf.len();
        if n < 4 {
            return Vec::new();
        }
        let cloud = |f: f64| (-2.0 * (PI * self.cloud_um * 1e-3 * f).powi(2)).exp();
        let m: Vec<f64> = self.mtf.iter().zip(self.cycles).map(|(m, f)| (m / cloud(*f)).min(1.0)).collect();
        let (f0, f1) = (self.cycles[n - 4], self.cycles[n - 1]);
        let fall = ((m[n - 4].max(1e-6) / m[n - 1].max(1e-6)).ln() / (f1 - f0)).max(1e-3);
        (0..(top * PER_CYCLE) as usize + 3)
            .map(|i| {
                let f = i as f64 / PER_CYCLE;
                let v = if f >= f1 {
                    m[n - 1] * (-fall * (f - f1)).exp()
                } else if f < self.cycles[0] {
                    // Below the first measurement like any smooth blur. A straight line there would veil the whole picture around lamps.
                    1.0 - (1.0 - m[0]) * (f / self.cycles[0]).powi(2)
                } else {
                    let k = self.cycles.partition_point(|c| *c <= f);
                    let (f0, m0) = (self.cycles[k - 1], m[k - 1]);
                    m0 + (m[k] - m0) * (f - f0) / (self.cycles[k] - f0)
                };
                v as f32
            })
            .collect()
    }
}

const PER_CYCLE: f64 = 8.0;

/// The plane `a` after scatter and halation, total light unchanged, edges mirrored. `px`: pixel size in um.
pub fn spread(a: &[f32], w: usize, h: usize, px: f64, o: &Optics) -> Vec<f32> {
    spread_impl(a, w, h, px, o, false).expect("failed to allocate halation kernel")
}

/// Same padded full-plane transforms, with bounded scratch for the kernel transpose.
pub(crate) fn spread_compact(a: &[f32], w: usize, h: usize, px: f64, o: &Optics) -> Result<Vec<f32>, String> {
    spread_impl(a, w, h, px, o, true)
}

fn plane<T: Copy + Default>(w: usize, h: usize, name: &str) -> Result<Vec<T>, String> {
    let len = w.checked_mul(h).ok_or_else(|| format!("{name} dimensions overflow: {w}x{h}"))?;
    let mut buf = Vec::new();
    buf.try_reserve_exact(len).map_err(|err| format!("{name} allocation failed ({w}x{h}): {err}"))?;
    buf.resize(len, T::default());
    Ok(buf)
}

fn spread_impl(a: &[f32], w: usize, h: usize, px: f64, o: &Optics, compact: bool) -> Result<Vec<f32>, String> {
    let reach = 2.0 * o.base.thickness_um;
    let m = ((8.0 * reach / px) as usize).min(2000);
    let (fw, fh) = (smooth(w + 2 * m), smooth(h + 2 * m));
    let signed = |i: usize, n: usize| if 2 * i > n { i as f64 - n as f64 } else { i as f64 };

    let mut f = if compact { plane(fw, fh, "FFT input")? } else { vec![Complex::<f32>::default(); fw * fh] };
    f.par_chunks_mut(fw).enumerate().for_each(|(y, row)| {
        let from = mirror(y as isize - m as isize, h) * w;
        for (x, v) in row.iter_mut().enumerate() {
            v.re = a[from + mirror(x as isize - m as isize, w)];
        }
    });
    let mut f = forward(f, fw, fh, compact)?;

    if o.halation.is_none_or(|q| q > 0.0) {
        let scale = (px / reach).powi(2);
        let k = forward_rows(fw, fh, |y, row| kernel_row(row, signed(y, fh), scale, o.base, o.density))?;
        let one = Complex::new(1.0f32, 0.0);
        let bounced = |v: Complex<f32>| v / (one - v * EMULSION);
        let total = bounced(k[0]).re;
        f.par_iter_mut().zip(&k).for_each(|(f, k)| {
            let halo = bounced(*k) / total;
            // Dividing by 1 + q keeps uniform areas unchanged: the published curves already contain halation.
            *f = *f * o.halation.map_or(halo, |q| (one + halo * q as f32) / (1.0 + q as f32));
        });
    }
    let per = |n: usize| 1000.0 / (n as f64 * px);
    let scatter = o.scatter((per(fw) * fw as f64 / 2.0).hypot(per(fh) * fh as f64 / 2.0));
    if !scatter.is_empty() {
        // On its side: each row is one horizontal frequency.
        f.par_chunks_mut(fh).enumerate().for_each(|(x, col)| {
            let fx = signed(x, fw) * per(fw);
            for (y, v) in col.iter_mut().enumerate() {
                let t = fx.hypot(signed(y, fh) * per(fh)) * PER_CYCLE;
                let (i, t) = (t as usize, t.fract() as f32);
                *v = *v * (scatter[i] + (scatter[i + 1] - scatter[i]) * t);
            }
        });
    }

    rows(&mut f, fh, true);
    f = transpose_fft(&f, fh, fw, compact)?;
    rows(&mut f, fw, true);
    let total = 1.0 / (fw * fh) as f32;
    let mut out = if compact { plane(w, h, "FFT output")? } else { vec![0f32; w * h] };
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let from = (y + m) * fw + m;
        for (v, c) in row.iter_mut().zip(&f[from..from + w]) {
            *v = (c.re * total).max(0.0);
        }
    });
    Ok(out)
}

/// The radial kernel samples the same nine distances at +x and -x. Reuse
/// each reflection calculation, but add in the original left-to-right order
/// on each side to preserve rounding. DC and (for even widths) Nyquist
/// have no partner. Write both components because FFT bands reuse scratch.
fn kernel_row(row: &mut [Complex<f32>], dy: f64, scale: f64, base: &Base, density: f64) {
    let w = row.len();
    let value = |sum: f64| Complex::new((sum * scale / (9.0 * PI)) as f32, 0.0);
    for x in 0..=w / 2 {
        let (mut right, mut left) = (0.0, 0.0);
        for oy in [-1.0, 0.0, 1.0] {
            let yy = (dy + oy / 3.0).powi(2);
            let [a, b, c] = [-1.0, 0.0, 1.0].map(|ox| {
                let t2 = (yy + (x as f64 + ox / 3.0).powi(2)) * scale;
                back(t2.sqrt(), base, density) / (1.0 + t2).powi(2)
            });
            right = right + a + b + c;
            left = left + c + b + a;
        }
        row[x] = value(right);
        if x > 0 && x < w - x {
            row[w - x] = value(left);
        }
    }
}

fn transpose_fft(a: &[Complex<f32>], w: usize, h: usize, compact: bool) -> Result<Vec<Complex<f32>>, String> {
    if !compact {
        return Ok(transpose(a, w, h));
    }
    // Keep the 16-column blocks of blur::transpose, which allocates its own destination.
    const BLOCK: usize = 16;
    let mut out = plane(h, w, "FFT transpose")?;
    out.par_chunks_mut(h * BLOCK).enumerate().for_each(|(block, dst)| {
        let x = block * BLOCK;
        let cols = dst.len() / h;
        for (y, row) in a.chunks_exact(w).enumerate() {
            for (k, &v) in row[x..x + cols].iter().enumerate() {
                dst[k * h + y] = v;
            }
        }
    });
    Ok(out)
}

/// Two-dimensional transform; the result lies on its side.
fn forward(mut a: Vec<Complex<f32>>, w: usize, h: usize, compact: bool) -> Result<Vec<Complex<f32>>, String> {
    rows(&mut a, w, false);
    let mut t = transpose_fft(&a, w, h, compact)?;
    drop(a);
    rows(&mut t, h, false);
    Ok(t)
}

// While the image spectrum is live, avoid holding both a kernel and its
// transpose. Transform complete rows in the same groups of four as forward(),
// transpose into their final locations, then transform complete columns.
fn forward_rows(w: usize, h: usize, fill: impl Fn(usize, &mut [Complex<f32>]) + Sync) -> Result<Vec<Complex<f32>>, String> {
    const BAND: usize = 32;
    let fft = FftPlanner::new().plan_fft_forward(w);
    let mut t = plane(w, h, "FFT kernel")?;
    let mut scratch = plane(w, BAND.min(h), "FFT kernel scratch")?;
    for y in (0..h).step_by(BAND) {
        let n = BAND.min(h - y);
        let band = &mut scratch[..n * w];
        band.par_chunks_mut(w * 4).enumerate().for_each(|(block, group)| {
            for (i, row) in group.chunks_mut(w).enumerate() {
                fill(y + block * 4 + i, row);
            }
            fft.process(group);
        });
        t.par_chunks_mut(h).enumerate().for_each(|(x, col)| {
            for (dst, row) in col[y..y + n].iter_mut().zip(band.chunks_exact(w)) {
                *dst = row[x];
            }
        });
    }
    rows(&mut t, h, false);
    Ok(t)
}

fn rows(a: &mut [Complex<f32>], n: usize, inverse: bool) {
    let mut planner = FftPlanner::<f32>::new();
    let fft = if inverse { planner.plan_fft_inverse(n) } else { planner.plan_fft_forward(n) };
    a.par_chunks_mut(n * 4).for_each(|r| fft.process(r));
}

/// The next size the transform handles fast: only factors 2, 3 and 5.
fn smooth(n: usize) -> usize {
    let mut n = n.max(1);
    loop {
        let mut k = n;
        for p in [2, 3, 5] {
            while k % p == 0 {
                k /= p;
            }
        }
        if k == 1 {
            return n;
        }
        n += 1;
    }
}

/// Artistic secondary exposure. Spread is Gaussian sigma in mm on the film,
/// independent of both the stock's base thickness and the amount of light.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreativeHalation {
    pub strength: f64,
    pub spread: f64,
}

impl CreativeHalation {
    pub fn valid(self) -> bool {
        (0.0..=100.0).contains(&self.strength) && (0.20..=1.20).contains(&self.spread)
    }

    /// Add only local highlight spill, before development. The stock FFT has
    /// already been released. Never enlarge it or allocate another sensor plane.
    pub(crate) fn apply(self, incident: &[f32], exposed: &mut [f32], w: usize, h: usize, px: f64, tint: f32) {
        if !self.valid() || self.strength == 0.0 || tint <= 0.0 || !(px > 0.0) {
            return;
        }
        // Soft onset above midtones, in linear layer light. A flat field cancels
        // even above the knee. No subtraction from lamp cores or dark fringes.
        let hot = |v: f32| {
            let x = (v - 0.28).max(0.0);
            x * (x / (x + 0.18))
        };

        let glow = Glow::new(w, h, self.spread * 1000.0 / px, |i| hot(incident[i]));
        let gain = 1.65 * tint * (self.strength / 100.0) as f32;
        exposed.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, v) in row.iter_mut().enumerate() {
                let i = y * w + x;
                let blurred = glow.at(x, y);
                let spill = (blurred - hot(incident[i])).max(0.0);
                // Soft shoulder for bright banks of lights, before layer weighting.
                *v += gain * spill / (1.0 + 2.0 * spill);
            }
        });
    }
}

/// A bounded, mirrored highlight field shared by lens diffusion and layer halation.
pub(crate) struct Glow {
    grid: Vec<f32>,
    gw: usize,
    gh: usize,
    dx: f64,
    dy: f64,
}

impl Glow {
    pub(crate) fn new(w: usize, h: usize, sigma_px: f64, highlight: impl Fn(usize) -> f32 + Sync) -> Self {
        // Area-average *after* isolating highlights so small lamps survive.
        // At most 1024² floats per grid (12 MiB including both transposes).
        let step = w.max(h).div_ceil(1024);
        let (gw, gh) = (w.div_ceil(step), h.div_ceil(step));
        let (dx, dy) = (w as f64 / gw as f64, h as f64 / gh as f64);
        let mut grid = vec![0.0; gw * gh];
        if step == 1 {
            grid.par_chunks_mut(gw).enumerate().for_each(|(y, row)| {
                for (x, cell) in row.iter_mut().enumerate() {
                    *cell = highlight(y * w + x);
                }
            });
        } else {
            // In units of 1/cells of a pixel, each cell is exactly pixels
            // units wide. Split boundary pixels by overlap, with no padding.
            let overlaps = |cell: usize, pixels: usize, cells: usize| {
                let lo = cell * pixels;
                let hi = lo + pixels;
                (lo / cells..hi.div_ceil(cells)).map(move |i| {
                    let weight = hi.min((i + 1) * cells) - lo.max(i * cells);
                    (i, weight as f64)
                })
            };
            grid.par_chunks_mut(gw).enumerate().for_each(|(y, row)| {
                for (x, cell) in row.iter_mut().enumerate() {
                    let xs = overlaps(x, w, gw);
                    let mut sum = 0.0;
                    for (j, wy) in overlaps(y, h, gh) {
                        let mut line = 0.0;
                        for (i, wx) in xs.clone() {
                            line += wx * highlight(j * w + i) as f64;
                        }
                        sum += wy * line;
                    }
                    *cell = (sum / (w * h) as f64) as f32;
                }
            });
        }
        // Unit-integral, mirrored fractional boxes. On a 36 mm frame the
        // long axis needs at most 35 grid pixels of sigma.
        // Three fractional boxes alone give point lights visibly squared
        // shoulders. Split variance over three passes for a rounder profile.
        // Below 2 px gaussian() already samples the Gaussian directly.
        let kernel = |spacing: f64| {
            let sigma = (sigma_px / spacing).min(64.0);
            let passes = if sigma >= 2.0 { 3 } else { 1 };
            (passes, sigma / (passes as f64).sqrt())
        };
        if step == 1 {
            let (passes, per_pass) = kernel(1.0);
            for _ in 0..passes {
                crate::blur::gaussian(&mut grid, gw, gh, per_pass);
            }
        } else {
            // Rounding the grid dimensions gives each axis its own pitch.
            // Group passes by axis so only one transpose pair is needed.
            let blur_rows = |data: &mut [f32], width, spacing| {
                let (passes, per_pass) = kernel(spacing);
                if per_pass >= 0.3 {
                    for _ in 0..passes {
                        crate::blur::rows(data, width, per_pass);
                    }
                }
            };
            if gw == 1 {
                blur_rows(&mut grid, gh, dy);
            } else {
                blur_rows(&mut grid, gw, dx);
                if gh > 1 {
                    let mut columns = transpose(&grid, gw, gh);
                    blur_rows(&mut columns, gh, dy);
                    grid = transpose(&columns, gh, gw);
                }
            }
        }
        Self { grid, gw, gh, dx, dy }
    }

    pub(crate) fn at(&self, x: usize, y: usize) -> f32 {
        let Self { ref grid, gw, gh, dx, dy } = *self;
        if dx == 1.0 && dy == 1.0 {
            return grid[y * gw + x];
        }
        let axis = |i: usize, n: usize, spacing: f64| {
            let t = (i as f64 + 0.5) / spacing - 0.5;
            let k = t.floor() as isize;
            (mirror(k, n), mirror(k + 1, n), (t - k as f64) as f32)
        };
        let (a, b, fy) = axis(y, gh, dy);
        let (l, r, fx) = axis(x, gw, dx);
        let sample = |j| grid[j * gw + l] * (1.0 - fx) + grid[j * gw + r] * fx;
        sample(a) * (1.0 - fy) + sample(b) * fy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_kernel_matches_independent_signed_samples() {
        for backing in [Backing::Air, Backing::Remjet] {
            let base = Base { thickness_um: 125.0, index: 1.5, backing };
            for w in [1, 2, 5, 32, 135, 256] {
                for dy in [-19.0, 0.0, 3.0] {
                    let scale = 0.013;
                    let mut row = vec![Complex::new(42.0, -1.0); w];
                    kernel_row(&mut row, dy, scale, &base, 0.17);
                    for (x, actual) in row.iter().enumerate() {
                        let dx = if 2 * x > w { x as f64 - w as f64 } else { x as f64 };
                        let mut sum = 0.0;
                        for i in 0..9 {
                            let (oy, ox) = ((i / 3) as f64 - 1.0, (i % 3) as f64 - 1.0);
                            let t2 = ((dy + oy / 3.0).powi(2) + (dx + ox / 3.0).powi(2)) * scale;
                            sum += back(t2.sqrt(), &base, 0.17) / (1.0 + t2).powi(2);
                        }
                        assert_eq!(*actual, Complex::new((sum * scale / (9.0 * PI)) as f32, 0.0));
                    }
                }
            }
        }
    }

    #[test]
    fn decimated_corner_spill_is_symmetric_under_each_flip() {
        // With step 2 the last row and column each used to be counted twice.
        let (w, h) = (1025, 65);
        let effect = CreativeHalation { strength: 100.0, spread: 0.45 };
        let render = |corner: usize| {
            let mut light = vec![0.0; w * h];
            light[corner] = 2.0;
            let mut out = vec![0.0; w * h];
            effect.apply(&light, &mut out, w, h, 36000.0 / w as f64, 1.0);
            out
        };
        let reference = render(0);
        let peak = reference.iter().copied().fold(0.0, f32::max);
        assert!(peak > 1e-4);
        for (flip_x, flip_y) in [(true, false), (false, true), (true, true)] {
            let flipped = |x: usize, y: usize| {
                let x = if flip_x { w - 1 - x } else { x };
                let y = if flip_y { h - 1 - y } else { y };
                y * w + x
            };
            let out = render(flipped(0, 0));
            for (i, &expected) in reference.iter().enumerate() {
                let actual = out[flipped(i % w, i / w)];
                assert!((actual - expected).abs() < peak * 1e-5,
                    "flip ({flip_x}, {flip_y}) at {i}: {actual} vs {expected}");
            }
        }
    }

    #[test]
    fn creative_mirrors_without_wrap_or_flat_field_drift() {
        let effect = CreativeHalation { strength: 100.0, spread: 1.2 };
        for (w, h) in [(16384, 1), (1, 16383), (2053, 13), (321, 179)] {
            let px = 36000.0 / w.max(h) as f64;
            for light in [0.0, 0.18, 0.52, 2.0] {
                let flat = vec![light; w * h];
                let mut out = flat.clone();
                effect.apply(&flat, &mut out, w, h, px, 1.0);
                let drift = out.iter().map(|x| (x - light).abs()).fold(0.0, f32::max);
                assert!(drift < 1e-6, "{w}x{h} at {light}: {drift}");
            }
            let mut edge = vec![0.0; w * h];
            let mut out = edge.clone();
            let axis = |i: usize| if w > h { i % w } else { i / w };
            let n = w.max(h);
            for (i, v) in edge.iter_mut().enumerate() {
                if axis(i) < n / 50 { *v = 2.0; }
            }
            effect.apply(&edge, &mut out, w, h, px, 1.0);
            let peak = out.iter().copied().fold(0.0, f32::max);
            let far = out.iter().enumerate().filter(|(i, _)| axis(*i) > n / 3)
                .map(|(_, v)| *v).fold(0.0, f32::max);
            println!("{w}x{h} border spill {peak:.5}, opposite edge {far:.8}");
            assert!(peak > 0.2 && peak < 0.825 && far < 1e-6);
        }
    }

    #[test]
    fn creative_lamp_has_round_shoulders() {
        let n = 1024;
        let center = n / 2 * n + n / 2;
        let mut lamp = vec![0.0; n * n];
        lamp[center] = 2.0;
        let mut out = vec![0.0; lamp.len()];
        let effect = CreativeHalation { strength: 100.0, spread: 0.90 };
        effect.apply(&lamp, &mut out, n, n, 36000.0 / n as f64, 1.0);
        // Compare equal radii along the axis and a 3-4-5 diagonal.
        for k in [5, 8, 12] {
            let axis = out[center + 5 * k];
            let diagonal = out[center + 3 * k * n + 4 * k];
            println!("radius {} px, diagonal/axis {:.4}", 5 * k, diagonal / axis);
            assert!((diagonal / axis - 1.0).abs() < 0.10);
        }
    }

    #[test]
    fn creative_spread_scales_with_film_and_strength_only_scales_light() {
        // Measure the actual secondary exposure around a narrow vertical slit.
        // Include the decimated path and a non-integral last block.
        for spread in [0.20, 0.45, 1.20] {
            let mut reference = None;
            for w in [512, 1024, 2048, 4093] {
                let px = 36.0 / w as f64;
                let pos = |i: usize| (i as f64 + 0.5) * px - 18.0;
                let light: Vec<f32> = (0..w).map(|i| if pos(i).abs() < 0.07 { 0.65 } else { 0.0 }).collect();
                let mut previous: Option<(f64, f64)> = None;
                for strength in [25.0, 60.0, 100.0] {
                    let mut out = vec![0.0; w];
                    CreativeHalation { strength, spread }.apply(&light, &mut out, w, 1, px * 1000.0, 1.0);
                    let sum = out.iter().map(|&v| v as f64).sum::<f64>();
                    let rms = (out.iter().enumerate().map(|(i, &v)| pos(i).powi(2) * v as f64).sum::<f64>() / sum).sqrt();
                    println!("width {w} spread {spread} strength {strength} RMS {rms:.4} mm integral {:.6}", sum * px);
                    assert!((rms / spread - 1.0).abs() < 0.24);
                    let baseline = *reference.get_or_insert(rms);
                    assert!((rms / baseline - 1.0).abs() < 0.02);
                    if let Some((radius, energy)) = previous {
                        assert!((rms - radius).abs() < 1e-5);
                        assert!((sum / strength - energy).abs() < 1e-6);
                    }
                    previous = Some((rms, sum / strength));
                }
            }
        }
    }
}
