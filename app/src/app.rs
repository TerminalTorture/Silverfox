//! The window: where everything lies and what it does. The settings are the engine's `Params`, field for field.

use crate::{
    camera::Camera,
    film::{Film, Shot},
    kit::{DARK, Face, Kit, Range, SILVER, Theme},
    moment::{Moment, Stage, moment, stages},
    skin::{Ink, Slab},
    words::{Ctl, EN, FILTERS, KO, Words, stage},
    work::{Desk, Negative, News, THUMB},
};
use eframe::{
    egui::{
        self, Align2, ColorImage, CursorIcon, Id, Key, Pos2, Rect, Role, Sense, Stroke, TextureHandle, TextureId, TextureOptions, Ui, ViewportCommand, WidgetInfo, pos2,
        vec2,
    },
    egui_wgpu::RenderState,
};
use silverfox_core::{
    Agitation, BlackMist, Filter, Lab, Library, Live, Params, PrintLight, Profile,
    bake::Space,
    live::Crystal,
    profile::Polarity,
    render::print_for,
    tables::Tables,
};
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

const PAD: f32 = 24.0;
const HEAD: f32 = 80.0;
const FOOT: f32 = 248.0;
const SIDE: f32 = 340.0;
/// Seconds the whole timeline takes to play.
const PLAY: f32 = 22.0;
/// Views narrower than this, in um, show single crystals well enough for the tools that go with them.
const DEEP: f64 = 170.0;

#[derive(Clone, PartialEq)]
enum Menu {
    None,
    Photo,
    Export,
    /// The choices of a control, below this place.
    Pick(Ctl, Rect),
}

/// What a control does to the settings.
enum Act {
    Set(Ctl, f64),
    Choose(Ctl, usize),
    Middle(Ctl),
    Reset(Ctl),
    Open(Ctl, Rect),
}

enum Kind {
    Dial { n: Range, tick: f64, number: f64, plus: bool, blank: bool },
    Fader(Range),
    Pick(String),
    Chips { names: Vec<(String, bool)>, at: Option<usize> },
}

struct Item {
    id: Ctl,
    kind: Kind,
    text: String,
    moved: bool,
}

impl Item {
    fn height(&self) -> f32 {
        24.0 + match self.kind {
            Kind::Dial { .. } => 176.0,
            Kind::Fader(_) => 32.0,
            Kind::Pick(_) => 42.0,
            Kind::Chips { .. } => 44.0,
        }
    }
}

