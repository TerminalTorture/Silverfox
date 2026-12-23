//! The per-image pipeline (4.2 to 4.8) with caches, so a slider only re-runs what it affects (8).

use crate::{
    bake::{Clouds, Finish, Look, Material, Printer, STOP, Space, cdf},
    blur::{gaussian, sampled},
    chemistry::Lab,
    crystals::{self, Crystals, Emulsion, Latent},
    halo,
    profile::{Library, Polarity, Profile},
    spectra::{MID, N, Spec, V3, nm, planck},
    upsample,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

/// Filters in front of the camera lens. Exposure is compensated, as a through-the-lens meter would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Filter {
    None,
    Yellow8,
    DeepYellow15,
    Orange21,
    Red25,
    Green58,
    Cooling80A,
    Warming85B,
}

impl Filter {
    pub const ALL: [Filter; 8] = [
        Filter::None,
        Filter::Yellow8,
        Filter::DeepYellow15,
        Filter::Orange21,
        Filter::Red25,
        Filter::Green58,
        Filter::Cooling80A,
        Filter::Warming85B,
    ];

    /// Transmittance. The yellow and red edges are placed so that Tri-X 400 gets the filter factors Kodak publishes for it
    /// (F-4017: No. 8 = 2, No. 15 = 2.5, No. 25 = 8). No. 21 and 58 are estimates; 80A and 85B are ideal 3200 K / 5500 K converters.
    pub fn spectrum(self) -> Spec {
        let edge = |l: f64, at: f64, w: f64| 1.0 / (1.0 + (-(l - at) / w).exp());
        let long = |at: f64| std::array::from_fn(|i| 0.9 * edge(nm(i), at, 4.0));
        let convert = |from: f64, to: f64| -> Spec {
            let (a, b) = (planck(from), planck(to));
            let r: Spec = std::array::from_fn(|i| b[i] / a[i]);
            let top = r.iter().cloned().fold(0.0, f64::max);
            r.map(|v| v / top)
        };
        match self {
            Filter::None => [1.0; N],
            Filter::Yellow8 => long(487.0),
            Filter::DeepYellow15 => long(524.0),
            Filter::Orange21 => long(555.0),
            Filter::Red25 => long(601.0),
            Filter::Green58 => std::array::from_fn(|i| 0.6 * edge(nm(i), 490.0, 6.0) * (1.0 - edge(nm(i), 575.0, 6.0))),
            Filter::Cooling80A => convert(3200.0, 5500.0),
            Filter::Warming85B => convert(5500.0, 3200.0),
        }
    }
}

/// The light a grey card is printed neutral for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintLight {
    Daylight,
    /// The light the film is made for, such as 3200 K.
    Film,
    /// The light the digital camera measured, like a lab correcting each frame.
    Camera,
}

/// Highlight diffusion in the lens, before spectral exposure and film halation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BlackMist {
    #[default]
    Off,
    Subtle,
    Medium,
    Strong,
}

impl BlackMist {
    pub const ALL: [Self; 4] = [Self::Off, Self::Subtle, Self::Medium, Self::Strong];

    pub const fn strength(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Subtle => 0.12,
            Self::Medium => 0.36,
            Self::Strong => 0.72,
        }
    }
}

