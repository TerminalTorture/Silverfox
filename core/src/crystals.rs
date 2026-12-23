//! Developing the film crystal by crystal (4.5): slow and exact. The fast engine uses the statistics of the same crystals.
//!
//! Every emulsion has its own crystals in each small cell of film. The ones that develop form a Poisson distribution, so drawing that
//! number per cell gives the same film as asking each crystal in turn. Oxidised developer spreads from each and turns coupler into dye;
//! crystals close together compete for the same coupler, so clouds merge instead of adding up. Light then passes cell by cell.
//! The same as filmprof/develop.py, except that each cell's random numbers depend on its place alone, so tiles join without a seam.

use crate::{
    bake::{Clouds, Finish, GRID, LO, Material, STEP, cdf},
    blur::gaussian,
    profile::{Profile, Sublayer},
    spectra::V3,
};
use rayon::prelude::*;

/// Settings of a crystal-by-crystal render.
#[derive(Debug, Clone, Copy)]
pub struct Crystals {
    /// Size of one cell of film.
    pub cell_um: f64,
    /// Film per output pixel; rounded to whole cells.
    pub pixel_um: f64,
    /// Part of the picture: left, top, width, height in mm on film.
    pub area_mm: Option<[f64; 4]>,
}

impl Default for Crystals {
    fn default() -> Self {
        Crystals { cell_um: 1.0, pixel_um: 4.0, area_mm: None }
    }
}

/// [inferred] How far oxidised developer travels, um.
const DIFFUSION: f64 = 1.0;
/// Crystal diameters of the fast, middle and slow coat of a colour layer, um: above, up to.
pub(crate) const COATS: [(f64, f64); 3] = [(1.8, f64::MAX), (0.8, 1.8), (0.0, 0.8)];
/// Spot that published rms figures are read with, um.
const SPOT: f64 = 48.0;

/// Crystals of one size in one coat.
struct Class {
    /// Share of the coat's coupler supply that one crystal per um^2 asks for.
    part: f32,
    /// Developed crystals per um^2, on the material's exposure grid.
    number: Vec<f32>,
}

struct Coat {
    /// Dye when every crystal has developed, fog included.
    full: f32,
    exhaustion: f32,
    sigma: f64,
    /// Dye made by fog alone.
    fogged: f32,
    classes: Vec<Class>,
}

pub struct Emulsion<'a> {
    m: &'a Material,
    cell: f64,
    /// How far oxidised developer travels, um. 0 for a silver image.
    diffusion: f64,
    coats: Vec<Vec<Coat>>,
    /// Extra developed crystals that make up for light leaking between clouds, on the exposure grid.
    boost: Vec<Vec<f32>>,
    /// Density of clear film, fog only.
    zero: Vec<f32>,
    /// Crystals per layer relative to the profile, whose count comes from a formula without such leaks.
    pub more: Vec<f64>,
    /// The same correction at each exposure: so many times more crystals share the dye there.
    crowd: Vec<Vec<f32>>,
}

/// An emulsion's `more` and `crowd`, found once and valid for any cell size, and its `boost` as a starting point.
#[derive(Clone)]
pub struct Tuning {
    more: Vec<f64>,
    crowd: Vec<Vec<f32>>,
    boost: Vec<Vec<f32>>,
}

/// One layer at one exposure: what the simulation gives and what the film's sheet says.
#[derive(Debug, Clone, Copy)]
pub struct Reading {
    pub density: f64,
    pub density_wanted: f64,
    pub rms: f64,
    pub rms_wanted: f64,
}