pub struct App {
    desk: Desk,
    film: Option<Film>,
    ko: bool,
    dark: bool,
    panel: usize,
    group: usize,
    menu: Menu,
    /// The control the explanation is about.
    tip: Ctl,
    photo: Option<Arc<Negative>>,
    opening: bool,
    set: Params,
    /// Settings the film on screen was asked for with, and whether for a moving control.
    sent: Option<(Params, bool)>,
    tables: Option<Arc<Tables>>,
    camera: Option<Camera>,
    frame_um: (f64, f64),
    /// From exposure (0) to the finished picture (1).
    time: f32,
    playing: bool,
    /// Held zoom key: 1 in, -1 out.
    zooming: f64,
    side: bool,
    only: Option<usize>,
    original: bool,
    seen: [Option<Shot>; 2],
    pictures: [Option<TextureId>; 2],
    thumbs: HashMap<String, TextureHandle>,
    strip: f32,
    /// Bring the chosen film into view.
    reveal: bool,
    scroll: f32,
    live: Option<(Params, Arc<Live>)>,
    live_asked: Option<Params>,
    /// Starting minutes of the crystals around a place, for the readout.
    sample: Option<((i64, i64), Vec<Option<f64>>)>,
    toast: Option<(String, f64)>,
    exporting: Option<f32>,
    format: usize,
    every: bool,
    smaller: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, gpu: Option<&RenderState>, lib: Library, open: Option<PathBuf>) -> App {
        let film = ["kodak_portra_400"].iter().find(|id| lib.find(id).is_some()).map(|id| id.to_string()).or_else(|| lib.films.first().map(|f| f.id.clone()));
        let desk = Desk::new(ctx, lib);
        let opening = open.is_some();
        if let Some(path) = open {
            desk.open(path);
        }
        App {
            desk,
            film: gpu.map(Film::new),
            ko: false,
            dark: false,
            panel: 0,
            group: 0,
            menu: Menu::None,
            tip: Ctl::Ev,
            photo: None,
            opening,
            set: Params { film: film.unwrap_or_default(), ..Params::default() },
            sent: None,
            tables: None,
            camera: None,
            frame_um: (36000.0, 24000.0),
            time: 1.0,
            playing: false,
            zooming: 0.0,
            side: false,
            only: None,
            original: false,
            seen: [None; 2],
            pictures: [None; 2],
            thumbs: HashMap::new(),
            strip: 0.0,
            reveal: true,
            scroll: 0.0,
            live: None,
            live_asked: None,
            sample: None,
            toast: None,
            exporting: None,
            format: 0,
            every: false,
            smaller: false,
        }
    }

    fn words(&self) -> &'static Words {
        if self.ko { &KO } else { &EN }
    }

    fn theme(&self) -> &'static Theme {
        if self.dark { &DARK } else { &SILVER }
    }

    fn profile(&self) -> Option<&Profile> {
        self.desk.lib.films.iter().find(|f| f.id == self.set.film)
    }

    fn open(&mut self, path: PathBuf) {
        self.opening = true;
        self.desk.open(path);
    }

    fn choose_photo(&mut self) {
        let raw = ["dng", "nef", "nrw", "arw", "cr2", "cr3", "raf", "rw2", "orf", "pef", "srw", "3fr", "iiq", "jpg", "jpeg", "png", "tif", "tiff"];
        if let Some(path) = rfd::FileDialog::new().add_filter("RAW, JPEG, PNG, TIFF", &raw).pick_file() {
            self.open(path);
        }
    }

    fn say(&mut self, ctx: &egui::Context, s: String) {
        self.toast = Some((s, ctx.input(|i| i.time) + 3.2));
    }

    /// Highlight recovery of a fresh photo: finished pictures have lost more of their lights than RAW files.
    fn usual_recovery(&self) -> f64 {
        if self.photo.as_ref().is_some_and(|p| p.raw) { 0.0 } else { 1.0 }
    }

    fn hear(&mut self, ctx: &egui::Context) {
        while let Ok(n) = self.desk.news.try_recv() {
            match n {
                News::Opened(photo, plate) => {
                    self.opening = false;
                    if let Some(f) = &mut self.film {
                        f.set_photo(&plate);
                    }
                    (self.tables, self.camera, self.sent, self.live, self.live_asked, self.sample) = (None, None, None, None, None, None);
                    (self.seen, self.pictures) = ([None; 2], [None; 2]);
                    (self.time, self.playing, self.side) = (1.0, false, false);
                    self.thumbs.clear();
                    if self.set.print_light == PrintLight::Camera && !photo.raw {
                        self.set.print_light = PrintLight::Daylight;
                    }
                    self.photo = Some(photo.clone());
                    self.set.recover = self.usual_recovery();
                    ctx.send_viewport_cmd(ViewportCommand::Title(format!("{} - Silverfox", photo.name)));
                    // The films in sight first.
                    let mut films: Vec<(usize, String)> = self.desk.lib.films.iter().map(|f| (group(f), f.id.clone())).collect();
                    films.sort_by_key(|f| f.0);
                    self.desk.thumbs(&photo, self.set.clone(), films.into_iter().map(|f| f.1).collect());
                }
                News::Failed => {
                    self.opening = false;
                    self.say(ctx, self.words().bad_file.into());
                }
                News::Film { turn, light, tables } if self.photo.as_ref().is_some_and(|p| p.turn == turn) => {
                    let Some(f) = &mut self.film else { continue };
                    if let Some((plate, frame)) = light {
                        f.set_light(&plate, frame);
                        self.frame_um = frame;
                    }
                    f.set_tables(tables.clone());
                    self.tables = Some(tables);
                    self.seen = [None; 2];
                }
                News::FilmFailed(e) => self.say(ctx, e),
                News::Live { turn, set, live } if self.photo.as_ref().is_some_and(|p| p.turn == turn) => {
                    (self.live, self.sample) = (Some((set, live)), None);
                }
                News::Thumb { turn, film, rgba } if self.photo.as_ref().is_some_and(|p| p.turn == turn) && rgba.len() == THUMB * THUMB * 4 => {
                    let image = ColorImage::from_rgba_unmultiplied([THUMB, THUMB], &rgba);
                    let t = ctx.load_texture(format!("film {film}"), image, TextureOptions::LINEAR);
                    self.thumbs.insert(film, t);
                }
                News::Progress(v) => self.exporting = Some(v),
                News::Exported(r) => {
                    self.exporting = None;
                    let s = match r {
                        Ok(p) => format!("{}{}", self.words().saved, p.file_name().unwrap_or_default().to_string_lossy()),
                        Err(e) => format!("{}: {e}", self.words().save_fail),
                    };
                    self.say(ctx, s);
                }
                // Late results for an older photo.
                News::Film { .. } | News::Live { .. } | News::Thumb { .. } => {}
            }
        }
    }

    // ---- settings

    fn items(&self, f: &Profile) -> [Vec<Item>; 3] {
        let (s, w, ko) = (&self.set, self.words(), self.ko);
        let one = |v: f64| format!("{v:.1}");
        let range = |v, def, min, max, step| Range { v, def, min, max, step };
        let fader = |id, n: Range, text: String| Item { id, moved: n.moved(), text, kind: Kind::Fader(n) };
        let pick = |id, name: String| Item { id, kind: Kind::Pick(name), text: String::new(), moved: false };
        let chips = |id, names: Vec<(String, bool)>, at| Item { id, kind: Kind::Chips { names, at }, text: String::new(), moved: false };

        let ev = range(s.ev, 0.0, -3.0, 3.0, 1.0 / 3.0);
        let camera = vec![
            Item { id: Ctl::Ev, moved: ev.moved(), text: format!("{} EV", signed(s.ev, 1)), kind: Kind::Dial { n: ev, tick: 1.0 / 3.0, number: 1.0, plus: true, blank: false } },
            fader(Ctl::Recover, range(s.recover, self.usual_recovery(), 0.0, 5.0, 0.5), format!("{:.1} EV", s.recover)),
            chips(
                Ctl::BlackMist,
                (if ko { ["끔", "약하게", "보통", "강하게"] } else { ["Off", "Subtle", "Medium", "Strong"] })
                    .map(|name| (name.to_string(), true)).to_vec(),
                Some(s.black_mist as usize),
            ),
            pick(Ctl::Filter, FILTERS[Filter::ALL.iter().position(|x| *x == s.filter).unwrap_or(0)][ko as usize].into()),
            chips(
                Ctl::Frame,
                ["35 mm", "6 × 6", "4 × 5"].map(|n| (n.to_string(), true)).to_vec(),
                FRAMES.iter().position(|v| (v - s.frame_mm).abs() < 1e-6),
            ),
        ];

        let mut film = Vec::new();
        let own = !s.lab.by_the_book();
        if f.developments.len() > 1 {
            let mut names: Vec<(String, bool)> = f.developments.iter().map(|d| (short(&d.name, ko), true)).collect();
            if own {
                names.push((w.own.into(), true));
            }
            let at = if own { names.len() - 1 } else { s.development };
            film.push(chips(Ctl::Development, names, Some(at)));
        }
        if let Some(b) = f.baths.get(s.lab.bath) {
            let top = (b.minutes * 10.0).round() / 4.0;
            let (min, max) = (((b.minutes * 2.0).round() / 4.0).max(1.0), top.ceil());
            let number = [1.0, 2.0, 3.0, 5.0].into_iter().find(|n| (max - min) / n < 8.0).unwrap_or(10.0);
            let n = range(s.lab.minutes.unwrap_or(b.minutes), b.minutes, min, max, 0.25);
            let blank = !own && s.development > 0;
            let text = if blank { short(&f.developments[s.development.min(f.developments.len() - 1)].name, ko) } else { clock(n.v) };
            film.push(Item { id: Ctl::Minutes, moved: n.moved(), text, kind: Kind::Dial { n, tick: if number > 1.0 { 1.0 } else { 0.5 }, number, plus: false, blank } });
            if f.baths.len() > 1 {
                film.push(pick(Ctl::Bath, bath_name(b, ko)));
            }
            let v = s.lab.celsius.unwrap_or(b.celsius);
            film.push(fader(Ctl::Celsius, range(v, b.celsius, b.celsius - 6.0, b.celsius + 8.0, 0.5), format!("{v:.1} °C")));
            let names = if ko { ["약하게", "표준", "연속"] } else { ["Gentle", "Normal", "Continuous"] };
            film.push(chips(Ctl::Agitation, names.map(|n| (n.to_string(), true)).to_vec(), AGITATIONS.iter().position(|a| *a == s.lab.agitation)));
        }
        film.push(fader(Ctl::Grain, range(s.grain, 1.0, 0.0, 2.0, 0.1), one(s.grain)));
        film.push(fader(Ctl::Halation, range(s.halation, 1.0, 0.0, 3.0, 0.1), one(s.halation)));
        if !f.is_bw() {
            film.push(fader(Ctl::Interaction, range(s.interaction, 1.0, 0.0, 2.0, 0.1), one(s.interaction)));
        }

        let mut print = Vec::new();
        if let Ok(Some(q)) = print_for(&self.desk.lib, f, s) {
            let n = range(s.brightness, 0.0, -2.0, 2.0, 0.1);
            print.push(Item { id: Ctl::Brightness, moved: n.moved(), text: signed(s.brightness, 1), kind: Kind::Dial { n, tick: 0.25, number: 1.0, plus: true, blank: false } });
            if self.desk.lib.prints_for(f).len() > 1 {
                print.push(pick(Ctl::Print, full_name(q)));
            }
            if q.developments.len() > 1 {
                let order = grades(q);
                let names = order.iter().map(|k| (q.developments[*k].name.replace("Grade ", ""), true)).collect();
                print.push(chips(Ctl::Grade, names, order.iter().position(|k| *k == s.grade)));
            }
            if f.balance_illuminant != "D55" {
                let names = if ko { ["주광", "3200 K", "촬영 때"] } else { ["Daylight", "3200 K", "As shot"] };
                let raw = self.photo.as_ref().is_some_and(|p| p.raw);
                let names = names.iter().enumerate().map(|(i, n)| (n.to_string(), i < 2 || raw)).collect();
                print.push(chips(Ctl::PrintLight, names, LIGHTS.iter().position(|l| *l == s.print_light)));
            }
            if !f.is_bw() {
                print.push(fader(Ctl::Yellow, range(s.yellow, 0.0, -40.0, 40.0, 1.0), signed(s.yellow, 0)));
                print.push(fader(Ctl::Magenta, range(s.magenta, 0.0, -40.0, 40.0, 1.0), signed(s.magenta, 0)));
            }
        }
        [camera, film, print]
    }

    /// Names in a control's list, and which one is chosen.
    fn choices(&self, c: Ctl) -> (Vec<String>, usize) {
        let Some(f) = self.profile() else { return (Vec::new(), 0) };
        match c {
            Ctl::Filter => (FILTERS.iter().map(|n| n[self.ko as usize].to_string()).collect(), Filter::ALL.iter().position(|x| *x == self.set.filter).unwrap_or(0)),
            Ctl::Bath => (f.baths.iter().map(|b| bath_name(b, self.ko)).collect(), self.set.lab.bath),
            Ctl::Print => {
                let all = self.desk.lib.prints_for(f);
                let now = print_for(&self.desk.lib, f, &self.set).ok().flatten().map(|p| p.id.clone());
                (all.iter().map(|p| full_name(p)).collect(), all.iter().position(|p| Some(&p.id) == now.as_ref()).unwrap_or(0))
            }
            _ => (Vec::new(), 0),
        }
    }

    fn act(&mut self, a: Act) {
        let bath = self.profile().and_then(|f| f.baths.get(self.set.lab.bath)).map(|b| (b.minutes, b.celsius));
        let usual = self.usual_recovery();
        let unless = |v: f64, usual: Option<f64>| usual.is_none_or(|u| (v - u).abs() > 1e-6).then_some(v);
        let s = &mut self.set;
        match a {
            Act::Set(c, v) => match c {
                Ctl::Ev => s.ev = v,
                Ctl::Recover => s.recover = v,
                Ctl::Minutes => s.lab.minutes = unless(v, bath.map(|b| b.0)),
                Ctl::Celsius => s.lab.celsius = unless(v, bath.map(|b| b.1)),
                Ctl::Grain => s.grain = v,
                Ctl::Halation => s.halation = v,
                Ctl::Interaction => s.interaction = v,
                // To the tenth, so that going back ends exactly at 0.
                Ctl::Brightness => s.brightness = (v * 10.0).round() / 10.0,
                Ctl::Yellow => s.yellow = v.round(),
                Ctl::Magenta => s.magenta = v.round(),
                _ => {}
            },
            Act::Reset(c) => match c {
                Ctl::Ev => s.ev = 0.0,
                Ctl::Recover => s.recover = usual,
                Ctl::Minutes => s.lab.minutes = None,
                Ctl::Celsius => s.lab.celsius = None,
                Ctl::Grain => s.grain = 1.0,
                Ctl::Halation => s.halation = 1.0,
                Ctl::Interaction => s.interaction = 1.0,
                Ctl::Brightness => s.brightness = 0.0,
                Ctl::Yellow => s.yellow = 0.0,
                Ctl::Magenta => s.magenta = 0.0,
                _ => {}
            },
            Act::Middle(c) => match c {
                Ctl::Ev => s.ev = (self.photo.as_ref().map_or(0.0, |p| p.meter) * 3.0).round().clamp(-9.0, 9.0) / 3.0,
                Ctl::Minutes => s.lab.minutes = None,
                Ctl::Brightness => s.auto_print = !s.auto_print,
                _ => {}
            },
            Act::Choose(c, i) => match c {
                Ctl::BlackMist => s.black_mist = BlackMist::ALL[i],
                Ctl::Filter => s.filter = Filter::ALL[i.min(Filter::ALL.len() - 1)],
                Ctl::Frame => s.frame_mm = FRAMES[i.min(2)],
                Ctl::Agitation => s.lab.agitation = AGITATIONS[i.min(2)],
                Ctl::Bath => s.lab = Lab { bath: i, ..Lab::default() },
                Ctl::PrintLight => s.print_light = LIGHTS[i.min(2)],
                Ctl::Development => {
                    // The last one may be "own", which is already chosen then.
                    let published = self.desk.lib.films.iter().find(|f| f.id == s.film).map_or(0, |f| f.developments.len());
                    if i < published {
                        (s.development, s.lab) = (i, Lab { bath: s.lab.bath, ..Lab::default() });
                    }
                }
                Ctl::Print => {
                    let id = self.desk.lib.films.iter().find(|f| f.id == s.film).and_then(|f| self.desk.lib.prints_for(f).get(i).map(|p| p.id.clone()));
                    (s.print, s.grade) = (id, 0);
                }
                Ctl::Grade => {
                    let f = self.desk.lib.films.iter().find(|f| f.id == s.film);
                    if let Some(k) = f.and_then(|f| print_for(&self.desk.lib, f, s).ok().flatten()).and_then(|q| grades(q).get(i).copied()) {
                        s.grade = k;
                    }
                }
                _ => {}
            },
            Act::Open(c, r) => self.menu = Menu::Pick(c, r),
        }
    }

    fn pick_film(&mut self, id: String) {
        (self.set.film, self.set.development, self.set.lab, self.set.grade) = (id, 0, Lab::default(), 0);
        self.reveal = true;
    }

    fn export_width(&self) -> Option<usize> {
        self.photo.as_ref().filter(|_| self.smaller).map(|photo| photo.full.div_ceil(2).min(4096))
    }

    /// The same settings for the command-line program.
    fn command(&self) -> String {
        let s = &self.set;
        let mut o = format!("silverfox-cli render \"{}\" \"out.jpg\" --film {}", self.photo.as_ref().map_or(String::new(), |p| p.path.display().to_string()), s.film);
        let mut add = |name: &str, v: f64, usual: f64| {
            if (v - usual).abs() > 1e-6 {
                o += &format!(" --{name} {}", (v * 1000.0).round() / 1000.0);
            }
        };
        if s.lab.by_the_book() {
            add("dev", s.development as f64, 0.0);
        } else {
            add("minutes", s.lab.minutes.unwrap_or(f64::MIN), f64::MIN);
            add("celsius", s.lab.celsius.unwrap_or(f64::MIN), f64::MIN);
        }
        add("developer", s.lab.bath as f64, 0.0);
        add("ev", s.ev, 0.0);
        add("recover", s.recover, self.usual_recovery());
        add("grain", s.grain, 1.0);
        add("halation", s.halation, 1.0);
        add("interaction", s.interaction, 1.0);
        add("grade", s.grade as f64, 0.0);
        add("brightness", s.brightness, 0.0);
        add("yellow", s.yellow, 0.0);
        add("magenta", s.magenta, 0.0);
        add("frame", s.frame_mm, 36.0);
        if s.lab.agitation != Agitation::Normal {
            o += &format!(" --agitation {:?}", s.lab.agitation);
        }
        if s.black_mist != BlackMist::Off {
            o += &format!(" --black-mist {:?}", s.black_mist);
        }
        if s.filter != Filter::None {
            o += &format!(" --filter {:?}", s.filter);
        }
        if s.print_light != PrintLight::Daylight {
            o += &format!(" --light {:?}", s.print_light);
        }
        if let Some(p) = &s.print {
            o += &format!(" --print {p}");
        }
        if !s.auto_print {
            o += " --fixed-print";
        }
        if self.every {
            o += " --crystals";
        } else if let Some(width) = self.export_width() {
            o += &format!(" --width {width}");
        }
        o
    }

    fn export(&mut self, ctx: &egui::Context) {
        let Some(photo) = self.photo.clone() else { return };
        let ext = if self.format == 2 { "tif" } else { "jpg" };
        let stem = photo.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let name = format!("{stem} {}.{ext}", self.profile().map_or("film", |f| &f.name));
        let mut dialog = rfd::FileDialog::new().set_file_name(name).add_filter(ext.to_uppercase(), &[ext]);
        if let Some(folder) = photo.path.parent() {
            dialog = dialog.set_directory(folder);
        }
        let Some(to) = dialog.save_file() else { return };
        if to == photo.path {
            // Never over the original.
            self.say(ctx, self.words().save_fail.into());
            return;
        }
        (self.menu, self.exporting) = (Menu::None, Some(0.0));
        self.desk.export(&photo, &self.set, to, if self.format == 1 { Space::DisplayP3 } else { Space::Srgb }, self.every, self.export_width());
    }

    // ---- the window

    fn header(&mut self, k: &mut Kit, full: Rect) {
        let w = self.words();
        let y = full.top() + (HEAD - 40.0) / 2.0;
        let wide = k.width(w.open, 15.0, true) + 36.0;
        let r = Rect::from_min_size(pos2(full.left() + PAD, y), vec2(wide, 40.0));
        if k.button(Id::new("open"), r, w.open, "", false, true, self.menu == Menu::Photo).clicked() {
            self.menu = if self.menu == Menu::Photo { Menu::None } else { Menu::Photo };
        }

        let (title, sub) = match (&self.photo, self.profile()) {
            (Some(_), Some(f)) => {
                let d = &f.developments[self.set.development.min(f.developments.len() - 1)];
                let iso = d.ei.or(f.iso).map_or(String::new(), |v| format!(", ISO {v}"));
                (clean(&f.name), format!("{}{iso}{}", f.maker, if f.quality == "sheet" { String::new() } else { format!(", {}", w.estimated) }))
            }
            _ => ("Silverfox".to_string(), w.none.to_string()),
        };
        let wide = (k.width(&title, 17.0, true).max(k.width(&sub, 13.0, false)) + 48.0).max(230.0);
        let r = Rect::from_center_size(pos2(full.center().x, y + 20.0), vec2(wide, 50.0));
        k.add(k.t.down(r, 13.0));
        k.text(r.center_top() + vec2(0.0, 7.0), Align2::CENTER_TOP, &title, 17.0, true, k.t.ink);
        k.text(r.center_bottom() - vec2(0.0, 6.0), Align2::CENTER_BOTTOM, &sub, 13.0, false, k.t.sub);

        if self.photo.is_none() {
            return;
        }
        let mut right = full.right() - PAD;
        let wide = k.width(w.export, 15.0, true) + 36.0;
        let r = Rect::from_min_size(pos2(right - wide, y), vec2(wide, 40.0));
        if k.button(Id::new("export"), r, w.export, "", true, true, self.menu == Menu::Export).clicked() {
            self.menu = if self.menu == Menu::Export { Menu::None } else { Menu::Export };
        }
        right = r.left() - 14.0;
        let wide = k.width(w.compare, 15.0, true) + 36.0;
        let r = Rect::from_min_size(pos2(right - wide, y), vec2(wide, 40.0));
        let held = k.button(Id::new("compare"), r, w.compare, "", false, true, self.original);
        self.original = held.is_pointer_button_down_on() || (held.has_focus() && k.ui.input(|i| i.key_down(Key::Space) || i.key_down(Key::Enter)));
        right = r.left() - 14.0;

        let r = Rect::from_min_size(pos2(right - 158.0, y), vec2(158.0, 40.0));
        k.add(k.t.down(r, 13.0));
        let (out, rest) = r.shrink(4.0).split_left_right_at_x(r.left() + 40.0);
        let (read, into) = rest.split_left_right_at_x(r.right() - 40.0);
        self.zooming = 0.0;
        for (area, way, says) in [(out, -1.0, w.zoom_out), (into, 1.0, w.zoom_in)] {
            let a = k.press(Id::new(says), area, true, Role::Button, says, None);
            let c = if a.hovered() { k.t.ink } else { k.t.sub };
            let stroke = Stroke::new(2.0, c.color());
            k.painter.line_segment([area.center() - vec2(5.0, 0.0), area.center() + vec2(5.0, 0.0)], stroke);
            if way > 0.0 {
                k.painter.line_segment([area.center() - vec2(0.0, 5.0), area.center() + vec2(0.0, 5.0)], stroke);
            }
            if a.is_pointer_button_down_on() {
                self.zooming = way;
            } else if a.clicked()
                && k.ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space))
                && let Some(c) = &mut self.camera
            {
                c.zoom(if way > 0.0 { 0.55 } else { 1.0 / 0.55 }, (0.0, 0.0));
            }
            a.on_hover_text(says);
        }
        let a = k.press(Id::new("fit"), read, true, Role::Button, w.fit, None);
        if a.clicked()
            && let Some(c) = &mut self.camera
        {
            c.fly_out(k.ui.input(|i| i.time));
        }
        let shown = self.camera.as_ref().map_or(String::new(), |c| {
            let percent = self.set.frame_mm * 1000.0 / self.photo.as_ref().map_or(3000, |p| p.full) as f64 / c.dot();
            match c.wide {
                _ if c.whole => w.fit.to_string(),
                _ if percent < 6.0 => format!("{:.0} %", percent * 100.0),
                v if v >= 1000.0 => format!("{:.1} mm", v / 1000.0),
                v => format!("{v:.0} µm"),
            }
        });
        k.text(read.center(), Align2::CENTER_CENTER, &shown, 15.0, true, k.t.ink);
        a.on_hover_text(w.fit);
    }

    /// The opening with the photo in it.
    fn well(&mut self, k: &mut Kit, r: Rect) {
        let (w, t, ui) = (self.words(), k.t, k.ui);
        let now = ui.input(|i| i.time);
        let dt = ui.input(|i| i.stable_dt).min(0.06);
        k.add(Slab::new(r, 28.0).fill(t.pit));

        let Some(f) = self.tables.clone() else {
            k.level = 1;
            k.add(t.well(r, 28.0));
            if self.photo.is_some() || self.opening {
                k.text(r.center(), Align2::CENTER_CENTER, w.opening, 15.0, false, t.sub);
            }
            k.level = 0;
            return;
        };
        let least = if f.watchable { 5.0 } else { 400.0 };
        let window = (r.width() as f64, r.height() as f64);
        let camera = self.camera.get_or_insert_with(|| Camera::new(self.frame_um, window));
        camera.fit_to(self.frame_um, window, least);

        // Wheel, drag, double click and the held zoom keys.
        let hand = ui.interact(r, Id::new("photo"), Sense::click_and_drag());
        hand.widget_info(|| WidgetInfo::labeled(Role::Image, true, w.alt));
        let spot = |p: Pos2| (((p.x - r.center().x) / r.width()) as f64, ((p.y - r.center().y) / r.width()) as f64);
        let mut moving = camera.step(now);
        if let Some(p) = hand.hover_pos() {
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            if wheel != 0.0 || pinch != 1.0 {
                camera.zoom((-wheel as f64 * 0.0075).exp() / pinch as f64, if self.side { (0.0, 0.0) } else { spot(p) });
            }
        }
        if self.zooming != 0.0 {
            camera.zoom((-self.zooming * dt as f64 / 0.62).exp(), (0.0, 0.0));
            moving = true;
        }
        if hand.dragged() {
            let d = hand.drag_delta();
            camera.stop();
            let dot = camera.dot();
            camera.place(camera.x - d.x as f64 * dot, camera.y - d.y as f64 * dot, if camera.whole { f64::MAX } else { camera.wide });
        }
        if hand.double_clicked()
            && let Some(p) = hand.interact_pointer_pos()
        {
            if camera.whole {
                let (at, s) = (camera.at(spot(p)), spot(p));
                let wide = window.0 * self.frame_um.0.max(self.frame_um.1) / self.photo.as_ref().map_or(3000, |p| p.full) as f64;
                camera.fly((at.0 - s.0 * wide, at.1 - s.1 * wide, wide), now);
            } else {
                camera.fly_out(now);
            }
            moving = true;
        }
        let hand = hand.on_hover_cursor(if ui.input(|i| i.pointer.primary_down()) { CursorIcon::Grabbing } else { CursorIcon::Grab });
        let camera = *camera;

        // Time.
        if self.playing {
            self.time = (self.time + dt / PLAY).min(1.0);
            self.playing = self.time < 1.0;
            moving = true;
        }
        if moving {
            ui.ctx().request_repaint();
        }
        let deep = f.watchable && camera.wide < DEEP;
        if !deep {
            self.side = false;
        }

        // The picture, and the map once the view is a part of it. Only drawn again when something has changed.
        let m = moment(self.time, &f);
        let scale = ui.ctx().pixels_per_point().min(1.5);
        let plain = [t.pit.0[0], t.pit.0[1], t.pit.0[2]];
        let view = (camera.x, camera.y, camera.wide);
        let size = |r: Rect| (((r.width() * scale).round() as u32).max(16), ((r.height() * scale).round() as u32).max(16));
        let shot = Shot { view, size: size(r), points: r.width(), side: self.side, only: self.only, moment: m, original: self.original, plain, grain: self.set.grain as f32, small: false };
        self.show(0, shot);
        if let Some(id) = self.pictures[0] {
            k.film(id, r);
        }
        k.level = 1;
        k.add(Slab::frame(r.expand(1.0), 28.0, t.body));
        k.add(t.well(r, 28.0));

        let away = camera.wide < 0.6 * camera.widest() && !self.original;
        if away {
            self.map(k, r, &camera, shot);
        }
        k.level = 2;
        self.tools(k, r, deep);
        if self.side {
            self.labels(k, r, &camera, &m, &f);
        }
        self.ask(&f, deep || (camera.wide < 1500.0 && hand.hovered()), ui.input(|i| i.pointer.any_down()));
        if let Some(p) = hand.hover_pos().filter(|_| !self.original && !ui.input(|i| i.pointer.any_down()))
            && let Some(lines) = self.inspect(camera.at(spot(p)), &camera, &m, &f)
        {
            self.note(k, r, p, &lines);
        }
        k.level = 0;
    }

    fn show(&mut self, place: usize, shot: Shot) {
        if self.seen[place] == Some(shot) {
            return;
        }
        if let Some(id) = self.film.as_mut().and_then(|f| f.draw(&shot, place)) {
            (self.pictures[place], self.seen[place]) = (Some(id), Some(shot));
        }
    }

    /// The whole photo in the corner, with the part in view marked.
    fn map(&mut self, k: &mut Kit, r: Rect, c: &Camera, shot: Shot) {
        let mount = Rect::from_min_size(pos2(r.left() + 18.0, r.bottom() - 158.0), vec2(140.0, 140.0));
        let window = mount.shrink(8.0);
        let (w, h) = self.frame_um;
        let long = w.max(h);
        let small = Shot { view: (w / 2.0, h / 2.0, long), size: (248, 248), points: 124.0, side: false, only: None, small: true, ..shot };
        self.show(1, small);
        k.add(k.t.float(mount, 18.0).fill(k.t.lift).drops((0.0, 10.0, 26.0, Ink::new(0x141822, 0.34)), (0.0, 0.0, 0.0, Ink::NONE)));
        if let Some(id) = self.pictures[1] {
            k.map(id, window);
        }
        k.level = 2;
        k.add(Slab::frame(window, 10.0, k.t.lift));
        k.add(k.t.down(window, 10.0));
        k.level = 1;
        let q = 124.0 / long;
        let size = vec2((c.wide * q).max(10.0) as f32, (c.tall() * q).max(10.0) as f32);
        let mark = Rect::from_center_size(window.center() + vec2(((c.x - w / 2.0) * q) as f32, ((c.y - h / 2.0) * q) as f32), size).intersect(window.shrink(1.0));
        let pen = k.painter.with_clip_rect(window);
        for (w, c) in [(4.0, Ink::new(0x141822, 0.7)), (2.0, Ink::new(0xffffff, 1.0))] {
            pen.rect_stroke(mark.shrink(1.0), 3.0, Stroke::new(w, c.color()), egui::StrokeKind::Middle);
        }
        let a = k.ui.interact(mount, Id::new("map"), Sense::click_and_drag());
        a.widget_info(|| WidgetInfo::labeled(Role::Image, true, self.words().map));
        if let (true, Some(p), Some(camera)) = (a.is_pointer_button_down_on() || a.dragged(), a.interact_pointer_pos(), &mut self.camera) {
            let d = p - window.center();
            camera.stop();
            camera.place(w / 2.0 + d.x as f64 / q, h / 2.0 + d.y as f64 / q, camera.wide);
            k.ui.ctx().request_repaint();
        }
        a.on_hover_cursor(CursorIcon::Crosshair);
    }

    /// Choices that make sense only close to the crystals. They come up as the crystals do.
    fn tools(&mut self, k: &mut Kit, r: Rect, deep: bool) {
        if k.slide(Id::new("tools"), deep) < 0.5 {
            return;
        }
        let w = self.words();
        let place = |wide: f32, right: bool| {
            let x = if right { r.right() - 18.0 - wide } else { r.left() + 18.0 };
            Rect::from_min_size(pos2(x, r.top() + 18.0), vec2(wide, 40.0))
        };
        let bar = |k: &mut Kit, names: &[&str], at: usize, right: bool, id: &str| {
            let area = place(k.seg_width(names), right);
            k.add(k.t.float(area, 13.0).fill(k.t.body).drops((0.0, 6.0, 18.0, Ink::new(0x141822, 0.28)), (0.0, 0.0, 0.0, Ink::NONE)));
            let names: Vec<(&str, bool)> = names.iter().map(|n| (*n, true)).collect();
            k.seg(Id::new(id), area, &names, Some(at), false)
        };
        if let Some(i) = bar(k, &[w.top, w.side], self.side as usize, false, "cut") {
            self.side = i == 1;
            if let (true, Some(c)) = (self.side, &mut self.camera)
                && c.wide > 50.0
            {
                c.fly((c.x, c.y, 48.0), k.ui.input(|i| i.time));
            }
        }
        if self.tables.as_ref().is_some_and(|t| t.layers == 3) {
            let names = [w.all, w.layers[0], w.layers[1], w.layers[2]];
            if let Some(i) = bar(k, &names, self.only.map_or(0, |l| l + 1), true, "layers") {
                self.only = i.checked_sub(1);
            }
        }
    }

    /// Names of the layers in the cut, and how much the others hold each back.
    fn labels(&self, k: &mut Kit, r: Rect, c: &Camera, m: &Moment, f: &Tables) {
        if f.layers != 3 {
            return;
        }
        let held = self.live.as_ref().map_or([0.0; 3], |(_, l)| l.at(minute(m, f), (c.x, c.y)).held_back);
        for (i, up) in [19.5, 13.3, 6.4].into_iter().enumerate() {
            let y = r.top() + (0.5 - ((up + 3.0 - 14.5) / c.tall()) as f32) * r.height();
            if y < r.top() + 74.0 || y > r.bottom() - 14.0 {
                continue;
            }
            let mut s = self.words().dyes[i].to_string();
            if held[i] >= 0.05 {
                s += &if self.ko { format!(", 다른 층이 {:.1}스톱 억제", held[i]) } else { format!(", held back {:.1} stops by the others", held[i]) };
            }
            let wide = k.width(&s, 14.0, true) + 20.0;
            let area = Rect::from_min_size(pos2(r.right() - 20.0 - wide, y - 12.0), vec2(wide, 24.0));
            k.add(Slab::new(area, 8.0).fill(k.t.body).line(k.t.line).drops((0.0, 2.0, 6.0, Ink::new(0x141822, 0.22)), (0.0, 0.0, 0.0, Ink::NONE)));
            k.text(area.center(), Align2::CENTER_CENTER, &s, 14.0, true, k.t.ink);
        }
    }

    /// Asks the engine for single crystals once the settings rest.
    fn ask(&mut self, f: &Tables, wanted: bool, busy: bool) {
        let Some(photo) = &self.photo else { return };
        if wanted && !busy && f.watchable && self.live_asked.as_ref() != Some(&self.set) {
            self.live_asked = Some(self.set.clone());
            self.desk.look_closely(photo, &self.set);
        }
    }

    /// What there is to say about the crystal at this place.
    fn inspect(&self, at: (f64, f64), c: &Camera, m: &Moment, f: &Tables) -> Option<Vec<String>> {
        let (set, live) = self.live.as_ref()?;
        let gone = m.fixed >= 1.0 || m.done > 0.5 || (m.kind == 1 && m.done > 0.0 && m.sweep >= 1.0);
        if *set != self.set || !f.watchable || c.wide > 1500.0 || (gone && !self.side) {
            return None;
        }
        let reach = 2.5 + 3.0 * c.dot();
        let shown = |g: &Crystal| self.side || g.diameter / c.dot() > 4.5;
        let kind = |g: &Crystal| self.only.is_none_or(|l| f.layers != 3 || l == g.layer);
        let hit = if self.side {
            let up = 14.5 - 3.0 - (at.1 - c.y);
            let all = live.crystals((at.0 - reach, c.y - 0.9, at.0 + reach, c.y + 0.9));
            all.into_iter().filter(|g| kind(g) && (g.x - at.0).abs() < (g.diameter / 2.0).max(3.0 * c.dot()) && (g.height - up).abs() < (g.thickness / 2.0).max(4.0 * c.dot())).next_back()
        } else {
            let all = live.crystals((at.0 - reach, at.1 - reach, at.0 + reach, at.1 + reach));
            let over = |g: &Crystal| (g.x - at.0).hypot(g.y - at.1) < (g.diameter / 2.0).max(3.0 * c.dot());
            all.into_iter().filter(|g| kind(g) && shown(g) && over(g)).max_by(|a, b| a.height.total_cmp(&b.height))
        }?;
        let (w, ko, now) = (self.words(), self.ko, minute(m, f));
        let mut lines = vec![format!("{:.2} µm", hit.diameter)];
        if f.layers == 3 {
            lines[0] += &if ko { format!(", {}층", w.layers[hit.layer]) } else { format!(", {} layer", w.layers[hit.layer].to_lowercase()) };
        }
        lines.push(if ko { format!("광자 {:.0}개", hit.photons) } else { format!("{:.0} photon{} caught", hit.photons, if hit.photons == 1.0 { "" } else { "s" }) });
        let grown = |minutes: f64| 1.0 - (1.0 - (minutes / live.life_minutes()).clamp(0.0, 1.0)).powi(2);
        let mut silver = 0.0;
        match hit.start {
            Some(s) if now.min(f.minutes) < s || m.run == 0.0 => lines.push(if ko { format!("{}에 현상 시작", clock(s)) } else { format!("starts at {}", clock(s)) }),
            Some(s) => silver = grown(now.min(f.minutes) - s),
            None if f.slide => {
                lines.push((if ko { "발색 현상에서 염료를 만듦" } else { "makes dye in the colour developer" }).into());
                silver = 1.0 - (1.0 - m.second as f64).powi(2);
            }
            None => lines.push((if ko { "현상되지 않음" } else { "stays undeveloped" }).into()),
        }
        if silver > 0.005 {
            lines.push(if ko { format!("{:.0} % 은으로 변함", silver * 100.0) } else { format!("{:.0} % turned to silver", silver * 100.0) });
            let dye = f.dyed && (f.slide == hit.start.is_none());
            if dye {
                let lost = live.lost(&hit, now) * 100.0;
                lines.push(if ko { format!("이웃에게 빼앗긴 염료 {lost:.0} %") } else { format!("loses {lost:.0} % of its dye to neighbours") });
            }
        }
        Some(lines)
    }

    fn note(&self, k: &mut Kit, r: Rect, at: Pos2, lines: &[String]) {
        let g = k.lay(&lines.join("\n"), 14.0, false, k.t.key_ink, f32::INFINITY);
        let size = g.size() + vec2(28.0, 18.0);
        let x = if at.x + 18.0 + size.x > r.right() { at.x - 18.0 - size.x } else { at.x + 18.0 };
        let y = (at.y - 20.0).clamp(r.top() + 10.0, (r.bottom() - size.y - 10.0).max(r.top() + 10.0));
        let area = Rect::from_min_size(pos2(x, y), size);
        k.add(k.t.key(area, 11.0).drops((0.0, 8.0, 22.0, Ink::new(0x141822, 0.35)), (0.0, 0.0, 0.0, Ink::NONE)));
        k.put(area.min + vec2(14.0, 9.0), g, k.t.key_ink);
    }

    fn panel(&mut self, k: &mut Kit, full: Rect) {
        let lib = self.desk.lib.clone();
        let Some(f) = lib.films.iter().find(|f| f.id == self.set.film) else { return };
        let (w, t) = (self.words(), k.t);
        let mut sections = self.items(f);
        let items = std::mem::take(&mut sections[self.panel]);
        let wide = SIDE - 44.0;
        let note = match self.panel {
            1 if f.baths.is_empty() => Some(w.no_bath),
            2 if items.is_empty() => Some(w.slide),
            _ => None,
        }
        .map(|s| k.lay(s, 15.0, false, t.sub, wide));
        if !items.iter().any(|i| i.id == self.tip) {
            self.tip = items.first().map_or(Ctl::Ev, |i| i.id);
        }
        let (name, help) = self.tip.says(self.ko);
        let help = k.lay(help, 14.0, false, t.sub, wide);
        let tip_height = (help.size().y + 20.0).max(56.0);
        let inner = 40.0 + items.iter().map(|i| i.height() + 11.0).sum::<f32>() + note.as_ref().map_or(0.0, |g| g.size().y + 11.0) + if items.is_empty() { 0.0 } else { tip_height + 11.0 };
        let left = full.right() - PAD - SIDE;
        let room = full.height() - HEAD - PAD;
        let plate = Rect::from_min_size(pos2(left, full.top() + HEAD), vec2(SIDE, (inner + 30.0).min(room)));
        k.add(t.up(plate, 28.0));

        let hover = k.ui.rect_contains_pointer(plate);
        let most = (inner + 30.0 - room).max(0.0);
        if hover {
            self.scroll -= k.ui.input(|i| i.smooth_scroll_delta().y);
        }
        self.scroll = self.scroll.clamp(0.0, most);
        let x = left + 22.0;
        let mut y = plate.top() + 16.0;
        let names: Vec<(&str, bool)> = [w.camera, w.film, w.print].iter().map(|n| (*n, true)).collect();
        if let Some(i) = k.seg(Id::new("panel"), Rect::from_min_size(pos2(x, y), vec2(wide, 40.0)), &names, Some(self.panel), true) {
            (self.panel, self.scroll, self.menu) = (i, 0.0, Menu::None);
        }
        y += 51.0;
        k.clip = Rect::from_min_max(pos2(plate.left() + 4.0, y - 6.0), plate.max - vec2(4.0, 8.0));
        y -= self.scroll;

        let mut acts = Vec::new();
        for item in &items {
            let (label, _) = item.id.says(self.ko);
            let id = Id::new(("control", item.id));
            let all = Rect::from_min_size(pos2(x, y), vec2(wide, item.height()));
            if k.ui.rect_contains_pointer(all.intersect(k.clip)) {
                self.tip = item.id;
            }
            k.text(pos2(x, y + 12.0), Align2::LEFT_CENTER, label, 15.0, false, t.ink);
            if !item.text.is_empty() {
                let size = k.width(&item.text, 15.0, item.moved);
                let r = Rect::from_min_size(pos2(x + wide - size - 4.0, y), vec2(size + 8.0, 24.0));
                let a = k.press(id.with("reset"), r, true, Role::Button, &format!("{label}: {}", w.reset), None);
                let c = if item.moved { t.mark_ink } else if a.hovered() { t.ink } else { t.sub };
                k.text(pos2(x + wide, y + 12.0), Align2::RIGHT_CENTER, &item.text, 15.0, item.moved, c);
                if a.on_hover_text(w.reset).clicked() {
                    acts.push(Act::Reset(item.id));
                }
            }
            let body = Rect::from_min_max(pos2(x, y + 24.0), all.max);
            match &item.kind {
                Kind::Dial { n, tick, number, plus, blank } => {
                    let (middle, middle_help) = match item.id {
                        Ctl::Ev => (w.meter, w.meter_help),
                        Ctl::Minutes => (w.sheet, w.sheet_help),
                        _ => (w.auto, w.auto_help),
                    };
                    let on = (item.id == Ctl::Brightness).then_some(self.set.auto_print);
                    let (v, pressed) = k.dial(id, body, n, &Face { tick: *tick, number: *number, plus: *plus, middle, middle_help, on, blank: *blank }, label);
                    acts.extend(v.map(|v| Act::Set(item.id, v)));
                    acts.extend(pressed.then_some(Act::Middle(item.id)));
                }
                Kind::Fader(n) => acts.extend(k.fader(id, body, n, true, label).map(|v| Act::Set(item.id, v))),
                Kind::Pick(name) => {
                    let r = Rect::from_min_size(body.min + vec2(0.0, 4.0), vec2(wide, 38.0));
                    let open = matches!(&self.menu, Menu::Pick(c, _) if *c == item.id);
                    if k.pick(id, r, name, label, open).clicked() {
                        acts.push(Act::Open(item.id, r));
                    }
                }
                Kind::Chips { names, at } => {
                    let names: Vec<(&str, bool)> = names.iter().map(|(n, on)| (n.as_str(), *on)).collect();
                    let r = Rect::from_min_size(body.min + vec2(0.0, 4.0), vec2(wide, 40.0));
                    acts.extend(k.seg(id, r, &names, *at, true).map(|i| Act::Choose(item.id, i)));
                }
            }
            y += item.height() + 11.0;
        }
        if let Some(g) = note {
            let h = g.size().y;
            k.put(pos2(x, y), g, t.sub);
            y += h + 11.0;
        }
        if !items.is_empty() {
            k.text(pos2(x, y), Align2::LEFT_TOP, name, 14.0, true, t.ink);
            k.put(pos2(x, y + 19.0), help, t.sub);
        }
        k.clip = Rect::EVERYTHING;
        acts.into_iter().for_each(|a| self.act(a));
    }

    /// Play key, stages and the place between them; below, the kinds of film and what is happening now.
    fn timeline(&mut self, k: &mut Kit, r: Rect) {
        let (w, t, ko) = (self.words(), k.t, self.ko);
        let Some(f) = self.tables.clone() else { return };
        let on = f.watchable;
        let dim = if on { 1.0 } else { 0.45 };
        let key = Rect::from_min_size(r.min, vec2(48.0, 48.0));
        let a = k.button(Id::new("play"), key, "", if self.playing { w.pause } else { w.play }, false, on, false);
        let c = t.ink.fade(dim).color();
        let m = key.center();
        if self.playing {
            for x in [-4.3, 4.3] {
                k.painter.rect_filled(Rect::from_center_size(m + vec2(x, 0.0), vec2(3.6, 13.0)), 0.5, c);
            }
        } else {
            let points = vec![m + vec2(-4.5, -7.0), m + vec2(7.0, 0.0), m + vec2(-4.5, 7.0)];
            k.painter.add(egui::Shape::convex_polygon(points, c, Stroke::new(1.5, c)));
        }
        if a.clicked() {
            self.playing = !self.playing;
            if self.playing && self.time >= 1.0 {
                self.time = 0.0;
            }
        }

        let now = moment(self.time, &f);
        let (x0, x1) = (r.left() + 64.0, r.right());
        let (a, b) = (x0 + 10.0, x1 - 10.0);
        for (s, from, len) in stages(f.slide, f.dyed) {
            let area = Rect::from_min_size(pos2(a + (b - a) * from, r.top() + 2.0), vec2((b - a) * len, 22.0));
            let (name, _) = stage(self.stage_key(s, &f), ko);
            let hit = k.press(Id::new(("stage", name)), area, on, Role::Button, name, None);
            let here = s == now.stage;
            let c = if here || hit.hovered() { t.ink } else { t.sub }.fade(dim);
            k.painter.line_segment([pos2(area.left() + 0.75, area.top() + 4.0), pos2(area.left() + 0.75, area.bottom() - 3.0)], Stroke::new(1.5, t.sub.fade(0.5 * dim).color()));
            k.line(Rect::from_min_max(area.min + vec2(8.0, 0.0), area.max), name, 15.0, here, c);
            if hit.clicked() {
                self.playing = false;
                self.time = match s {
                    Stage::Expose => 0.0,
                    Stage::Print | Stage::Slide => 1.0,
                    _ => from + 0.002,
                };
            }
        }
        let n = Range { v: if on { self.time as f64 } else { 1.0 }, def: 1.0, min: 0.0, max: 1.0, step: 0.001 };
        let groove = Rect::from_min_max(pos2(x0, r.top() + 22.0), pos2(x1, r.top() + 54.0));
        // Nothing here is away from the real film, so no orange.
        let plain = Range { def: n.v, ..n };
        if let Some(v) = k.fader(Id::new("time"), groove, &plain, on, w.timeline) {
            (self.time, self.playing) = (v as f32, false);
        }
        if !on {
            k.ui.interact(Rect::from_min_max(r.min, groove.max), Id::new("why"), Sense::hover()).on_hover_text(w.no_bath);
        }

        // Kinds of film.
        let y = r.top() + 60.0;
        let wide = k.seg_width(&w.groups);
        let names = w.groups.map(|n| (n, true));
        if let Some(i) = k.seg(Id::new("group"), Rect::from_min_size(pos2(r.left(), y), vec2(wide, 40.0)), &names, Some(self.group), false) {
            (self.group, self.strip, self.reveal) = (i, 0.0, true);
        }
        let (name, help) = stage(self.stage_key(now.stage, &f), ko);
        let left = r.left() + wide + 22.0;
        let end = k.text(pos2(left, y + 1.0), Align2::LEFT_TOP, name, 14.0, true, t.ink).right();
        let told = self.reading(&now, &f);
        k.line(Rect::from_min_max(pos2(end + 10.0, y), pos2(r.right(), y + 19.0)), &told, 14.0, false, t.sub);
        k.line(Rect::from_min_max(pos2(left, y + 20.0), pos2(r.right(), y + 39.0)), help, 14.0, false, t.sub);
    }

    fn stage_key(&self, s: Stage, f: &Tables) -> &'static str {
        match s {
            Stage::Expose => "expose",
            Stage::Develop if f.dyed => "develop",
            Stage::Develop => "silver",
            Stage::First => "first",
            Stage::Second => "second",
            Stage::Bleach => "bleach",
            Stage::Fix => "fix",
            Stage::Film if f.dyed => "film",
            Stage::Film => "grains",
            Stage::Slide => "slide",
            Stage::Print if f.scan => "scan",
            Stage::Print => "print",
        }
    }

    /// Minutes and crystals in view.
    fn reading(&mut self, m: &Moment, f: &Tables) -> String {
        let (Some(c), true) = (self.camera, f.watchable) else { return String::new() };
        let ko = self.ko;
        let over = |middle: f64, view: f64, whole: f64| ((middle + view / 2.0).min(whole) - (middle - view / 2.0).max(0.0)).max(0.0);
        let per: f64 = f.classes.iter().map(|c| c.number as f64).sum();
        let deep = if self.side { 1.8 } else { over(c.y, c.tall(), self.frame_um.1) };
        let total = count(per * over(c.x, c.wide, self.frame_um.0) * deep, ko);
        let total = if ko { format!("{total}개 결정") } else { format!("{total} crystals") };
        let of = if ko { " / " } else { " of " };
        // Share of the crystals that have begun, from those around the middle of the view.
        let share = match &self.live {
            Some((set, live)) if *set == self.set => {
                let near = ((c.x / 5.0) as i64, (c.y / 5.0) as i64);
                if self.sample.as_ref().is_none_or(|s| s.0 != near) {
                    self.sample = Some((near, live.crystals((c.x - 6.0, c.y - 6.0, c.x + 6.0, c.y + 6.0)).iter().map(|g| g.start).collect()));
                }
                self.sample.as_ref().filter(|s| !s.1.is_empty()).map(|(_, s)| {
                    let begun = s.iter().filter(|s| if m.stage == Stage::Second { s.is_none() } else { s.is_some_and(|s| m.run > 0.0 && s <= minute(m, f)) }).count();
                    begun as f64 / s.len() as f64 * 100.0
                })
            }
            _ => None,
        };
        let begun = share.map_or(format!(", {total}"), |p| format!(", {p:.0} %{of}{total}"));
        match m.stage {
            Stage::Expose => total,
            Stage::Develop | Stage::First => {
                let about = if f.about { if ko { "약 " } else { "about " } } else { "" };
                format!("{}{of}{about}{}{begun}", clock(m.run as f64 * f.minutes), clock(f.minutes))
            }
            Stage::Second => format!("{}{of}{}{begun}", clock(m.second as f64 * f.second_minutes), clock(f.second_minutes)),
            _ => String::new(),
        }
    }

    /// The films, as slides in their mounts.
    fn strip(&mut self, k: &mut Kit, r: Rect) {
        let films: Vec<(String, String, Option<TextureId>)> = {
            let mut all: Vec<&Profile> = self.desk.lib.films.iter().filter(|f| self.group == 0 || group(f) == self.group).collect();
            all.sort_by_key(|f| group(f));
            all.iter().map(|f| (f.id.clone(), clean(&f.name), self.thumbs.get(&f.id).map(|t| t.id()))).collect()
        };
        const STEP: f32 = 100.0;
        let long = films.len() as f32 * STEP + 24.0 - 10.0;
        let most = (long - r.width()).max(0.0);
        let hand = k.ui.interact(r, Id::new("strip"), Sense::drag());
        if k.ui.rect_contains_pointer(r) {
            let d = k.ui.input(|i| i.smooth_scroll_delta());
            self.strip -= d.x + d.y;
        }
        if hand.dragged() {
            self.strip -= hand.drag_delta().x;
        }
        if std::mem::take(&mut self.reveal)
            && let Some(i) = films.iter().position(|f| f.0 == self.set.film)
        {
            let x = 12.0 + i as f32 * STEP;
            self.strip = self.strip.clamp(x + 90.0 + 34.0 - r.width(), (x - 34.0).max(0.0));
        }
        self.strip = self.strip.clamp(0.0, most);

        k.clip = r;
        let (t, mut chosen) = (k.t, None);
        for (i, (id, name, picture)) in films.iter().enumerate() {
            let x = r.left() + 12.0 + i as f32 * STEP - self.strip;
            if x > r.right() || x + 90.0 < r.left() {
                continue;
            }
            let cell = Rect::from_min_size(pos2(x, r.top() + 6.0), vec2(90.0, r.height() - 8.0));
            let on = *id == self.set.film;
            let at = Id::new(("film", id));
            let a = k.press(at, cell, true, Role::RadioButton, name, Some(on));
            let push = k.slide(at.with("push"), a.is_pointer_button_down_on());
            // Films fade out where the strip ends.
            let edge = (((x + 6.0 - r.left()) / 24.0).min((r.right() - x - 84.0) / 30.0) + 1.0).clamp(0.0, 1.0);
            let mount = Rect::from_center_size(pos2(x + 45.0, cell.top() + 39.0), vec2(78.0, 78.0) * (1.0 - 0.03 * push));
            k.add(t.low(mount, 16.0).opacity(edge));
            k.add(t.key(mount, 16.0).opacity(edge * k.slide(at.with("on"), on)));
            let window = Rect::from_center_size(mount.center(), vec2(64.0, 64.0));
            if let Some(p) = picture {
                let tint = egui::Color32::from_white_alpha((edge * 255.0) as u8);
                k.painter.with_clip_rect(r).image(*p, window, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            } else {
                k.add(t.down(window, 10.0).fill(t.pit).opacity(edge));
            }
            // Two lines at most, centred.
            let mut top = cell.top() + 84.0;
            let c = if on || a.hovered() { t.ink } else { t.sub }.fade(edge);
            for line in wrapped(name, &|s| k.width(s, 13.0, on) <= 92.0).into_iter().take(2) {
                k.text(pos2(x + 45.0, top), Align2::CENTER_TOP, &line, 13.0, on, c);
                top += 16.0;
            }
            if a.clicked() {
                chosen = Some(id.clone());
            }
        }
        k.clip = Rect::EVERYTHING;
        if let Some(id) = chosen {
            self.pick_film(id);
        }
    }

    /// Nothing is open yet.
    fn welcome(&mut self, k: &mut Kit, r: Rect) {
        let (w, t) = (self.words(), k.t);
        k.add(Slab::new(r, 28.0).fill(t.pit));
        k.add(t.well(r, 28.0));
        let wide = (r.width() * 0.86).min(560.0);
        let card = Rect::from_center_size(r.center(), vec2(wide, wide / 1.5));
        k.add(t.up(card, 30.0).fill(t.body));
        let m = card.center();
        if self.desk.lib.films.is_empty() {
            let g = k.lay(w.no_films, 17.0, false, t.ink, wide - 80.0);
            k.put(m - g.size() / 2.0, g, t.ink);
            return;
        }
        k.text(m - vec2(0.0, 74.0), Align2::CENTER_CENTER, if self.opening { w.opening } else { w.empty_title }, 30.0, true, t.ink);
        let lines = wrapped(w.empty_body, &|s| k.width(s, 17.0, false) <= 320.0);
        for (i, l) in lines.iter().enumerate() {
            k.text(m + vec2(0.0, -34.0 + 23.0 * i as f32), Align2::CENTER_CENTER, l, 17.0, false, t.sub);
        }
        let wide = k.width(w.open_photo, 15.0, true) + 60.0;
        let b = Rect::from_center_size(m + vec2(0.0, 56.0), vec2(wide, 48.0));
        if k.button(Id::new("choose"), b, w.open_photo, "", true, !self.opening, false).clicked() {
            self.choose_photo();
        }
    }

    /// What floats above the window: menus and lists.
    fn menus(&mut self, ctx: &egui::Context, full: Rect) {
        if self.menu == Menu::None {
            return;
        }
        let (w, t) = (self.words(), self.theme());
        let (size, corner, rows) = match &self.menu {
            Menu::Photo => (vec2(250.0, 20.0 + 42.0 * if self.photo.is_some() { 4.0 } else { 3.0 }), pos2(full.left() + PAD, full.top() + 70.0), Vec::new()),
            Menu::Export => (vec2(328.0, 20.0 + 3.0 * 58.0 + 112.0 + 122.0), pos2(full.right() - PAD - 328.0, full.top() + 70.0), Vec::new()),
            Menu::Pick(c, r) => {
                let (names, _) = self.choices(*c);
                let h = 20.0 + 40.0 * names.len() as f32;
                let y = (r.bottom() + 6.0).min(full.bottom() - h - 12.0).max(full.top() + 12.0);
                (vec2(r.width().max(260.0), h), pos2(r.right() - r.width().max(260.0), y), names)
            }
            Menu::None => return,
        };
        let area = Rect::from_min_size(corner, size);
        let mut close = ctx.input(|i| i.key_pressed(Key::Escape));
        egui::Area::new(Id::new("menu")).order(egui::Order::Foreground).fixed_pos(area.min).constrain(false).show(ctx, |ui| {
            ui.allocate_rect(area, Sense::click());
            let mut k = Kit::new(ui, t, 3);
            k.add(t.float(area, 20.0));
            let inner = area.shrink(10.0);
            let row = |i: usize, h: f32| Rect::from_min_size(pos2(inner.left(), inner.top() + i as f32 * h), vec2(inner.width(), h - 2.0));
            match self.menu.clone() {
                Menu::Photo => {
                    let theme = if self.dark { w.light } else { w.dark };
                    let mut names = vec![w.open_photo];
                    if self.photo.is_some() {
                        names.push(w.close_photo);
                    }
                    names.extend([w.other_lang, theme]);
                    for (i, name) in names.iter().enumerate() {
                        if !k.row(Id::new(("photo menu", i)), row(i, 42.0), name, "", None).clicked() {
                            continue;
                        }
                        close = true;
                        match *name {
                            n if n == w.open_photo => self.choose_photo(),
                            n if n == w.close_photo => {
                                (self.photo, self.tables, self.camera, self.live, self.sent) = (None, None, None, None, None);
                                ctx.send_viewport_cmd(ViewportCommand::Title("Silverfox".into()));
                            }
                            n if n == w.other_lang => self.ko = !self.ko,
                            _ => {
                                self.dark = !self.dark;
                                ctx.send_viewport_cmd(ViewportCommand::Icon(crate::icon(self.dark)));
                            }
                        }
                    }
                }
                Menu::Export => {
                    for (i, (name, en, ko)) in FORMATS.iter().enumerate() {
                        if k.row(Id::new(("format", i)), row(i, 58.0), name, if self.ko { ko } else { en }, Some(self.format == i)).clicked() {
                            self.format = i;
                        }
                    }
                    let y = inner.top() + 3.0 * 58.0 + 8.0;
                    k.text(pos2(inner.left() + 12.0, y + 16.0), Align2::LEFT_CENTER, w.crystals, 15.0, true, t.ink);
                    k.text(pos2(inner.left() + 12.0, y + 36.0), Align2::LEFT_CENTER, w.crystals_help, 14.0, false, t.sub);
                    if k.switch(Id::new("every"), pos2(inner.right() - 60.0, y + 12.0), self.every, w.crystals) {
                        self.every = !self.every;
                        self.smaller = false;
                    }
                    let smaller = if self.ko { "작은 사진으로 저장" } else { "Save a smaller copy" };
                    k.text(pos2(inner.left() + 12.0, y + 78.0), Align2::LEFT_CENTER, smaller, 15.0, true, t.ink);
                    if k.switch(Id::new("smaller"), pos2(inner.right() - 60.0, y + 74.0), self.smaller, smaller) {
                        self.smaller = !self.smaller;
                        self.every = false;
                    }
                    let b = |i: f32| Rect::from_min_size(pos2(inner.left() + 6.0, y + 110.0 + i * 52.0), vec2(inner.width() - 12.0, 40.0));
                    let label = match self.exporting {
                        Some(v) if v > 0.0 => format!("{} {:.0} %", w.exporting, v * 100.0),
                        Some(_) => w.exporting.to_string(),
                        None => w.export.to_string(),
                    };
                    if k.button(Id::new("do export"), b(0.0), &label, "", true, self.exporting.is_none(), false).clicked() {
                        self.export(ctx);
                    }
                    if k.button(Id::new("command"), b(1.0), w.command, "", false, true, false).clicked() {
                        ctx.copy_text(self.command());
                        self.say(ctx, w.copied.into());
                        close = true;
                    }
                }
                Menu::Pick(c, _) => {
                    let (_, at) = self.choices(c);
                    for (i, name) in rows.iter().enumerate() {
                        if k.row(Id::new(("choice", i)), row(i, 40.0), name, "", Some(i == at)).clicked() {
                            self.act(Act::Choose(c, i));
                            close = true;
                        }
                    }
                }
                Menu::None => {}
            }
            k.finish();
        });
        // A press next to the menu closes it. The button that opened it does so itself.
        let opener = match &self.menu {
            Menu::Photo | Menu::Export => Rect::from_min_size(full.min, vec2(full.width(), HEAD)),
            Menu::Pick(_, r) => *r,
            Menu::None => Rect::NOTHING,
        };
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.contains(p) && !opener.contains(p)));
        if close || outside {
            self.menu = Menu::None;
            ctx.request_repaint();
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.hear(&ctx);
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            self.open(p);
        }
        let full = ui.max_rect();
        let t = self.theme();
        let mut k = Kit::new(ui, t, 0);
        k.add(Slab::new(full, 0.0).fill(t.body));
        self.header(&mut k, full);
        if self.photo.is_none() {
            self.welcome(&mut k, Rect::from_min_max(pos2(full.left() + PAD, full.top() + HEAD), full.max - vec2(PAD, PAD)));
        } else {
            let right = full.right() - PAD - SIDE - PAD;
            let well = Rect::from_min_max(pos2(full.left() + PAD, full.top() + HEAD), pos2(right, full.bottom() - FOOT));
            self.well(&mut k, well);
            self.timeline(&mut k, Rect::from_min_max(pos2(well.left(), well.bottom() + 14.0), pos2(right, well.bottom() + 116.0)));
            self.strip(&mut k, Rect::from_min_max(pos2(well.left() - 12.0, well.bottom() + 118.0), pos2(right + 12.0, full.bottom())));
            self.panel(&mut k, full);
        }
        if let Some((s, until)) = &self.toast {
            let left = until - ctx.input(|i| i.time);
            if left > 0.0 {
                let wide = (k.width(s, 15.0, true) + 40.0).min(full.width() - 80.0);
                let r = Rect::from_center_size(pos2(full.center().x - if self.photo.is_some() { SIDE / 2.0 } else { 0.0 }, full.bottom() - FOOT - 42.0), vec2(wide, 44.0));
                k.level = 2;
                k.add(t.key(r, 13.0).drops((0.0, 10.0, 26.0, Ink::new(0x141822, 0.35)), (0.0, 0.0, 0.0, Ink::NONE)));
                k.line(r.shrink2(vec2(20.0, 0.0)), s, 15.0, true, t.key_ink);
                ctx.request_repaint_after(Duration::from_secs_f64(left));
            } else {
                self.toast = None;
            }
        }
        k.finish();
        self.menus(&ctx, full);

        // Tell the engine about changed settings: at once with a small photo while a control moves, then properly.
        if let Some(photo) = &self.photo {
            let quick = ctx.input(|i| i.pointer.primary_down());
            if self.sent.as_ref().is_none_or(|(p, rough)| *p != self.set || (*rough && !quick)) {
                self.desk.develop(photo, &self.set, quick);
                self.sent = Some((self.set.clone(), quick));
            }
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.theme().body.0
    }
}