/// All user settings. Every multiplier is 1 for the real film.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub film: String,
    pub development: usize,
    /// Developer, time, temperature and agitation. Unless left as published, it replaces `development`.
    pub lab: Lab,
    pub ev: f64,
    /// Extra stops given to highlights the digital camera has flattened.
    pub recover: f64,
    /// Long side of the film frame.
    pub frame_mm: f64,
    pub filter: Filter,
    pub black_mist: BlackMist,
    /// Optional strength override for pre-film lens diffusion (used by mobile builds).
    /// When `None`, `black_mist.strength()` is used; ignored when `black_mist` is `Off`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub black_mist_strength: Option<f32>,
    /// Neutralise the scene light before it reaches the film.
    pub neutral_light: bool,
    pub grain: f64,
    pub halation: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creative_halation: Option<halo::CreativeHalation>,
    pub interaction: f64,
    /// None: the film's default. Slides ignore it.
    pub print: Option<String>,
    pub grade: usize,
    pub print_light: PrintLight,
    pub auto_print: bool,
    /// Stops; positive prints lighter.
    pub brightness: f64,
    /// CC units away from the neutral filter pack. Positive adds that colour to the picture.
    pub yellow: f64,
    pub magenta: f64,
    pub glare: f64,
    pub black: f64,
    pub seed: u32,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            film: String::new(),
            development: 0,
            lab: Lab::default(),
            ev: 0.0,
            recover: 0.0,
            frame_mm: 36.0,
            filter: Filter::None,
            black_mist: BlackMist::Off,
            black_mist_strength: None,
            neutral_light: false,
            grain: 1.0,
            halation: 1.0,
            creative_halation: None,
            interaction: 1.0,
            print: None,
            grade: 0,
            print_light: PrintLight::Daylight,
            auto_print: true,
            brightness: 0.0,
            yellow: 0.0,
            magenta: 0.0,
            glare: 0.005,
            black: 0.0,
            seed: 1,
        }
    }
}

impl Params {
    /// Effective pre-film lens diffusion strength, always `0.0` when `black_mist` is `Off`.
    pub fn effective_black_mist_strength(&self) -> f32 {
        match self.black_mist {
            BlackMist::Off => 0.0,
            level => self
                .black_mist_strength
                .filter(|v| v.is_finite() && *v >= 0.0)
                .unwrap_or_else(|| level.strength()),
        }
    }
}

/// A piece of a photo to render: linear scene RGB and where it lies on the film.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub w: usize,
    pub h: usize,
    pub rgb: &'a [[f32; 3]],
    /// Size of one pixel on the film, for a 1 mm long side: multiply by `Params::frame_mm`.
    pub px_um_per_mm: f64,
    pub x0: usize,
    pub y0: usize,
    /// Scene value at which the digital camera clipped.
    pub clip: f32,
    /// Scene RGB to the channels that clipped.
    pub channels: [[f32; 3]; 3],
    /// Scene RGB of the light the camera measured.
    pub light: [f32; 3],
    /// Must differ between any two different views.
    pub id: u64,
}

/// Display-encoded picture.
#[derive(Clone)]
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<[f32; 3]>,
}

pub(crate) struct Baked {
    pub film: Material,
    table: Vec<[f32; 3]>,
    pub finish: Finish,
    /// Only for developing crystal by crystal.
    pub clouds: Option<Clouds>,
    /// Log exposure at which each layer develops on the grey card, as this photo was exposed.
    pub grey: V3,
}

/// A film exposed and ready to be developed crystal by crystal.
pub(crate) struct Bench {
    pub baked: Baked,
    /// Effective log exposure of every layer, on the photo's grid.
    pub layers: Vec<Vec<f32>>,
    /// Light on every layer after scatter and halation, before development.
    pub exposure: Vec<Vec<f32>>,
}

pub(crate) fn bench<'a>(lib: &'a Library, view: View, p: &Params, space: Space, crystals: bool) -> Result<(&'a Profile, Bench), String> {
    if view.w == 0 || view.h == 0 || view.rgb.len() != view.w * view.h {
        return Err("empty picture".into());
    }
    let film = lib.films.iter().find(|f| f.id == p.film).ok_or_else(|| format!("unknown film {:?}", p.film))?;
    let px = view.px_um_per_mm * p.frame_mm;
    let light = if p.print_light == PrintLight::Camera && !p.neutral_light { view.light } else { [1.0; 3] };
    let baked = bake(lib, film, p, light, space, crystals)?;
    // The dye clouds of single crystals will blur the picture later. Leave that part of the film's blur to them.
    let cloud = if crystals { crystals::cloud(&baked.film, film) } else { Vec::new() };
    let e = expose(film, &baked.table, view, p, px, &cloud);
    let layers = latent(film, &baked.film, &e, view, p, px);
    Ok((film, Bench { baked, layers, exposure: e }))
}