impl<'a> Emulsion<'a> {
    pub fn new(m: &'a Material, film: &Profile, cell: f64) -> Emulsion<'a> {
        let ones = vec![vec![1.0; GRID]; m.n];
        let mut e = Emulsion::tuned(m, film, cell, Tuning { more: vec![1.0; m.n], crowd: ones.clone(), boost: ones });
        let off = |e: &Emulsion, i: usize, shares: &[f64], seed: u64| -> Vec<f64> {
            shares
                .par_iter()
                .enumerate()
                .map(|(k, share)| {
                    let r = e.measure(i, *share, seed + k as u64);
                    (r.rms / r.rms_wanted).ln()
                })
                .collect()
        };
        for turn in 0..2 {
            for i in 0..m.n {
                let mean = off(&e, i, &[0.12, 0.3, 0.5, 0.7, 0.88], 100 + 10 * turn).iter().sum::<f64>() / 5.0;
                e.more[i] *= (2.0 * mean).exp().clamp(0.25, 4.0);
            }
            e.build();
        }
        // With fewer crystals, opaque silver grains could no longer cover the film, and its grain is published at one density only.
        let low = if e.diffusion > 0.0 { 0.5 } else { 1.0 };
        const SHARES: [f64; 9] = [0.03, 0.08, 0.16, 0.28, 0.42, 0.56, 0.7, 0.82, 0.93];
        for turn in 0..3 {
            for i in 0..m.n {
                let r = off(&e, i, &SHARES, 200 + 10 * turn);
                let at = |k: usize| r[k.min(8)];
                let r: Vec<f64> = (0..9).map(|k: usize| 0.2 * at(k.saturating_sub(1)) + 0.6 * at(k) + 0.2 * at(k + 1)).collect();
                let mut top = 0.0f64;
                for j in 0..GRID {
                    top = top.max(m.p[i].at(e.exposure(j) as f32) as f64 / m.amax[i]);
                    let k = SHARES.partition_point(|s| *s <= top);
                    let v = match k {
                        0 => r[0],
                        9 => r[8],
                        _ => r[k - 1] + (r[k] - r[k - 1]) * (top - SHARES[k - 1]) / (SHARES[k] - SHARES[k - 1]),
                    };
                    e.crowd[i][j] = (e.crowd[i][j] * (2.0 * v).exp() as f32).clamp(low, 10.0);
                }
            }
            e.build();
        }
        e
    }

    /// With the corrections already known.
    pub fn tuned(m: &'a Material, film: &Profile, cell: f64, t: Tuning) -> Emulsion<'a> {
        let mut e = Emulsion { m, cell, diffusion: diffusion(m, film), coats: Vec::new(), boost: t.boost, zero: vec![0.0; m.n], more: t.more, crowd: t.crowd };
        e.build();
        e
    }

    pub fn tuning(&self) -> Tuning {
        Tuning { more: self.more.clone(), crowd: self.crowd.clone(), boost: self.boost.clone() }
    }

    fn exposure(&self, j: usize) -> f64 {
        self.m.h0 + LO + STEP * j as f64
    }

    fn build(&mut self) {
        let (m, diffusion) = (self.m, self.diffusion);
        self.coats = (0..m.n)
            .map(|i| {
                let (fog, c) = m.chemistry[i];
                let (fog, c) = (if m.reversal { 0.0 } else { fog }, c.max(1e-3));
                let k = -(-c).exp_m1();
                let base = -(-c * fog).exp_m1() / k;
                split(m, i, diffusion)
                    .into_iter()
                    .map(|(sel, q, sigma)| {
                        let cloud = std::f64::consts::TAU * sigma * sigma;
                        let count: Vec<f64> = sel.iter().map(|s| s.grains_per_um2.unwrap_or(1.0) * self.more[i]).collect();
                        let part: Vec<f64> = sel.iter().zip(&count).map(|(s, n)| s.amount / q / n).collect();
                        // What one crystal's cloud takes away on average, when clouds overlap at random.
                        let takes: Vec<f64> = part.iter().map(|p| cloud * ein(c * p / cloud)).collect();
                        let number: Vec<Vec<f32>> = (0..GRID)
                            .map(|j| {
                                let h = self.exposure(j);
                                let f: Vec<f64> = sel
                                    .iter()
                                    .map(|s| cdf((h - s.center) / s.width))
                                    .map(|f| if m.reversal { 1.0 - f } else { f }) // slide film: dye comes from the crystals the light left alone
                                    .collect();
                                let share = |f: f64| -(-(base + (1.0 - base) * f) * k).ln_1p();
                                let goal = share(f.iter().zip(&sel).map(|(f, s)| f * s.amount).sum::<f64>() / q);
                                let grown: Vec<f64> = f.iter().zip(&count).map(|(f, n)| n * share(*f) / c).collect();
                                let have: f64 = grown.iter().zip(&takes).map(|(g, t)| g * t).sum();
                                grown.iter().map(|g| (g * goal / have.max(1e-12)) as f32).collect()
                            })
                            .collect();
                        // Emulsions of the same size leave the same clouds: draw them together.
                        let mut classes: Vec<(f64, Class)> = Vec::new();
                        for (s, spec) in sel.iter().enumerate() {
                            let one = number.iter().map(|n| n[s]);
                            match classes.iter_mut().find(|(d, _)| *d == size(spec)) {
                                Some((_, old)) => old.number.iter_mut().zip(one).for_each(|(a, b)| *a += b),
                                None => classes.push((size(spec), Class { part: part[s] as f32, number: one.collect() })),
                            }
                        }
                        Coat {
                            full: (q / (1.0 - base)) as f32,
                            exhaustion: c as f32,
                            sigma,
                            fogged: (q / (1.0 - base) * base) as f32,
                            classes: classes.into_iter().map(|(_, c)| c).collect(),
                        }
                    })
                    .collect()
            })
            .collect();
        for i in 0..m.n {
            self.level(i);
        }
    }

    /// Published densities are averages of light over large spots. Tune the number of developed crystals until light through the clouds agrees.
    fn level(&mut self, i: usize) {
        let m = self.m;
        let at: Vec<usize> = (0..GRID).step_by(20).collect();
        let want: Vec<f64> = at.iter().map(|j| m.dye_amount(i, m.p[i].at(self.exposure(*j) as f32)) as f64).collect();
        let used: Vec<usize> = (0..at.len()).filter(|k| want[*k] > 0.02 && want[*k] < 0.999 * m.amax[i]).collect();
        let clear = if m.reversal { GRID - 1 } else { 0 };
        // Always the same random numbers: otherwise the search would chase the grain instead of settling.
        const SEED: u64 = 1000;
        self.zero[i] = self.seen(i, clear, SEED) as f32;
        let (Some(first), Some(last)) = (used.first().copied(), used.last().copied()) else { return };
        let fogged: f64 = self.coats[i].iter().map(|c| c.fogged as f64).sum();
        // Go on from the last result. Where clouds already cover the film, more crystals change little, so a fresh start would end too low.
        let mut b: Vec<f64> = at.iter().map(|j| self.boost[i][*j] as f64).collect();
        for _ in 0..12 {
            let zero = self.zero[i] as f64;
            let this: &Emulsion = self;
            let off: Vec<f64> = used.par_iter().map(|k| (want[*k] + fogged) / (this.seen(i, at[*k], SEED) - zero + fogged).max(1e-3)).collect();
            if off.iter().all(|v| (v - 1.0).abs() < 0.002) {
                break;
            }
            used.iter().zip(&off).for_each(|(k, v)| b[*k] = (b[*k] * v.clamp(0.5, 2.0).powf(1.2)).clamp(0.1, 6.0));
            let (low, high) = (b[first], b[last]);
            b[..first].fill(low);
            b[last + 1..].fill(high);
            self.boost[i] = (0..GRID)
                .map(|j| {
                    let (k, f) = (j / 20, (j % 20) as f64 / 20.0);
                    (b[k] + (b[(k + 1).min(b.len() - 1)] - b[k]) * f) as f32
                })
                .collect();
            self.zero[i] = self.seen(i, clear, SEED) as f32;
        }
    }

    /// Density of a large even patch at grid exposure `j`, clear film included.
    fn seen(&self, i: usize, j: usize, seed: u64) -> f64 {
        let w = ((400.0 / self.cell) as usize).min(800);
        let d = self.patch(i, &vec![self.exposure(j) as f32; w * w], w, (0, 0), seed);
        -(d.iter().map(|d| 10f64.powf(-*d as f64)).sum::<f64>() / d.len() as f64).log10()
    }

    /// Layer `i` at the exposure where `share` of its full development is reached, read like a densitometer does.
    pub fn measure(&self, i: usize, share: f64, seed: u64) -> Reading {
        let m = self.m;
        let h = (0..GRID).map(|j| self.exposure(j)).find(|h| m.p[i].at(*h as f32) as f64 >= share * m.amax[i]).unwrap_or(m.h0) as f32;
        let r = (SPOT / self.cell) as usize;
        let w = 16 * r;
        let d = self.dye(i, &vec![h; w * w], w, (0, 0), seed);
        let inside = |x: usize, y: usize| {
            let c = (r - 1) as f64 / 2.0;
            (x as f64 - c).hypot(y as f64 - c) <= r as f64 / 2.0
        };
        let mask: Vec<(usize, usize)> = (0..r * r).map(|k| (k % r, k / r)).filter(|(x, y)| inside(*x, *y)).collect();
        let spots: Vec<f64> = (0..256)
            .map(|k| {
                let (x0, y0) = (k % 16 * r, k / 16 * r);
                let t: f64 = mask.iter().map(|(x, y)| 10f64.powf(-d[(y0 + y) * w + x0 + x] as f64)).sum();
                -(t / mask.len() as f64).log10()
            })
            .collect();
        let mean = spots.iter().sum::<f64>() / 256.0;
        let var = spots.iter().map(|d| (d - mean).powi(2)).sum::<f64>() / 256.0;
        Reading {
            density: mean,
            density_wanted: m.dye_amount(i, m.p[i].at(h)) as f64,
            rms: var.sqrt(),
            rms_wanted: (m.grain[i].at(h) as f64 / (std::f64::consts::PI * (SPOT / 2.0).powi(2))).sqrt(),
        }
    }

    /// Dye above clear film in a field of effective log exposures, `w` cells wide, whose first cell is cell `at` of the film.
    pub fn dye(&self, i: usize, h: &[f32], w: usize, at: (i64, i64), seed: u64) -> Vec<f32> {
        let mut d = self.patch(i, h, w, at, seed);
        d.iter_mut().for_each(|d| *d -= self.zero[i]);
        d
    }

    fn patch(&self, i: usize, h: &[f32], w: usize, at: (i64, i64), seed: u64) -> Vec<f32> {
        let area = (self.cell * self.cell) as f32;
        let lo = (self.m.h0 + LO) as f32;
        let place: Vec<(u32, f32)> = h
            .iter()
            .map(|h| {
                let t = ((h - lo) / STEP as f32).clamp(0.0, (GRID - 2) as f32);
                (t as u32, t - t.floor())
            })
            .collect();
        let mut out = vec![0f32; h.len()];
        for (c, coat) in self.coats[i].iter().enumerate() {
            let mut supply = vec![0f32; h.len()];
            for (k, class) in coat.classes.iter().enumerate() {
                let stream = mix(seed ^ ((i as u64) << 56 | (c as u64) << 48 | (k as u64) << 40));
                let each = class.part / area;
                // ponytail: crowd acts cell by cell, so a cloud keeps the share of dye of the cell it started in
                for (y, (row, place)) in supply.chunks_mut(w).zip(place.chunks(w)).enumerate() {
                    for (x, (v, p)) in row.iter_mut().zip(place).enumerate() {
                        let crowd = read(&self.crowd[i], *p);
                        let mean = read(&class.number, *p) * read(&self.boost[i], *p) * crowd * area;
                        if mean > 1e-7 {
                            *v += each / crowd * poisson(mean, at_cell(stream, at.0 + x as i64, at.1 + y as i64));
                        }
                    }
                }
            }
            gaussian(&mut supply, w, h.len() / w, coat.sigma / self.cell);
            let k = coat.full / -(-coat.exhaustion).exp_m1();
            out.iter_mut().zip(&supply).for_each(|(o, s)| *o += -(-coat.exhaustion * s).exp_m1() * k - coat.fogged);
        }
        out
    }

    /// Factors on the light behind the film. `level` tunes each layer alone, but paper and eye look through all three at once, which leaves a
    /// small steady cast. Like a lab, take it out on a grey card; `grey`: the log exposure at which each layer
    /// develops on it.
    pub fn balance(&self, clouds: &Clouds, grey: V3) -> [f32; 3] {
        let w = ((1200.0 / self.cell) as usize).clamp(1, 2400);
        let dyes: Vec<Vec<f32>> = (0..self.m.n).into_par_iter().map(|i| self.dye(i, &vec![grey[i] as f32; w * w], w, (0, 0), 2000)).collect();
        let sum = (0..w)
            .into_par_iter()
            .map(|y| {
                (y * w..(y + 1) * w).fold([0f64; 3], |s, k| {
                    let l = clouds.light(std::array::from_fn(|i| dyes.get(i).map_or(0.0, |d| d[k])));
                    std::array::from_fn(|c| s[c] + l[c] as f64)
                })
            })
            .reduce(|| [0f64; 3], |a, b| std::array::from_fn(|c| a[c] + b[c]));
        let plain = clouds.light(std::array::from_fn(|i| if i < self.m.n { self.m.dye_amount(i, self.m.p[i].at(grey[i] as f32)) } else { 0.0 }));
        std::array::from_fn(|c| if sum[c] > 0.0 { (plain[c] as f64 * (w * w) as f64 / sum[c]) as f32 } else { 1.0 })
    }

    /// Crystals in this much film, developed or not.
    pub fn count(&self, area_um2: f64) -> f64 {
        (0..self.m.n).map(|i| self.more[i] * self.m.emulsions[i].iter().map(|s| s.grains_per_um2.unwrap_or(0.0)).sum::<f64>()).sum::<f64>() * area_um2
    }
}

/// Effective log exposures of every layer on the photo's grid.
pub struct Latent<'a> {
    pub layers: &'a [Vec<f32>],
    pub w: usize,
    pub h: usize,
    /// Film per photo pixel, um.
    pub px: f64,
}

impl Latent<'_> {
    /// Values between the photo's pixels at cell centres; `x0`, `y0`: first cell.
    pub(crate) fn cells(&self, i: usize, (x0, y0): (i64, i64), w: usize, h: usize, cell: f64) -> Vec<f32> {
        let to = |c: i64, n: usize| {
            let t = ((c as f64 + 0.5) * cell / self.px - 0.5).clamp(0.0, (n - 1) as f64);
            let k = (t as usize).min(n.saturating_sub(2));
            (k, (t - k as f64) as f32)
        };
        let xs: Vec<(usize, f32)> = (0..w).map(|x| to(x0 + x as i64, self.w)).collect();
        let next = if self.w > 1 { 1 } else { 0 };
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            let (r, v) = to(y0 + y as i64, self.h);
            let a = &self.layers[i][r * self.w..(r + 1) * self.w];
            let r = (r + 1).min(self.h - 1);
            let b = &self.layers[i][r * self.w..(r + 1) * self.w];
            out.extend(xs.iter().map(|(k, u)| {
                let top = a[*k] + (a[k + next] - a[*k]) * u;
                let low = b[*k] + (b[k + next] - b[*k]) * u;
                top + (low - top) * v
            }));
        }
        out
    }
}

