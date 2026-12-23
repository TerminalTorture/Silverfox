//! Everything slow, off the window's thread: opening photos, preparing the film, thumbnails, exports. Results come back as `News`.
//! Jobs that follow a control only ever run the newest request.

use crate::film::Plate;
use eframe::egui::Context;
use half::f16;
use silverfox_core::{
    Crystals, Library, Live, Params, Photo, Renderer,
    bake::Space,
    export,
    render::render_crystals,
    spectra::{REC2020, SRGB, inv, mul, rgb_to_xyz},
    tables::{Exposed, Tables},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

/// Long side of the photo the window works with, of its copy while a control moves, and of the one the tooltips use.
// ponytail: above 100 % of this size the photo gets soft. Upgrade: a full-resolution cut-out of the view, as the prototype had.
const PREVIEW: usize = 2560;
const QUICK: usize = 900;
/// Thumbnails, in pixels. Shown at 64 points.
pub const THUMB: usize = 128;

/// An opened photo. The full file is read again for exports, so that it does not stay in memory.
pub struct Negative {
    pub path: PathBuf,
    pub name: String,
    /// Long side of the file in pixels.
    pub full: usize,
    pub raw: bool,
    pub meter: f64,
    base: Arc<Photo>,
    quick: Arc<Photo>,
    square: Photo,
    pub turn: u64,
}

pub enum News {
    Opened(Arc<Negative>, Plate<u8>),
    Failed,
    /// The film for these settings, and the light on it if that has changed.
    Film { turn: u64, light: Option<(Plate<f16>, (f64, f64))>, tables: Arc<Tables> },
    FilmFailed(String),
    /// For questions about single crystals.
    Live { turn: u64, set: Params, live: Arc<Live> },
    Thumb { turn: u64, film: String, rgba: Vec<u8> },
    Progress(f32),
    Exported(Result<PathBuf, String>),
}

#[derive(Clone)]
struct Order {
    photo: Arc<Negative>,
    set: Params,
    quick: bool,
}

/// Holds one request; a newer one replaces it.
struct Tray<T>(Mutex<Option<T>>, Condvar);

impl<T> Tray<T> {
    fn new() -> Arc<Tray<T>> {
        Arc::new(Tray(Mutex::new(None), Condvar::new()))
    }

    fn lock(&self) -> MutexGuard<'_, Option<T>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, v: T) {
        *self.lock() = Some(v);
        self.1.notify_one();
    }

    fn take(&self) -> T {
        let mut slot = self.lock();
        loop {
            if let Some(v) = slot.take() {
                return v;
            }
            slot = self.1.wait(slot).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

pub struct Desk {
    pub lib: Arc<Library>,
    pub news: Receiver<News>,
    tell: Teller,
    film: Arc<Tray<Order>>,
    live: Arc<Tray<Order>>,
    /// Counts opened photos, so that late results for an older one can be told apart.
    turn: Arc<AtomicU64>,
}

/// Sends news and wakes the window.
#[derive(Clone)]
struct Teller(Sender<News>, Context);

impl Teller {
    fn say(&self, n: News) {
        // The window may be closing; then nobody needs to know.
        let _ = self.0.send(n);
        self.1.request_repaint();
    }
}

impl Desk {
    pub fn new(ctx: &Context, lib: Library) -> Desk {
        let (send, news) = channel();
        let desk = Desk { lib: Arc::new(lib), news, tell: Teller(send, ctx.clone()), film: Tray::new(), live: Tray::new(), turn: Arc::default() };
        let (lib, tell, tray) = (desk.lib.clone(), desk.tell.clone(), desk.film.clone());
        thread::spawn(move || develop(&lib, &tell, &tray));
        let (lib, tell, tray) = (desk.lib.clone(), desk.tell.clone(), desk.live.clone());
        thread::spawn(move || {
            loop {
                let o = tray.take();
                if let Ok(live) = Live::new(&lib, &o.photo.quick, &o.set) {
                    tell.say(News::Live { turn: o.photo.turn, set: o.set, live: Arc::new(live) });
                }
            }
        });
        desk
    }

    pub fn open(&self, path: PathBuf) {
        let turn = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let (tell, now) = (self.tell.clone(), self.turn.clone());
        thread::spawn(move || match read(&path, turn) {
            // Another photo was opened meanwhile.
            _ if now.load(Ordering::Relaxed) != turn => {}
            Ok((n, plate)) => tell.say(News::Opened(Arc::new(n), plate)),
            Err(_) => tell.say(News::Failed),
        });
    }

    /// `quick`: a control is still moving, so a smaller photo will do.
    pub fn develop(&self, photo: &Arc<Negative>, set: &Params, quick: bool) {
        self.film.put(Order { photo: photo.clone(), set: set.clone(), quick });
    }

    pub fn look_closely(&self, photo: &Arc<Negative>, set: &Params) {
        self.live.put(Order { photo: photo.clone(), set: set.clone(), quick: false });
    }

    /// One small picture per film, in the order given.
    pub fn thumbs(&self, photo: &Arc<Negative>, set: Params, films: Vec<String>) {
        let (lib, tell, now, photo) = (self.lib.clone(), self.tell.clone(), self.turn.clone(), photo.clone());
        thread::spawn(move || {
            let mut r = Renderer::new();
            for film in films {
                if now.load(Ordering::Relaxed) != photo.turn {
                    return;
                }
                let p = Params { film: film.clone(), recover: set.recover, grain: 0.0, halation: 0.0, ..Params::default() };
                if let Ok(f) = r.render(&lib, photo.square.view(), &p, Space::Srgb) {
                    let rgba = f.rgb.iter().enumerate().flat_map(|(i, c)| thumb_pixel(c, i % f.w, i / f.w, f.w, f.h)).collect();
                    tell.say(News::Thumb { turn: photo.turn, film, rgba });
                }
            }
        });
    }

    pub fn export(&self, photo: &Arc<Negative>, set: &Params, to: PathBuf, space: Space, every_crystal: bool, width: Option<usize>) {
        let (lib, tell, from, set) = (self.lib.clone(), self.tell.clone(), photo.path.clone(), set.clone());
        thread::spawn(move || {
            let done = || -> Result<PathBuf, String> {
                let photo = Photo::load(&from)?;
                let frame = if every_crystal {
                    let last = Mutex::new(Instant::now());
                    let progress = |done: f64| {
                        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
                        if last.elapsed() > Duration::from_millis(250) {
                            *last = Instant::now();
                            tell.say(News::Progress(done as f32));
                        }
                    };
                    render_crystals(&lib, photo.view(), &set, space, &Crystals::default(), &progress)?.0
                } else {
                    let photo = match width {
                        Some(width) => photo.resized(width),
                        None => photo,
                    };
                    silverfox_core::render::render_once(&lib, photo, &set, space)?
                };
                export::save(&to, &frame, space, 95)?;
                Ok(to)
            };
            tell.say(News::Exported(done()));
        });
    }
}

/// Prepares the film for the newest settings, over and over.
fn develop(lib: &Library, tell: &Teller, tray: &Tray<Order>) {
    let mut have: Option<(String, bool, Exposed)> = None;
    loop {
        let Order { photo, set: p, quick } = tray.take();
        // What the light on the film depends on.
        let key = format!("{} {} {} {:?} {} {} {} {:?}", photo.turn, p.film, p.frame_mm, p.filter, p.recover, p.halation, p.neutral_light, p.black_mist);
        let stale = have.as_ref().is_none_or(|(k, rough, _)| *k != key || (*rough && !quick));
        if stale {
            have = None;
            match Exposed::new(lib, if quick { &photo.quick } else { &photo.base }, &p) {
                Ok(e) => have = Some((key, quick, e)),
                Err(e) => {
                    tell.say(News::FilmFailed(e));
                    continue;
                }
            }
        }
        let Some((_, _, e)) = &have else { continue };
        match Tables::new(lib, e, &p) {
            Ok(t) => {
                let light = stale.then(|| (Plate::light(e), e.frame_um));
                tell.say(News::Film { turn: photo.turn, light, tables: Arc::new(t) });
            }
            Err(e) => tell.say(News::FilmFailed(e)),
        }
    }
}

fn read(path: &Path, turn: u64) -> Result<(Negative, Plate<u8>), String> {
    let photo = Photo::load(path)?;
    let full = photo.w.max(photo.h);
    let (raw, meter) = (photo.raw, photo.metered_ev());
    let base = photo.resized(PREVIEW);
    drop(photo);
    let quick = base.resized(QUICK);
    // The upper middle of an upright photo is where faces are.
    let side = quick.w.min(quick.h);
    let (x, y) = ((quick.w - side) / 2, if quick.h > quick.w { (quick.h - side) / 4 } else { (quick.h - side) / 2 });
    let square = quick.crop(x, y, side, side).resized(THUMB);
    let to_screen = mul(&inv(&rgb_to_xyz(&SRGB)), &rgb_to_xyz(&REC2020));
    let rgba = base
        .rgb
        .iter()
        .map(|c| {
            let v = |i: usize| encode((0..3).map(|k| to_screen[i][k] as f32 * c[k]).sum());
            [v(0), v(1), v(2), 255]
        })
        .collect();
    let plate = Plate::photo(base.w, base.h, rgba);
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok((Negative { path: path.to_owned(), name, full, raw, meter, base: Arc::new(base), quick: Arc::new(quick), square, turn }, plate))
}

fn encode(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let e = if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    (e * 255.0 + 0.5) as u8
}

/// The thumbnail's squircle is cut into the picture itself: corners fade out.
fn thumb_pixel(c: &[f32; 3], x: usize, y: usize, w: usize, h: usize) -> [u8; 4] {
    let corner = 16.0 * w as f32 / 64.0;
    let away = |v: usize, n: usize| ((v as f32 + 0.5 - n as f32 / 2.0).abs() - n as f32 / 2.0 + corner).max(0.0);
    let d = (away(x, w).powi(4) + away(y, h).powi(4)).powf(0.25) - corner;
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [b(c[0]), b(c[1]), b(c[2]), b(0.5 - d)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_request_wins() {
        let t = Tray::new();
        (1..=3).for_each(|v| t.put(v));
        assert_eq!(t.take(), 3);
        assert!(t.lock().is_none());
    }

    #[test]
    fn thumbnails_have_soft_corners_only() {
        let at = |x, y| thumb_pixel(&[1.0; 3], x, y, THUMB, THUMB)[3];
        assert_eq!((at(0, 0), at(64, 0), at(64, 64)), (0, 255, 255));
    }
}