#[derive(Default)]
pub struct Renderer {
    baked: Option<(String, Baked)>,
    /// Layer exposures after scatter and halation.
    exposure: Option<(String, Vec<Vec<f32>>)>,
    /// Film dye amounts.
    dyes: Option<(String, Vec<Vec<f32>>)>,
}

impl Renderer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn render(&mut self, lib: &Library, view: View, p: &Params, space: Space) -> Result<Frame, String> {
        if view.w == 0 || view.h == 0 || view.rgb.len() != view.w * view.h {
            return Err("empty picture".into());
        }
        let film = lib.films.iter().find(|f| f.id == p.film).ok_or_else(|| format!("unknown film {:?}", p.film))?;
        let px = view.px_um_per_mm * p.frame_mm;

        let light = if p.print_light == PrintLight::Camera && !p.neutral_light { view.light } else { [1.0; 3] };
        let key = format!("{p:?}{space:?}{light:?}");
        if self.baked.as_ref().is_none_or(|(k, _)| *k != key) {
            self.baked = Some((key, bake(lib, film, p, light, space, false)?));
        }
        let b = &self.baked.as_ref().unwrap().1;

        let key = format!("{} {} {px} {:?} {} {} {} {:?} {:?} {:?} {}",
            view.id, film.id, p.filter, p.halation, p.recover, p.neutral_light, view.light, p.creative_halation, p.black_mist, p.effective_black_mist_strength().to_bits());
        if self.exposure.as_ref().is_none_or(|(k, _)| *k != key) {
            (self.exposure, self.dyes) = (None, None);
            self.exposure = Some((key.clone(), expose(film, &b.table, view, p, px, &[])));
        }

        let key = format!("{key} {} {:?} {} {} {} {}", p.development, p.lab, p.ev, p.grain, p.interaction, p.seed);
        if self.dyes.as_ref().is_none_or(|(k, _)| *k != key) {
            self.dyes = None;
            let e = &self.exposure.as_ref().unwrap().1;
            self.dyes = Some((key, develop(film, b, e, view, p, px)));
        }

        let rgb = finish(b, &self.dyes.as_ref().unwrap().1, view).collect();
        Ok(Frame { w: view.w, h: view.h, rgb })
    }
}

fn finish<'a>(b: &'a Baked, a: &'a [Vec<f32>], view: View) -> impl IndexedParallelIterator<Item = [f32; 3]> + 'a {
    let n = b.film.n;
    (0..view.w * view.h).into_par_iter().map(move |i| b.finish.at(std::array::from_fn(|k| if k < n { a[k][i] } else { 0.0 })))
}

fn export_buffer<T: Send>(pixels: impl IndexedParallelIterator<Item = T>, name: &str) -> Result<Vec<T>, String> {
    let mut buf = Vec::new();
    let len = pixels.len();
    buf.try_reserve_exact(len).map_err(|err| format!("{name} allocation failed ({len} pixels): {err}"))?;
    pixels.collect_into_vec(&mut buf);
    Ok(buf)
}

/// One-shot statistical export. Consume the source, release interleaved RGB
/// before the FFTs, and keep no slider caches while building the final frame.
pub fn render_once(lib: &Library, mut photo: crate::Photo, p: &Params, space: Space) -> Result<Frame, String> {
    let rgb = std::mem::take(&mut photo.rgb);
    let v = photo.view(); // Geometry and camera metadata only from this point on.
    if v.w == 0 || v.h == 0 || rgb.len() != v.w * v.h {
        return Err("empty picture".into());
    }
    let film = lib.films.iter().find(|f| f.id == p.film).ok_or_else(|| format!("unknown film {:?}", p.film))?;
    let px = v.px_um_per_mm * p.frame_mm;
    let light = if p.print_light == PrintLight::Camera && !p.neutral_light { v.light } else { [1.0; 3] };
    let b = bake(lib, film, p, light, space, false)?;
    let all = export_buffer(incident(&b.table, View { rgb: &rgb, ..v }, p), "incident RGB")?;
    drop(rgb);
    let mut e = Vec::with_capacity(film.layers.len());
    for i in 0..film.layers.len() {
        e.push(export_buffer(all.par_iter().map(|c| c[i]), "exposure plane")?);
    }
    drop(all);
    for (i, plane) in e.iter_mut().enumerate() {
        if let Some(optics) = optics(film, i, p, 0.0) {
            let mut exposed = halo::spread_compact(plane, v.w, v.h, px, &optics)?;
            creative(film, i, p, v, px, plane, &mut exposed);
            *plane = exposed;
        }
    }
    let dyes = develop(film, &b, &e, v, p, px);
    drop(e);
    let rgb = export_buffer(finish(&b, &dyes, v), "output RGB")?;
    Ok(Frame { w: v.w, h: v.h, rgb })
}