/// A picture of `size` pixels, each `step` cells wide. `first`: its first cell, counted from the photo's corner; `frame`: the photo's corner in
/// cells from the corner of the whole frame. `gain`: see `Emulsion::balance`. `progress` gets the finished share.
#[allow(clippy::too_many_arguments)]
pub fn picture(
    e: &Emulsion,
    latent: &Latent,
    (clouds, gain): (&Clouds, [f32; 3]),
    finish: &Finish,
    size: (usize, usize),
    step: usize,
    first: (i64, i64),
    frame: (i64, i64),
    seed: u64,
    progress: &dyn Fn(f64),
) -> Vec<[f32; 3]> {
    picture_with_progress(e, latent, (clouds, gain), finish, size, step, first, frame, seed, progress, None)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn picture_with_progress(
    e: &Emulsion,
    latent: &Latent,
    (clouds, gain): (&Clouds, [f32; 3]),
    finish: &Finish,
    size: (usize, usize),
    step: usize,
    first: (i64, i64),
    frame: (i64, i64),
    seed: u64,
    progress: &dyn Fn(f64),
    dye_progress: Option<&(dyn Fn(f64) + Sync)>,
) -> Vec<[f32; 3]> {
    let (w, h) = size;
    let block = (512 / step).max(1);
    let margin = (7.0 / e.cell).ceil() as usize;
    let mut rgb = vec![[0f32; 3]; w * h];
    let completed = std::sync::Mutex::new(0usize);
    if let Some(report) = dye_progress {
        report(0.0);
    }
    for (r, out) in rgb.chunks_mut(block * w).enumerate() {
        let tall = out.len() / w;
        let tiles: Vec<Vec<[f32; 3]>> = (0..w.div_ceil(block))
            .into_par_iter()
            .map(|t| {
                let wide = block.min(w - t * block);
                let (cw, ch) = (wide * step + 2 * margin, tall * step + 2 * margin);
                let corner = (first.0 + (t * block * step) as i64 - margin as i64, first.1 + (r * block * step) as i64 - margin as i64);
                let on_film = (corner.0 + frame.0, corner.1 + frame.1);
                let dyes: Vec<Vec<f32>> = (0..e.m.n).map(|i| {
                    let dye = e.dye(i, &latent.cells(i, corner, cw, ch, e.cell), cw, on_film, seed);
                    if let Some(report) = dye_progress {
                        // Count useful area only, excluding the overlapping diffusion margins.
                        let mut done = completed.lock().unwrap();
                        *done += wide * tall;
                        report(*done as f64 / (w * h * e.m.n) as f64);
                    }
                    dye
                }).collect();
                let mut sum = vec![[0f32; 3]; wide * tall];
                for y in 0..tall * step {
                    for x in 0..wide * step {
                        let k = (y + margin) * cw + x + margin;
                        let light = clouds.light(std::array::from_fn(|i| dyes.get(i).map_or(0.0, |d| d[k])));
                        let s = &mut sum[y / step * wide + x / step];
                        for c in 0..3 {
                            s[c] += light[c];
                        }
                    }
                }
                let share = gain.map(|g| g / (step * step) as f32);
                sum.iter().map(|s| finish.from_light(std::array::from_fn(|c| s[c] * share[c]))).collect()
            })
            .collect();
        for (t, tile) in tiles.iter().enumerate() {
            let wide = tile.len() / tall;
            for y in 0..tall {
                out[y * w + t * block..][..wide].copy_from_slice(&tile[y * wide..(y + 1) * wide]);
            }
        }
        progress(((r + 1) * block).min(h) as f64 / h as f64);
    }
    rgb
}

fn diffusion(m: &Material, film: &Profile) -> f64 {
    if m.n == 3 || film.process == "C-41" { DIFFUSION } else { 0.0 }
}

/// The coats of layer `i`: their emulsions, dye, and the width of their dye clouds in um.
fn split(m: &Material, i: usize, diffusion: f64) -> Vec<(Vec<&Sublayer>, f64, f64)> {
    let ranges: &[(f64, f64)] = if m.n == 3 { &COATS } else { &[(0.0, f64::MAX)] };
    ranges
        .iter()
        .map(|(above, up_to)| m.emulsions[i].iter().filter(|s| size(s) > *above && size(s) <= *up_to && s.amount > 0.0).collect::<Vec<_>>())
        .filter(|sel| !sel.is_empty())
        .map(|sel| {
            let q: f64 = sel.iter().map(|s| s.amount).sum();
            let mean = sel.iter().map(|s| s.amount * size(s)).sum::<f64>() / q;
            (sel, q, ((mean / 4.0).powi(2) + diffusion * diffusion).sqrt())
        })
        .collect()
}

/// The coats of a layer that have crystals: which (fast, middle, slow), their dye, and the width of their dye clouds in um.
pub(crate) fn coats(m: &Material, film: &Profile, i: usize) -> Vec<(usize, f64, f64)> {
    let which = |s: &Sublayer| if m.n == 3 { COATS.iter().position(|(above, _)| size(s) > *above).unwrap_or(2) } else { 0 };
    split(m, i, diffusion(m, film)).into_iter().map(|(sel, dye, sigma)| (which(sel[0]), dye, sigma)).collect()
}

/// Mean blur by the dye clouds of each layer, um.
pub(crate) fn cloud(m: &Material, film: &Profile) -> Vec<f64> {
    let mean = |i: usize| {
        let coats = split(m, i, diffusion(m, film));
        (coats.iter().map(|(_, q, s)| q * s * s).sum::<f64>() / coats.iter().map(|c| c.1).sum::<f64>()).sqrt()
    };
    (0..m.n).map(mean).collect()
}

pub(crate) fn size(s: &Sublayer) -> f64 {
    s.diameter_um.unwrap_or(1.0)
}

/// A table on the exposure grid, read between grid points `j` and `j + 1`.
#[inline]
fn read(v: &[f32], (j, f): (u32, f32)) -> f32 {
    let j = j as usize;
    v[j] + (v[j + 1] - v[j]) * f
}

/// The entire exponential integral: integral of (1 - exp(-t)) / t from 0 to x.
fn ein(x: f64) -> f64 {
    const EULER: f64 = 0.577_215_664_901_532_9;
    if x > 25.0 {
        return EULER + x.ln();
    }
    let (mut term, mut sum) = (-1.0, 0.0);
    for k in 1..120 {
        term *= -x / k as f64;
        sum += term / k as f64;
    }
    sum
}

/// Scrambles a number so that neighbours look unrelated (SplitMix64).
pub(crate) fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[inline]
pub(crate) fn at_cell(stream: u64, x: i64, y: i64) -> u64 {
    mix(stream ^ (x as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (y as u64).wrapping_mul(0x1656_67B1_9E37_79F9))
}

/// One draw from a Poisson distribution, made from one random number.
#[inline]
pub(crate) fn poisson(mean: f32, random: u64) -> f32 {
    if mean < 30.0 {
        let u = (random >> 11) as f64 / (1u64 << 53) as f64;
        let mean = mean as f64;
        let mut p = (-mean).exp();
        let (mut c, mut n) = (p, 0);
        while u > c && n < 150 {
            n += 1;
            p *= mean / n as f64;
            c += p;
        }
        n as f32
    } else {
        let u = ((random >> 32) as f32 + 0.5) / 4_294_967_296.0;
        let v = random as u32 as f32 / 4_294_967_296.0;
        let z = (-2.0 * u.ln()).sqrt() * (std::f32::consts::TAU * v).cos();
        (mean + mean.sqrt() * z + 0.5).floor().max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_numbers_have_the_right_spread() {
        for mean in [0.05f32, 0.7, 4.0, 28.0, 35.0, 300.0] {
            let v: Vec<f64> = (0..400_000).map(|k| poisson(mean, at_cell(mix(9), k % 1000, k / 1000)) as f64).collect();
            let m = v.iter().sum::<f64>() / v.len() as f64;
            let s = v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64;
            assert!((m / mean as f64 - 1.0).abs() < 0.03 && (s / mean as f64 - 1.0).abs() < 0.03, "mean {mean}: {m}, variance {s}");
        }
    }

    #[test]
    fn exponential_integral() {
        // Ein(1) and Ein(5) from tables; at 25 the two branches must meet.
        assert!((ein(1.0) - 0.796_599_599).abs() < 1e-8 && (ein(5.0) - 2.187_801_873).abs() < 1e-8);
        assert!((ein(24.999) - ein(25.001)).abs() < 1e-3);
    }
}