// ---- small things

const FRAMES: [f64; 3] = [36.0, 56.0, 120.0];
const AGITATIONS: [Agitation; 3] = [Agitation::Gentle, Agitation::Normal, Agitation::Continuous];
const LIGHTS: [PrintLight; 3] = [PrintLight::Daylight, PrintLight::Film, PrintLight::Camera];
const FORMATS: [(&str, &str, &str); 3] = [
    ("JPEG, sRGB", "Looks right everywhere", "어디서나 같은 색으로 보입니다"),
    ("JPEG, Display P3", "More colour on newer screens", "최신 화면에서 색이 더 넓습니다"),
    ("TIFF, 16 bit", "For further editing", "추가 편집용"),
];

/// Place in `Words::groups`.
fn group(f: &Profile) -> usize {
    match f.process.as_str() {
        _ if f.is_bw() => 4,
        _ if f.polarity == Polarity::Reversal => 3,
        "ECN-2" => 2,
        _ => 1,
    }
}

fn clean(name: &str) -> String {
    name.split(" (").next().unwrap_or(name).to_string()
}

fn full_name(p: &Profile) -> String {
    if p.maker == "Silverfox" { p.name.clone() } else { format!("{} {}", p.maker, p.name) }
}

fn short(name: &str, ko: bool) -> String {
    let s = name.replace("Push to EI ", "EI ").replace("Pull to EI ", "EI ");
    if ko { s.replace("Normal", "표준").replace("Push", "푸시") } else { s }
}