/// Develop every crystal of the film and print through the dye clouds. Slow: minutes for a whole frame. The user's grain strength does not apply.
/// Returns the picture and the number of crystals in it. `progress` gets the finished share.
pub fn render_crystals(lib: &Library, view: View, p: &Params, space: Space, c: &Crystals, progress: &dyn Fn(f64)) -> Result<(Frame, f64), String> {
    render_crystals_impl(lib, view, p, space, c, progress, None)
}

/// Report the fraction of crystal dye work completed, by layer and tile, for small
/// inspections where there may be only one or two rows of tiles. Calls are serialized.
pub fn inspect_crystals(
    lib: &Library, view: View, p: &Params, space: Space, c: &Crystals, progress: &(dyn Fn(f64) + Sync),
) -> Result<(Frame, f64), String> {
    render_crystals_impl(lib, view, p, space, c, &|_| {}, Some(progress))
}

fn render_crystals_impl(
    lib: &Library, view: View, p: &Params, space: Space, c: &Crystals,
    progress: &dyn Fn(f64), dye_progress: Option<&(dyn Fn(f64) + Sync)>,
) -> Result<(Frame, f64), String> {
    if !(0.1..=20.0).contains(&c.cell_um) || !(0.1..=1000.0).contains(&c.pixel_um) {
        return Err("cells must be 0.1 to 20 um, output pixels 0.1 to 1000 um".into());
    }
    let px = view.px_um_per_mm * p.frame_mm;
    let (film, Bench { baked: b, layers, .. }) = bench(lib, view, p, space, true)?;
    let clouds = b.clouds.as_ref().ok_or("no light table")?;
    let emulsion = Emulsion::new(&b.film, film, c.cell_um);
    let gain = emulsion.balance(clouds, b.grey);

    let step = (c.pixel_um / c.cell_um).round().max(1.0) as usize;
    let pixel = step as f64 * c.cell_um;
    let whole = [0.0, 0.0, view.w as f64 * px, view.h as f64 * px];
    let [x, y, w, h] = c.area_mm.map_or(whole, |a| a.map(|v| v * 1000.0));
    if x < 0.0 || y < 0.0 || x + w > whole[2] + 1.0 || y + h > whole[3] + 1.0 {
        return Err(format!("the area must lie within {:.1} x {:.1} mm", whole[2] / 1000.0, whole[3] / 1000.0));
    }
    let (nx, ny) = ((w / pixel + 1e-6) as usize, (h / pixel + 1e-6) as usize);
    if nx == 0 || ny == 0 || nx * ny > 400_000_000 {
        return Err(format!("{nx} x {ny} pixels: choose another output pixel size"));
    }
    let cells = |um: f64| (um / c.cell_um).round() as i64;
    let rgb = crystals::picture_with_progress(
        &emulsion,
        &Latent { layers: &layers, w: view.w, h: view.h, px },
        (clouds, gain),
        &b.finish,
        (nx, ny),
        step,
        (cells(x), cells(y)),
        (cells(view.x0 as f64 * px), cells(view.y0 as f64 * px)),
        p.seed as u64,
        progress,
        dye_progress,
    );
    Ok((Frame { w: nx, h: ny, rgb }, emulsion.count(nx as f64 * ny as f64 * pixel * pixel)))
}

/// The print material a film ends up on, or None for a slide.
pub fn print_for<'a>(lib: &'a Library, film: &Profile, p: &Params) -> Result<Option<&'a Profile>, String> {
    if film.polarity == Polarity::Reversal {
        return Ok(None);
    }
    let usable = lib.prints_for(film);
    let pick = |id: &Option<String>| id.as_ref().and_then(|id| usable.iter().find(|q| q.id == *id).copied());
    pick(&p.print)
        .or_else(|| pick(&film.default_print))
        .or_else(|| usable.first().copied())
        .map(Some)
        .ok_or_else(|| format!("no print material for {}", film.name))
}

pub(crate) fn bake(lib: &Library, film: &Profile, p: &Params, light: [f32; 3], space: Space, separate: bool) -> Result<Baked, String> {
    let m = if p.lab.by_the_book() {
        Material::new(film, p.development.min(film.developments.len() - 1), p.interaction)?
    } else {
        Material::developed(film, &p.lab, p.interaction)?
    };
    let table = m.exposure_table(p.filter);
    let look = Look { glare: p.glare, black: p.black, space };
    // The card is photographed without the camera filter, so the filter's effect stays in the picture.
    let plain = if p.filter == Filter::None { None } else { Some(m.exposure_table(Filter::None)) };
    let card = |ev: f64| {
        if p.print_light == PrintLight::Film { [m.h0 + STOP * ev; 3] } else { m.card_light(plain.as_ref().unwrap_or(&table), light, ev) }
    };
    let grey = m.effective(card(p.ev));
    let (finish, clouds) = match print_for(lib, film, p)? {
        None => (Finish::slide(&m, look), separate.then(|| Clouds::new(&m, None, look))),
        Some(q) => {
            let paper = Material::new(q, p.grade.min(q.developments.len() - 1), 0.0)?;
            // More yellow or magenta light filtering makes a negative print less yellow or magenta.
            let pr = Printer::new(&m, paper, -p.yellow, -p.magenta, p.glare);
            let s = pr.balance(&m, m.develop(card(0.0)), m.develop(card(if p.auto_print { p.ev } else { 0.0 })));
            let clouds = separate.then(|| Clouds::new(&m, Some(&pr), look));
            (Finish::print(&m, pr, s.map(|v| v - STOP * p.brightness), look), clouds)
        }
    };
    Ok(Baked { film: m, table, finish, clouds, grey })
}

/// Light on each emulsion layer, spread by scatter and halation (4.2, 4.3). `cloud`: blur in um to leave out, per layer.
/// `table`: see `Material::exposure_table`.
pub(crate) fn expose(film: &Profile, table: &[[f32; 3]], v: View, p: &Params, px: f64, cloud: &[f64]) -> Vec<Vec<f32>> {
    let all: Vec<_> = incident(table, v, p).collect();
    (0..film.layers.len())
        .map(|i| {
            let e: Vec<f32> = all.par_iter().map(|c| c[i]).collect();
            let Some(o) = optics(film, i, p, cloud.get(i).copied().unwrap_or(0.0)) else { return e };
            let mut exposed = halo::spread(&e, v.w, v.h, px, &o);
            creative(film, i, p, v, px, &e, &mut exposed);
            exposed
        })
        .collect()
}

// Normalize the stock's layer response, retaining its hue (including blue
// glow and monochrome) while giving weakly reflecting stocks useful headroom.
fn creative(film: &Profile, i: usize, p: &Params, v: View, px: f64, incident: &[f32], exposed: &mut [f32]) {
    if let Some(effect) = p.creative_halation {
        let peak = film.layers.iter().map(|l| l.halation).fold(0.0, f64::max);
        if peak > 0.0 {
            let tint = (film.layers[i].halation / peak).max(0.0).powf(0.85);
            effect.apply(incident, exposed, v.w, v.h, px, tint as f32);
        }
    }
}

fn optics<'a>(film: &'a Profile, i: usize, p: &Params, cloud_um: f64) -> Option<halo::Optics<'a>> {
    let l = &film.layers[i];
    Some(halo::Optics {
        base: film.base.as_ref()?,
        density: l.back_density,
        halation: Some(l.halation * p.halation),
        cycles: &film.mtf_cycles,
        mtf: &l.mtf,
        cloud_um,
    })
}