fn bath_name(b: &silverfox_core::profile::Bath, ko: bool) -> String {
    format!("{}, {} {}{} °C", b.name, clock(b.minutes), if ko { "" } else { "at " }, b.celsius)
}

/// Paper grades from soft to hard; the profile lists the normal one first.
fn grades(p: &Profile) -> Vec<usize> {
    let mut all: Vec<usize> = (0..p.developments.len()).collect();
    let number = |k: &usize| p.developments[*k].name.replace("Grade ", "").parse::<f64>().unwrap_or(0.0);
    let length = |k: &usize| p.developments[*k].name.len();
    // 00 is softer than 0.
    all.sort_by(|a, b| number(a).total_cmp(&number(b)).then(length(b).cmp(&length(a))));
    all
}

fn signed(v: f64, digits: usize) -> String {
    let s = format!("{:.digits$}", v.abs());
    if s.chars().all(|c| c == '0' || c == '.') {
        return s;
    }
    format!("{}{s}", if v < 0.0 { '−' } else { '+' })
}

fn clock(minutes: f64) -> String {
    let seconds = (minutes * 60.0).round().max(0.0) as i64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Minutes since the film went into the first developer.
fn minute(m: &Moment, f: &Tables) -> f64 {
    m.run as f64 * f.minutes + m.second as f64 * f.second_minutes
}

fn count(v: f64, ko: bool) -> String {
    let grouped = |v: f64| {
        let digits = format!("{:.0}", (v / 100.0).round() * 100.0);
        let first = digits.len() % 3;
        let mut s = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && i % 3 == first {
                s.push(',');
            }
            s.push(c);
        }
        s
    };
    let some = |v: f64| if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    match (ko, v) {
        (true, v) if v >= 1e8 => some(v / 1e8) + "억",
        (true, v) if v >= 1e6 => format!("{:.0}만", v / 1e4),
        (false, v) if v >= 1e9 => some(v / 1e9) + " billion",
        (false, v) if v >= 1e6 => some(v / 1e6) + " million",
        (_, v) => grouped(v),
    }
}

/// Breaks a text at spaces so that every line fits.
fn wrapped(s: &str, fits: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in s.split(' ') {
        let longer = lines.last().map(|l| format!("{l} {word}"));
        match longer {
            Some(l) if fits(&l) => *lines.last_mut().expect("there is a last line") = l,
            _ => lines.push(word.into()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_well() {
        assert_eq!((signed(0.04, 1), signed(-1.0, 0), signed(2.0 / 3.0, 1)), ("0.0".into(), "−1".into(), "+0.7".into()));
        assert_eq!((clock(3.25), clock(0.0), clock(1.9999)), ("3:15".into(), "0:00".into(), "2:00".into()));
        assert_eq!((count(30234.0, false), count(950.0, false), count(2.47e10, false), count(2.47e10, true)), ("30,200".into(), "1,000".into(), "25 billion".into(), "247억".into()));
    }

    #[test]
    fn texts_break_at_spaces() {
        assert_eq!(wrapped("Superia X-TRA 400", &|s| s.len() <= 12), ["Superia", "X-TRA 400"]);
    }
}