fn incident<'a>(table: &'a [[f32; 3]], v: View<'a>, p: &Params) -> impl IndexedParallelIterator<Item = [f32; 3]> + 'a {
    let boost = (2f32).powf(p.recover as f32) - 1.0;
    let light = if p.neutral_light { v.light } else { [1.0; 3] };
    let strength = p.effective_black_mist_strength();
    // Scatter only bright scene light. Scale all channels by the same soft knee
    // so coloured reflections keep their hue. Radius follows the uncropped frame.
    let highlights = |rgb: [f32; 3]| {
        let peak = rgb.into_iter().fold(0.0, f32::max);
        // Input is linear. Start gradually near middle grey so neon and
        // reflections well below digital clipping can still diffuse.
        let above = (peak - 0.15).max(0.0);
        let share = above / (above + 0.14);
        rgb.map(|v| v.max(0.0) * share * share)
    };
    let glow: Option<[halo::Glow; 3]> = (strength > 0.0).then(|| {
        let sigma = 16.5 / v.px_um_per_mm;
        std::array::from_fn(|channel| {
            halo::Glow::new(v.w, v.h, sigma, |i| highlights(v.rgb[i])[channel])
        })
    });
    v.rgb.par_iter().enumerate().map(move |(i, &c)| {
        // How full the fullest camera channel was. A red lamp clips long before its scene colour looks bright.
        let fill = v.channels.iter().map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2]).fold(0.0, f32::max);
        let c: [f32; 3] = std::array::from_fn(|k| c[k].max(0.0) / light[k]);
        let t = ((fill / v.clip - 0.6) / 0.4).clamp(0.0, 1.0);
        let g = 1.0 + boost * (t * t * (3.0 - 2.0 * t)).powi(2);
        let mut scene = c.map(|x| x * g);
        if let Some(glow) = &glow {
            let here = highlights(v.rgb[i]);
            for k in 0..3 {
                let delta = glow[k].at(i % v.w, i / v.w) - here[k];
                let gain = if delta < 0.0 { strength.min(1.0) } else { strength };
                scene[k] += gain * delta / (light[k] * (1.0 + delta.abs()));
            }
        }
        upsample::lookup(table, scene)
    })
}

/// Layer interaction (4.4): the log exposure at which each layer effectively develops.
fn latent(film: &Profile, m: &Material, e: &[Vec<f32>], v: View, p: &Params, px: f64) -> Vec<Vec<f32>> {
    let off = (m.h0 + STOP * p.ev - MID.log10()) as f32;
    let log = |e: f32| e.max(1e-6).log10() + off;
    let couple = m.m.iter().flatten().any(|v| *v != 0.0);
    let inhibitor: Vec<Vec<f32>> = if couple {
        (0..m.n)
            .map(|j| {
                let mut d: Vec<f32> = e[j].par_iter().map(|e| m.p[j].at(log(*e))).collect();
                let spread = film.coupling.spread as f32;
                let here = if spread < 1.0 { d.clone() } else { Vec::new() };
                gaussian(&mut d, v.w, v.h, film.coupling.sigma_um / px);
                // Part of the interaction acts on the spot, the rest reaches as far as the inhibitor wanders.
                d.iter_mut().zip(&here).for_each(|(d, h)| *d = spread * *d + (1.0 - spread) * h);
                d
            })
            .collect()
    } else {
        Vec::new()
    };
    (0..m.n)
        .map(|i| {
            let w: [f32; 3] = std::array::from_fn(|j| m.m[i][j] as f32);
            let held = |k: usize| inhibitor.iter().zip(w).map(|(d, w)| w * d[k]).sum::<f32>();
            e[i].par_iter().enumerate().map(|(k, e)| m.eff[i].at(log(*e) - held(k))).collect()
        })
        .collect()
}

/// Development with layer interaction and grain (4.4, 4.5). Returns dye amounts.
fn develop(film: &Profile, b: &Baked, e: &[Vec<f32>], v: View, p: &Params, px: f64) -> Vec<Vec<f32>> {
    let m = &b.film;
    let cloud = crystals::cloud(m, film);
    latent(film, m, e, v, p, px)
        .into_iter()
        .enumerate()
        .map(|(i, h)| {
            let grain = p.grain > 0.0 && film.grain.is_some();
            let noise = if grain {
                let mut z: Vec<f32> =
                    (0..v.w * v.h).into_par_iter().map(|k| normal((v.x0 + k % v.w) as u32, (v.y0 + k / v.w) as u32, i as u32, p.seed)).collect();
                sampled(&mut z, v.w, v.h, grain_spread(px, cloud[i]));
                z
            } else {
                Vec::new()
            };
            // ponytail: normal approximation of the crystal counts, good above about 20 crystals per pixel. render_crystals() draws real counts.
            let amp = (p.grain / px) as f32;
            h.par_iter()
                .enumerate()
                .map(|(k, h)| {
                    let d = m.dye_amount(i, m.p[i].at(*h));
                    // Not limited to 0: clear film has its own fog, which varies both ways.
                    if grain { d + amp * m.grain[i].at(*h).max(0.0).sqrt() * noise[k] } else { d }
                })
                .collect()
        })
        .collect()
}

/// Blur, in pixels, that gives white noise the grain's strength in pixels of `px` um: each averages over dye clouds of width `cloud` um, and
/// neighbours share clouds. Over larger areas the strength stays the published one.
pub fn grain_spread(px: f64, cloud: f64) -> f64 {
    let r = cloud.max(1e-3) / px;
    // Variance left in a pixel's average, per axis.
    let left = 2.0 * cdf(std::f64::consts::FRAC_1_SQRT_2 / r) - 1.0 - 2.0 * r / std::f64::consts::PI.sqrt() * -(-0.25 / (r * r)).exp_m1();
    let wide = 0.5 / (std::f64::consts::PI.sqrt() * left.max(1e-9));
    if wide > 2.0 {
        return wide;
    }
    // Variance left by a sampled Gaussian of width b.
    let energy = |b: f64| {
        let (sum, squares) = (1..=10).map(|k| (-0.5 * (k as f64 / b).powi(2)).exp()).fold((1.0, 1.0), |(s, q), w| (s + 2.0 * w, q + 2.0 * w * w));
        squares / (sum * sum)
    };
    let (mut low, mut high) = (0.1, 2.5);
    for _ in 0..30 {
        let b = (low + high) / 2.0;
        if energy(b) > left { low = b } else { high = b }
    }
    (low + high) / 2.0
}

/// Standard normal value fixed to a place on the film, so grain stands still when panning and exports repeat exactly.
fn normal(x: u32, y: u32, layer: u32, seed: u32) -> f32 {
    // Older saved seeds can occupy the layer bits (including signed Android
    // seeds). Keep the original stream for ordinary seeds, and move just the
    // overlapping bits above the seed so two emulsions never share a stream.
    let overlap = seed & (3 << 20);
    let stream = u64::from(seed ^ overlap) | (u64::from(layer) << 20) | (u64::from(overlap) << 12);
    let mut z = ((x as u64) << 32 | y as u64) ^ stream.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = || {
        z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut r = z;
        r = (r ^ (r >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        r = (r ^ (r >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        r ^ (r >> 31)
    };
    next();
    let r = next();
    let u = ((r >> 32) as f32 + 0.5) / 4_294_967_296.0;
    let v = (r as u32) as f32 / 4_294_967_296.0;
    (-2.0 * u.max(1e-10).ln()).sqrt() * (std::f32::consts::TAU * v).cos()
}

#[cfg(test)]
mod tests {
    use super::normal;

    #[test]
    fn layer_noise_stays_independent_for_saved_seeds() {
        for seed in [1, 1 << 20, 2 << 20, u32::MAX] {
            for (a, b) in [(0, 1), (0, 2), (1, 2)] {
                let cross: f32 = (0..4096).map(|x| normal(x, 0, a, seed) * normal(x, 0, b, seed)).sum();
                assert!((cross / 4096.0).abs() < 0.07);
            }
        }
    }
}
