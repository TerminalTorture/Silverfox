//! The checks from section 8 of the spec, run on every shipped profile where that makes sense.

use serde_json::Value;
use silverfox_core::{
    Agitation, Crystals, Filter, Lab, Library, Live, Params, Photo, PrintLight, Profile, Renderer, Shot, Show,
    bake::{self, Cube, Finish, Look, Material, Positive, Printer, STOP, Screen, Space, encode, finish_direct},
    blur::gaussian,
    crystals::Emulsion,
    export, halo,
    render::{Frame, grain_spread, print_for, render_crystals},
    spectra::*,
    tables::{Exposed, POINTS, ROWS, Tables},
    upsample,
};
use std::{fs, path::{Path, PathBuf}};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}

fn lib() -> Library {
    let l = Library::load(&root().join("profiles"));
    assert!(l.errors.is_empty(), "{:?}", l.errors);
    l
}

fn flat(v: f32, n: usize) -> Photo {
    Photo::new(n, n, vec![[v; 3]; n * n])
}

/// Repeatable pseudo-random values 0..1.
fn random(seed: u32) -> impl FnMut() -> f64 {
    let mut s = seed as u64 * 2654435761 + 1;
    move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn screen_lab(c: [f32; 3]) -> V3 {
    let lin = c.map(|v| bake::decode(v as f64));
    lab(apply(&rgb_to_xyz(&SRGB), lin), W65)
}

fn quiet(film: &str) -> Params {
    Params { film: film.into(), grain: 0.0, ..Params::default() }
}

/// Test 1 and the spec's main invariant: blurs and interaction leave a uniform neutral patch on the published curve.
#[test]
fn neutral_patch_is_unchanged() {
    for f in &lib().films {
        let m = Material::new(f, 0, 1.0).unwrap();
        for ev in -4..=4 {
            let h = [m.h0 + STOP * ev as f64; 3];
            let a = m.develop(h);
            for i in 0..m.n {
                let p = m.dye_amount(i, m.p[i].at(h[i] as f32));
                assert!((a[i] as f32 - p).abs() < 0.002, "{} layer {i} at {ev} EV: {} against {p}", f.id, a[i]);
            }
        }
        // The same through the whole spatial pipeline: every pixel equal.
        let shot = Renderer::new().render(&lib(), flat(0.184, 64).view(), &quiet(&f.id), Space::Srgb).unwrap();
        let c = shot.rgb[0];
        assert!(shot.rgb.iter().all(|p| (0..3).all(|k| (p[k] - c[k]).abs() < 1e-3)), "{}: not uniform", f.id);
    }
}

/// Test 2.
#[test]
fn blur_keeps_energy() {
    let mut r = random(3);
    let (w, h) = (97, 61);
    let a: Vec<f32> = (0..w * h).map(|_| r() as f32).collect();
    let mean = |v: &[f32]| v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
    for s in [0.4, 0.9, 1.9, 2.0, 2.7, 5.3, 17.0, 80.0, 300.0] {
        let mut b = a.clone();
        gaussian(&mut b, w, h, s);
        assert!((mean(&b) / mean(&a) - 1.0).abs() < 1e-3, "sigma {s}");
    }
    // Width is right too: a point spreads to the requested sigma.
    for s in [1.2, 1.99, 2.0, 3.3, 9.0] {
        let n = 201;
        let mut b = vec![0f32; n * n];
        b[n * 100 + 100] = 1.0;
        gaussian(&mut b, n, n, s);
        let var: f64 = (0..n * n).map(|i| b[i] as f64 * ((i % n) as f64 - 100.0).powi(2)).sum();
        assert!((var.sqrt() / s - 1.0).abs() < 0.02, "sigma {s} became {}", var.sqrt());
    }
}

/// Test 3.
#[test]
fn light_is_linear() {
    let l = lib();
    let mut r = random(5);
    let px: Vec<[f32; 3]> = (0..256).map(|_| [r() as f32 * 0.4, r() as f32 * 0.4, r() as f32 * 0.4]).collect();
    let one = Photo::new(16, 16, px.clone());
    let two = Photo::new(16, 16, px.iter().map(|c| c.map(|v| v * 2.0)).collect());
    let p = quiet("kodak_portra_400");
    let a = Renderer::new().render(&l, one.view(), &Params { ev: 1.0, ..p.clone() }, Space::Srgb).unwrap();
    let b = Renderer::new().render(&l, two.view(), &Params { auto_print: false, ..p.clone() }, Space::Srgb).unwrap();
    let a2 = Renderer::new().render(&l, one.view(), &Params { ev: 1.0, auto_print: false, ..p }, Space::Srgb).unwrap();
    assert!(a2.rgb.iter().zip(&b.rgb).all(|(x, y)| (0..3).all(|k| (x[k] - y[k]).abs() < 1e-3)));
    assert!(a.rgb != a2.rgb, "automatic print exposure should change the print");
}

/// Test 4: the fast tables against the spectral maths they replace.
#[test]
fn tables_match_direct_maths() {
    let l = lib();
    let look = Look { glare: 0.005, black: 0.0, space: Space::Srgb };
    for id in ["kodak_portra_400", "kodak_vision3_500t", "fujifilm_velvia_100", "kodak_tri_x_400"] {
        let film = l.find(id).unwrap();
        let m = Material::new(film, 0, 1.0).unwrap();
        let mid = m.develop([m.h0; 3]);
        let printer = || print_for(&l, film, &Params::default()).unwrap().map(|q| Printer::new(&m, Material::new(q, 0, 0.0).unwrap(), 0.0, 0.0, look.glare));
        let direct = printer().map(|pr| {
            let s = pr.balance(&m, mid, mid);
            (pr, s)
        });
        let fast = match printer() {
            None => Finish::slide(&m, look),
            Some(pr) => Finish::print(&m, pr, direct.as_ref().unwrap().1, look),
        };
        let mut r = random(11);
        let (mut worst, mut sum) = (0.0f64, 0.0);
        for _ in 0..1000 {
            // Random colours as film really records them: layers differ, but not without limit.
            let base = -1.5 + 3.0 * r();
            let a = m.develop(std::array::from_fn(|_| m.h0 + base + 1.0 * (r() - 0.5)));
            let x = fast.at(a.map(|v| v as f32));
            let y = finish_direct(&m, direct.as_ref().map(|(p, s)| (p, *s)), look, a);
            let d = delta_e(screen_lab(x), screen_lab(y.map(|v| v as f32)));
            worst = worst.max(d);
            sum += d;
        }
        println!("{id}: table error mean {:.3}, worst {worst:.3}", sum / 1000.0);
        assert!(worst < 0.5, "{id}: worst table error {worst}");
    }
}

/// Test 5: grain measured like a densitometer does, and its scaling with pixel size.
#[test]
fn grain_matches_the_profile() {
    let l = lib();
    for (id, target) in [("kodak_tri_x_400", 0.017), ("kodak_tmax_100", 0.008)] {
        let f = l.find(id).unwrap();
        let m = Material::new(f, 0, 1.0).unwrap();
        // Exposure that gives a net density of 1.0, where the sheet quotes granularity.
        let h = (0..8000).map(|i| m.h0 - 4.0 + i as f64 * 1e-3).find(|h| m.p[0].at(*h as f32) >= 1.0).unwrap();
        let per_area = m.grain[0].at(h as f32) as f64;
        let aperture = std::f64::consts::PI * 24.0 * 24.0;
        let sigma = (per_area / aperture).sqrt();
        assert!((sigma / target - 1.0).abs() < 0.05, "{id}: rms {sigma:.4}, sheet {target}");
    }
    // Rendered noise: standard deviation halves when the pixel pitch doubles.
    let noise = |frame: f64| {
        let p = Params { film: "kodak_tri_x_400".into(), frame_mm: frame, halation: 0.0, interaction: 0.0, ..Params::default() };
        let f = Renderer::new().render(&l, flat(0.184, 256).view(), &p, Space::Srgb).unwrap();
        let v: Vec<f64> = f.rgb.iter().map(|c| c[1] as f64).collect();
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt()
    };
    let (a, b) = (noise(5.12), noise(10.24)); // 20 and 40 um pixels, far above the dye cloud size
    assert!((a / b - 2.0).abs() < 0.1, "noise {a} and {b}");
}

/// A pixel averages over the dye clouds in it. Checked against noise made of clouds on a grid ten times finer.
#[test]
fn small_pixels_average_over_clouds() {
    for (px, cloud) in [(2.0, 1.1), (4.0, 1.1), (6.0, 1.1), (12.0, 1.1), (6.0, 0.15), (0.5, 1.1)] {
        let b = grain_spread(px, cloud);
        let (sum, squares) = (1..60).map(|k| (-0.5 * (k as f64 / b).powi(2)).exp()).fold((1.0, 1.0), |(s, q), w| (s + 2.0 * w, q + 2.0 * w * w));
        let got = squares / (sum * sum);
        // One axis: cloud profile integrated over the pixel, squared and summed over all places of the cloud.
        let step = px / 200.0;
        let n = ((px + 12.0 * cloud) / step) as i64;
        let bell = |x: f64| (-x * x / (2.0 * cloud * cloud)).exp() / (cloud * std::f64::consts::TAU.sqrt());
        let seen = |at: f64| (0..200).map(|k| bell(at - (k as f64 + 0.5) * step)).sum::<f64>() * step;
        let want = (0..n).map(|k| seen(k as f64 * step - 6.0 * cloud).powi(2)).sum::<f64>() * step / px;
        assert!((got / want - 1.0).abs() < 0.02, "{px} um pixels, {cloud} um clouds: {got:.4}, expected {want:.4}");
    }
}

/// Test 6, for every negative film on its default print.
#[test]
fn grey_prints_neutral() {
    let l = lib();
    for f in &l.films {
        let p = quiet(&f.id);
        let Some(print) = print_for(&l, f, &p).unwrap() else { continue };
        // L* 50, except on print film, which cinema labs print darker.
        let want = print.grey_card.map_or(50.0, |y| 116.0 * y.cbrt() - 16.0);
        for ev in [0.0, 1.0] {
            let c = Renderer::new().render(&l, flat(0.184, 8).view(), &Params { ev, ..p.clone() }, Space::Srgb).unwrap().rgb[0];
            let v = screen_lab(c);
            assert!((v[0] - want).abs() < 0.5, "{} at {ev} EV: L* {:.2}, expected {want:.1}", f.id, v[0]);
            assert!(ev > 0.0 || v[1].hypot(v[2]) < 0.5, "{}: chroma {:.2}", f.id, v[1].hypot(v[2]));
        }
    }
}

/// Test 7.
#[test]
fn interaction_separates_colours() {
    let l = lib();
    let shot = |c: [f32; 3], k: f64| {
        let p = Params { interaction: k, halation: 0.0, ..quiet("kodak_portra_400") };
        screen_lab(Renderer::new().render(&l, Photo::new(8, 8, vec![c; 64]).view(), &p, Space::Srgb).unwrap().rgb[0])
    };
    let chroma = |v: V3| v[1].hypot(v[2]);
    let red = [0.30, 0.08, 0.06];
    assert!(chroma(shot(red, 1.0)) > chroma(shot(red, 0.0)) + 2.0);
    for g in [0.05, 0.184, 0.6] {
        assert!(delta_e(shot([g; 3], 1.0), shot([g; 3], 0.0)) < 0.3, "grey {g} moved");
    }
}

/// Test 8, and the opposite for negatives before printing.
#[test]
fn exposure_goes_the_right_way() {
    for f in &lib().films {
        let m = Material::new(f, 0, 1.0).unwrap();
        let (lo, hi) = (m.develop([m.h0 - 0.5; 3]), m.develop([m.h0 + 0.5; 3]));
        let slide = f.polarity == silverfox_core::profile::Polarity::Reversal;
        assert!((0..m.n).all(|i| (hi[i] < lo[i]) == slide), "{}", f.id);
    }
    let l = lib();
    for id in ["kodak_ektachrome_100", "kodak_portra_400"] {
        let grey = |v: f32| screen_lab(Renderer::new().render(&l, flat(v, 8).view(), &quiet(id), Space::Srgb).unwrap().rgb[0])[0];
        assert!(grey(0.05) < grey(0.184) && grey(0.184) < grey(0.6), "{id}: brighter scene must give a brighter picture");
    }
}

/// Test 9.
#[test]
fn broken_profiles_give_errors() {
    let good = fs::read_to_string(root().join("profiles/film/kodak_portra_400.json")).unwrap();
    assert!(Profile::parse(&good).is_ok());
    let broken = |edit: &dyn Fn(&mut Value)| {
        let mut v: Value = serde_json::from_str(&good).unwrap();
        edit(&mut v);
        Profile::parse(&v.to_string())
    };
    let cases: [(&str, &dyn Fn(&mut Value)); 12] = [
        ("short spectrum", &|v| v["layers"][0]["dye"] = serde_json::json!([1.0, 2.0])),
        ("missing field", &|v| v["dmin"] = Value::Null),
        ("two layers", &|v| drop(v["layers"].as_array_mut().unwrap().pop())),
        ("negative width", &|v| v["developments"][0]["layers"][1]["sublayers"][0]["width"] = (-0.4).into()),
        ("zero grains", &|v| v["developments"][0]["layers"][1]["sublayers"][0]["grains_per_um2"] = 0.0.into()),
        ("matrix size", &|v| v["coupling"]["matrix"] = serde_json::json!([[0.1]])),
        ("interaction too strong", &|v| v["coupling"]["matrix"] = serde_json::json!([[2.0, 2.0, 2.0], [2.0, 2.0, 2.0], [2.0, 2.0, 2.0]])),
        ("unknown light", &|v| v["balance_illuminant"] = "moon".into()),
        ("no developments", &|v| v["developments"] = serde_json::json!([])),
        ("unknown polarity", &|v| v["polarity"] = "sideways".into()),
        ("schema", &|v| v["schema"] = 9.into()),
        ("bad speed", &|v| v["iso"] = (-5).into()),
    ];
    for (name, edit) in cases {
        assert!(broken(edit).is_err(), "{name} was accepted");
    }
    assert!(Profile::parse("{ not json").is_err());
    let dir = std::env::temp_dir().join(format!("silverfox-test-{}", std::process::id()));
    fs::create_dir_all(dir.join("film")).unwrap();
    fs::write(dir.join("film/bad.json"), "{}").unwrap();
    fs::write(dir.join("film/good.json"), &good).unwrap();
    let l = Library::load(&dir);
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(l.films.len(), 1);
    assert_eq!(l.errors.len(), 2, "the bad file and the missing print folder: {:?}", l.errors);
}

/// Test 10: every film, development and print material renders.
#[test]
fn every_profile_renders() {
    let l = lib();
    assert!(l.films.len() >= 29 && l.prints.len() >= 10, "{} films, {} prints", l.films.len(), l.prints.len());
    let mut r = random(17);
    let photo = Photo::new(24, 16, (0..24 * 16).map(|_| [r() as f32, r() as f32, r() as f32]).collect());
    let ok = |p: &Params| {
        let f = Renderer::new().render(&l, photo.view(), p, Space::DisplayP3).unwrap_or_else(|e| panic!("{p:?}: {e}"));
        assert!(f.rgb.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "{p:?}");
    };
    for f in &l.films {
        for d in 0..f.developments.len() {
            ok(&Params { film: f.id.clone(), development: d, interaction: 2.0, ..Params::default() });
        }
        for q in l.prints_for(f) {
            ok(&Params { film: f.id.clone(), print: Some(q.id.clone()), ..Params::default() });
        }
    }
    for filter in Filter::ALL {
        ok(&Params { film: "kodak_tri_x_400".into(), filter, ..Params::default() });
        ok(&Params { film: "kodak_portra_400".into(), filter, print_light: PrintLight::Camera, lab: Lab { minutes: Some(5.0), ..Lab::default() }, black: 1.0, ..Params::default() });
    }
}

/// The Rust engine against the independent Python one in filmprof/reference.py.
#[test]
fn matches_the_python_reference() {
    let v: Value = serde_json::from_str(include_str!("reference.json")).unwrap();
    let nums = |v: &Value| -> Vec<f64> { v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect() };
    let l = lib();
    let rgb: Vec<[f32; 3]> = v["rgb"].as_array().unwrap().iter().map(|c| std::array::from_fn(|k| nums(c)[k] as f32)).collect();
    for c in v["cases"].as_array().unwrap() {
        let id = c["film"].as_str().unwrap();
        let ev = c["ev"].as_f64().unwrap();
        let m = Material::new(l.find(id).unwrap(), 0, 1.0).unwrap();
        let table = m.exposure_table(Filter::None);
        let p = Params { ev, halation: 0.0, print: c["print"].as_str().map(Into::into), ..quiet(id) };
        for (i, x) in rgb.iter().enumerate() {
            let e = upsample::lookup(&table, *x);
            let (we, wd, ws) = (nums(&c["exposure"][i]), nums(&c["dye"][i]), nums(&c["screen"][i]));
            let a = m.develop(std::array::from_fn(|k| ((e[k].max(1e-6) as f64) / MID).log10() + m.h0 + STOP * ev));
            for k in 0..m.n {
                assert!((e[k] as f64 / we[k] - 1.0).abs() < 0.005, "{id} colour {i} layer {k}: exposure {} against {}", e[k], we[k]);
                assert!((a[k] - wd[k]).abs() < 0.004, "{id} colour {i} layer {k}: dye {} against {}", a[k], wd[k]);
            }
            // One flat picture per colour, so no blur can act.
            let s = Renderer::new().render(&l, Photo::new(4, 4, vec![*x; 16]).view(), &p, Space::Srgb).unwrap().rgb[5];
            let want: [f32; 3] = std::array::from_fn(|k| ws[k] as f32);
            let d = delta_e(screen_lab(s), screen_lab(want));
            assert!(d < 0.8, "{id} colour {i}: {s:?} against {want:?}, difference {d:.2}");
        }
    }
    // Film developed for longer, hotter, with other developers.
    for k in v["lab"].as_array().unwrap() {
        let id = k["film"].as_str().unwrap();
        let agitation = match k["agitation"].as_str().unwrap() {
            "gentle" => Agitation::Gentle,
            "continuous" => Agitation::Continuous,
            _ => Agitation::Normal,
        };
        let lab = Lab { bath: k["bath"].as_u64().unwrap() as usize, minutes: k["minutes"].as_f64(), celsius: k["celsius"].as_f64(), agitation };
        let m = Material::developed(l.find(id).unwrap(), &lab, 1.0).unwrap();
        for (h, want) in nums(&k["h"]).iter().zip(k["dye"].as_array().unwrap()) {
            for (i, w) in nums(want).iter().enumerate() {
                let d = m.dye_amount(i, m.p[i].at((m.h0 + h) as f32)) as f64;
                assert!((d - w).abs() < 0.005, "{id} {lab:?} layer {i} at {h}: dye {d:.4} against {w:.4}");
            }
        }
    }
    // The halo around one point of light, from its centre outwards.
    for k in v["halation"].as_array().unwrap() {
        let base = serde_json::from_value(k["base"].clone()).unwrap();
        let (n, want) = (k["n"].as_u64().unwrap() as usize, nums(&k["row"]));
        let mut dot = vec![0f32; n * n];
        dot[n / 2 * n + n / 2] = 1.0;
        let (cycles, mtf) = (nums(&k["cycles"]), nums(&k["mtf"]));
        let optics = halo::Optics { base: &base, density: k["density"].as_f64().unwrap(), halation: k["halation"].as_f64(), cycles: &cycles, mtf: &mtf, cloud_um: k["cloud"].as_f64().unwrap() };
        let mine = halo::spread(&dot, n, n, k["px"].as_f64().unwrap(), &optics);
        let top = want.iter().cloned().fold(0.0, f64::max);
        for (x, w) in want.iter().enumerate() {
            let m = mine[n / 2 * n + n / 2 + x] as f64;
            assert!((m - w).abs() < 0.01 * top, "{}: {x} pixels out {m:e}, Python {w:e}", k["base"]);
        }
    }
}

/// Developed crystal by crystal, every layer must reach its published density, and its published grain on average over the curve.
#[test]
fn crystals_match_the_sheets() {
    let l = lib();
    let mut wrong = Vec::new(); // all of them at the end: a run takes minutes
    for id in ["kodak_portra_400", "kodak_vision3_500t", "fujifilm_velvia_100", "kodak_tri_x_400"] {
        let film = l.find(id).unwrap();
        let m = Material::new(film, 0, 1.0).unwrap();
        let e = Emulsion::new(&m, film, 1.0);
        for i in 0..m.n {
            let r: Vec<_> = [0.1, 0.3, 0.6, 0.9].iter().enumerate().map(|(k, s)| e.measure(i, *s, 7 + k as u64)).collect();
            for r in &r {
                println!(
                    "{id:20} layer {i} ({:.2} x the profile's count): density {:.3} / {:.3}, rms x1000 {:.1} / {:.1}",
                    e.more[i], r.density, r.density_wanted, r.rms * 1e3, r.rms_wanted * 1e3
                );
                if (r.density - r.density_wanted).abs() >= 0.04 {
                    wrong.push(format!("{id} layer {i}: density {:.3}, wanted {:.3}", r.density, r.density_wanted));
                }
            }
            let off = r.iter().map(|r| (r.rms / r.rms_wanted).ln()).sum::<f64>() / r.len() as f64;
            // 256 spots are read, which leaves about 5 % chance error on each single figure.
            if off.abs() >= 0.1 {
                wrong.push(format!("{id} layer {i}: grain off by a factor {:.2}", off.exp()));
            }
            // In the deepest shadows a few large crystals stay finer than the formula says: up to 25 % with dye, more with opaque silver.
            if r[1..].iter().any(|r| (r.rms / r.rms_wanted).ln().abs() >= 0.25) {
                wrong.push(format!("{id} layer {i}: grain {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Crystals followed one by one must develop in the share the film's curve says.
#[test]
fn microscope_counts_agree_with_the_curve() {
    let l = lib();
    let p = Params { film: "kodak_portra_400".into(), interaction: 0.0, halation: 0.0, ..Params::default() };
    // Shares worked out from the profile in Python.
    for (grey, want) in [(0.02f32, 0.029), (0.184, 0.116), (1.5, 0.335)] {
        let s = silverfox_core::microscope::look(&l, &Photo::new(600, 400, vec![[grey; 3]; 600 * 400]), &p, (0.5, 0.5)).unwrap();
        assert!(s.frame.w > 1000 && s.frame.rgb.iter().flatten().all(|v| (0.0..=1.0).contains(v)));
        let share = s.developed as f64 / s.crystals as f64;
        println!("grey {grey}: {} crystals, {:.1} % developed", s.crystals, share * 100.0);
        assert!(s.crystals > 3000);
        assert!((share / want - 1.0).abs() < 0.3, "grey {grey}: {share:.3} developed, expected {want}");
    }
}

/// The slow and the fast engine must agree on colour and brightness, and neighbouring parts of a crystal render must join exactly.
#[test]
fn crystals_agree_with_the_fast_engine() {
    let l = lib();
    let colour = [0.28f32, 0.17, 0.11];
    for id in ["kodak_portra_400", "fujifilm_velvia_100", "kodak_tri_x_400"] {
        let p = Params { film: id.into(), frame_mm: 4.0, ..Params::default() };
        let photo = Photo::new(64, 64, vec![colour; 64 * 64]);
        let fast = Renderer::new().render(&l, photo.view(), &Params { grain: 0.0, ..p.clone() }, Space::Srgb).unwrap().rgb[0];
        let part = |x: f64, pixel_um: f64| {
            let c = Crystals { area_mm: Some([x, 1.0, 1.0, 1.0]), pixel_um, ..Crystals::default() };
            render_crystals(&l, photo.view(), &p, Space::Srgb, &c, &|_| ()).unwrap().0
        };
        let (a, b) = (part(1.0, 4.0), part(1.1, 4.0));
        assert_eq!((a.w, a.h), (250, 250));
        let off = |f: &Frame| {
            let mean: [f32; 3] = std::array::from_fn(|k| f.rgb.iter().map(|c| bake::decode(c[k] as f64)).sum::<f64>() as f32 / f.rgb.len() as f32);
            delta_e(screen_lab(mean.map(|v| encode(v as f64) as f32)), screen_lab(fast))
        };
        // The fast picture has no grain and published densities average light over 48 um, so compare at that size. In 4 um pixels grain is
        // strong, and the print's curve turns it into a shift of the mean that has nothing to do with the two engines agreeing.
        let d = off(&part(1.0, 50.0));
        println!("{id}: crystals and fast engine differ by {d:.2}, in 4 um pixels by {:.2}", off(&a));
        assert!(d < 1.0, "{id}: {d:.2}");
        // Grain of single crystals against the statistics, in pixels hardly larger than a dye cloud.
        let quick = Photo::new(250, 250, vec![colour; 250 * 250]);
        let quick = Renderer::new().render(&l, quick.view(), &Params { frame_mm: 1.0, ..p.clone() }, Space::Srgb).unwrap();
        let rms = |f: &Frame| {
            let mean = f.rgb.iter().map(|c| c[1] as f64).sum::<f64>() / f.rgb.len() as f64;
            (f.rgb.iter().map(|c| (c[1] as f64 - mean).powi(2)).sum::<f64>() / f.rgb.len() as f64).sqrt()
        };
        let ratio = rms(&quick) / rms(&a);
        println!("{id}: grain in 4 um pixels, statistics against crystals: {ratio:.2}");
        assert!((0.7..1.4).contains(&ratio), "{id}: {ratio:.2}");
        // 0.1 mm is 25 pixels: the same crystals must appear, shifted.
        for y in (0..250).step_by(7) {
            for x in 0..225 {
                let (u, v) = (a.rgb[y * 250 + x + 25], b.rgb[y * 250 + x]);
                assert!((0..3).all(|k| (u[k] - v[k]).abs() < 2e-3), "{id} at {x}, {y}: {u:?} against {v:?}");
            }
        }
    }
}

/// Development against what the makers publish: other times and temperatures for the same result, and pushed film.
#[test]
fn development_follows_the_published_times() {
    let l = lib();
    let dye = |m: &Material, h: f64| m.dye_amount(m.n / 2, m.p[m.n / 2].at((m.h0 + h) as f32)) as f64;
    // Speed gained at mid grey, in stops.
    let gain = |id: &str, lab: Lab| {
        let f = l.find(id).unwrap();
        let (a, b) = (Material::new(f, 0, 1.0).unwrap(), Material::developed(f, &lab, 1.0).unwrap());
        let want = dye(&a, 0.0);
        let rising = dye(&a, 0.5) > want;
        let h = (0..4000).map(|i| -2.0 + i as f64 * 1e-3).find(|h| (dye(&b, *h) >= want) == rising).unwrap();
        -h / STOP
    };
    // Kodak's table: Tri-X in D-76, 4 3/4 minutes at 24 C do the same as 6 3/4 at 20 C.
    let g = gain("kodak_tri_x_400", Lab { bath: 1, minutes: Some(4.75), celsius: Some(24.0), ..Lab::default() });
    assert!(g.abs() < 0.2, "Tri-X at 24 C: {g:+.2} stops");
    // Ilford's times for HP5 Plus in D-76: 9 1/2 minutes for EI 800, 12 1/2 for EI 1600. Kodak: E100 gains a stop in 8 minutes.
    for (id, bath, minutes, stops) in [("ilford_hp5_plus", 1, 9.5, 1.0), ("ilford_hp5_plus", 1, 12.5, 2.0), ("kodak_ektachrome_100", 0, 8.0, 1.0)] {
        let g = gain(id, Lab { bath, minutes: Some(minutes), ..Lab::default() });
        println!("{id}, {minutes} minutes: {g:+.2} stops, sold as {stops:+}");
        assert!((g - stops).abs() < 0.45, "{id} at {minutes} minutes: {g:+.2} stops");
    }
    // Portra 800 pushed one stop: the sheet's own curves, against 1.3 times the normal time.
    let f = l.find("kodak_portra_800").unwrap();
    let real = Material::new(f, 1, 1.0).unwrap();
    let mine = Material::developed(f, &Lab { minutes: Some(3.25 * 1.3), ..Lab::default() }, 1.0).unwrap();
    for i in 0..3 {
        for h in [-1.0, -0.5, 0.0, 0.5, 1.0, 1.5] {
            // The pushed curve counts exposure from a grey card metered at EI 1600, one stop less light.
            let (a, b) = (real.p[i].at((real.h0 + h) as f32), mine.p[i].at((mine.h0 + h - STOP) as f32));
            assert!((a - b).abs() < 0.15, "Portra 800 pushed, layer {i} at {h}: {b:.3}, published {a:.3}");
        }
    }
}

/// Kodak's published filter factors for Tri-X 400 in daylight.
#[test]
fn filters_match_published_factors() {
    let l = lib();
    let f = l.find("kodak_tri_x_400").unwrap();
    let s: Vec<f64> = f.layers[0].log_sensitivity.iter().map(|v| 10f64.powf(*v)).collect();
    for (filter, factor) in [(Filter::Yellow8, 2.0), (Filter::DeepYellow15, 2.5), (Filter::Red25, 8.0), (Filter::Green58, 6.0)] {
        let t = filter.spectrum();
        let sum = |f: &dyn Fn(usize) -> f64| (0..N).map(|i| s[i] * cie().d55[i] * f(i)).sum::<f64>();
        let got = sum(&|_| 1.0) / sum(&|i| t[i]);
        assert!((got / factor - 1.0f64).abs() < 0.1, "{filter:?}: {got:.2}, published {factor}");
    }
}

#[test]
fn colour_difference_formula() {
    // Sharma, Wu and Dalal's published CIEDE2000 test pairs.
    for (a, b, want) in [
        ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
        ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
        ([60.2574, -34.0099, 36.2677], [60.4626, -34.1751, 39.4387], 1.2644),
        ([2.0776, 0.0795, -1.1350], [0.9033, -0.0636, -0.5514], 0.9082),
    ] {
        assert!((delta_e(a, b) - want).abs() < 1e-3, "{} against {want}", delta_e(a, b));
    }
}

/// Files come back as they went out, and carry a colour profile.
#[test]
fn export_round_trip() {
    let mut r = random(23);
    let (w, h) = (33, 21);
    let frame = silverfox_core::render::Frame { w, h, rgb: (0..w * h).map(|_| [r() as f32, r() as f32, r() as f32]).collect() };
    let dir = std::env::temp_dir().join(format!("silverfox-export-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (t, j) = (dir.join("a.tif"), dir.join("a.jpg"));
    export::save(&t, &frame, Space::DisplayP3, 95).unwrap();
    export::save(&j, &frame, Space::Srgb, 95).unwrap();
    let back = image::open(&t).unwrap().into_rgb16();
    assert_eq!(back.dimensions(), (w as u32, h as u32));
    assert!(back.as_raw().iter().zip(frame.rgb.iter().flatten()).all(|(a, b)| (*a as f32 / 65535.0 - b).abs() < 1e-4));
    let bytes = fs::read(&j).unwrap();
    assert!(bytes.windows(11).any(|b| b == b"ICC_PROFILE"));
    assert_eq!(image::open(&j).unwrap().into_rgb8().dimensions(), (w as u32, h as u32));
    // Our own loader reads both, recognising the wide colour space by its embedded name or falling back to sRGB.
    assert!(Photo::load(&t).is_ok() && Photo::load(&j).is_ok());
    fs::remove_dir_all(&dir).unwrap();
    assert!((encode(bake::decode(0.5)) - 0.5).abs() < 1e-9);
    let m = Material::new(lib().find("fujifilm_velvia_100").unwrap(), 0, 1.0).unwrap();
    let white = Screen::new(&m, Look { glare: 0.0, black: 0.0, space: Space::Srgb }).direct(&m, [0.0; 3]);
    assert!(white.iter().all(|v| (v - 1.0).abs() < 2e-3), "clear film must be screen white: {white:?}");
}

/// A crop renders the same picture as the whole, so 100% view and export agree.
#[test]
fn crop_matches_whole() {
    let l = lib();
    let mut r = random(29);
    let photo = Photo::new(400, 300, (0..400 * 300).map(|_| [r() as f32 * 0.5, r() as f32 * 0.5, r() as f32 * 0.5]).collect());
    let p = Params { film: "kodak_portra_400".into(), frame_mm: 8.0, halation: 0.0, ..Params::default() };
    let whole = Renderer::new().render(&l, photo.view(), &p, Space::Srgb).unwrap();
    let part = Renderer::new().render(&l, photo.crop(100, 80, 200, 150).view(), &p, Space::Srgb).unwrap();
    for (x, y) in [(60, 60), (100, 75), (140, 90)] {
        let (a, b) = (part.rgb[y * 200 + x], whole.rgb[(y + 80) * 400 + x + 100]);
        assert!((0..3).all(|k| (a[k] - b[k]).abs() < 2e-3), "{a:?} against {b:?}");
    }
}

/// The film at any minute and magnification, against filmprof/live.py on an even grey card: the same crystals, the same averages, the same
/// pictures.
#[test]
fn live_view_matches_python() {
    let l = lib();
    let all: Value = serde_json::from_str(&fs::read_to_string(root().join("core/tests/live.json")).unwrap()).unwrap();
    let list = |v: &Value| -> Vec<f64> { v.as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect() };
    for h in all["hash"].as_array().unwrap() {
        let v = list(&h["in"]);
        let got = silverfox_core::live::hashed(v[0] as i32, v[1] as i32, v[2] as u32, v[3] as i32);
        assert_eq!(got.map(f64::from).to_vec(), list(&h["out"]));
    }
    let grey = Photo::new(300, 200, vec![[0.184; 3]; 300 * 200]);
    let mut wrong = Vec::new();
    for (id, want) in all["films"].as_object().unwrap() {
        let v = Live::new(&l, &grey, &Params { recover: 0.0, film: id.clone(), ..Params::default() }).unwrap();
        let mut near = |a: f64, b: f64, off: f64, what: String| {
            if (a - b).abs() > off {
                wrong.push(format!("{id} {what}: {a:.4} against {b:.4}"));
            }
        };
        near(v.life_minutes(), want["life_minutes"].as_f64().unwrap(), 0.01, "life".into());

        let mut found = v.crystals((0.0, 0.0, 2.0, 2.0));
        let mut expected: Vec<Vec<f64>> = want["crystals"].as_array().unwrap().iter().map(list).collect();
        found.sort_by(|a, b| (a.id, a.x, a.y).partial_cmp(&(b.id, b.x, b.y)).unwrap());
        expected.sort_by(|a, b| (a[0], a[1], a[2]).partial_cmp(&(b[0], b[1], b[2])).unwrap());
        assert_eq!(found.len(), expected.len(), "{id}: crystals between 0 and 2 um");
        let mut other = 0;
        for (c, e) in found.iter().zip(&expected) {
            assert_eq!(c.id as f64, e[0], "{id}");
            assert!((c.x - e[1]).abs() < 1e-3 && (c.y - e[2]).abs() < 1e-3 && (c.diameter - e[4]).abs() < 1e-3, "{id}: {c:?} against {e:?}");
            // A photon more or less, or a crystal that just misses its six, can come from rounding.
            other += usize::from((c.photons - e[5]).abs() > 1.0 + 0.01 * e[5] || c.start.is_some() != (e[6] >= 0.0));
        }
        assert!(other <= 2 + found.len() / 100, "{id}: {other} of {} crystals behave differently", found.len());

        let middle = (v.frame_um.0 / 2.0, v.frame_um.1 / 2.0);
        let first = v.stages[0].to;
        for s in want["steps"].as_array().unwrap() {
            let run = s["run"].as_f64().unwrap();
            let m = v.at(run * first, middle);
            for (k, (dev, area)) in list(&s["development"]).iter().zip(list(&s["silver_area"])).enumerate() {
                near(m.development[k] as f64, *dev, 0.01, format!("development at {run}, layer {k}"));
                near(m.silver[k] as f64, area, 0.02 + 0.01 * area, format!("silver at {run}, layer {k}"));
                near(m.held_back[k] as f64, s["held_back_stops"][k].as_f64().unwrap(), 0.03, format!("held back at {run}, layer {k}"));
            }
        }
        for q in want["pictures"].as_array().unwrap() {
            let n = |k: usize| q[k].as_f64().unwrap();
            let minute = if n(0) < 1.0 { n(0) * first } else { first + n(1) * (v.minutes() - first) };
            let show = if q[5].as_bool().unwrap() { Show::Cut } else { Show::Film };
            let shot = Shot { show, minute, view: Some((middle.0, middle.1, n(4))), size: (320, 180), bleached: n(2) as f32, fixed: n(3) as f32, ..Shot::default() };
            let f = v.picture(&shot);
            assert!(f.rgb.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "{id}: {shot:?}");
            for (c, want) in list(&q[6]).iter().enumerate() {
                let mean = f.rgb.iter().map(|p| p[c] as f64).sum::<f64>() / f.rgb.len() as f64;
                near(mean, *want, 0.02, format!("picture {:?}, colour {c}", &q.as_array().unwrap()[..6]));
            }
        }
        // A scan and a print of the finished film, and one layer alone.
        for (show, layer) in [(Show::Positive { tune: 0.0, grown: 1.0 }, None), (Show::Positive { tune: 1.0, grown: 1.0 }, None), (Show::Film, Some(0))] {
            let f = v.picture(&Shot { show, layer, minute: v.minutes(), view: Some((0.0, 0.0, 60.0)), size: (160, 100), fixed: 1.0, ..Shot::default() });
            assert!(f.rgb.iter().flatten().all(|v| (0.0..=1.0).contains(v)), "{id}: {show:?}");
        }
    }
    // Published pushes come without a time; the minutes are worked out, and the view still ends on the published curve.
    for (id, pushes) in all["pushes"].as_object().unwrap() {
        for q in pushes.as_array().unwrap() {
            let (dev, want) = (q["development"].as_u64().unwrap() as usize, q["minutes"].as_f64().unwrap());
            let v = Live::new(&l, &flat(0.184, 64), &Params { development: dev, ..quiet(id) }).unwrap();
            let minutes = v.stages[0].to;
            assert!(v.about && (minutes - want).abs() < 0.03 * want, "{id} {}: {minutes} against {want} min", q["name"]);
            let m = Material::new(l.find(id).unwrap(), dev, 1.0).unwrap();
            let end = v.at(v.minutes(), (18000.0, 18000.0)).density;
            for i in 0..m.n {
                let engine = m.dye_amount(i, m.p[i].at(m.h0 as f32));
                assert!((end[i] - engine).abs() < 0.06 + 0.05 * engine, "{id} {} layer {i}: {} against {engine}", q["name"], end[i]);
            }
        }
    }
    assert!(Live::new(&l, &flat(0.184, 64), &quiet("kodak_kodachrome_64")).is_err());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Long development and steep print film amplify any cast between the two engines.
#[test]
fn crystals_stay_neutral_when_pushed() {
    let l = lib();
    for (id, minutes) in [("kodak_vision3_500t", 4.5), ("kodak_vision3_200t", 4.5), ("kodak_ultramax_400", 4.88)] {
        let p = Params { film: id.into(), frame_mm: 4.0, grain: 0.0, lab: Lab { minutes: Some(minutes), ..Lab::default() }, ..Params::default() };
        let photo = flat(0.184, 64);
        let fast = Renderer::new().render(&l, photo.view(), &p, Space::Srgb).unwrap().rgb[0];
        let c = Crystals { area_mm: Some([1.0, 1.0, 1.0, 1.0]), pixel_um: 50.0, ..Crystals::default() };
        let f = render_crystals(&l, photo.view(), &p, Space::Srgb, &c, &|_| ()).unwrap().0;
        let mean: [f32; 3] = std::array::from_fn(|k| encode(f.rgb.iter().map(|c| bake::decode(c[k] as f64)).sum::<f64>() / f.rgb.len() as f64) as f32);
        let d = delta_e(screen_lab(mean), screen_lab(fast));
        println!("{id} at {minutes} min: crystals and fast engine differ by {d:.2}");
        assert!(d < 1.0, "{id}: {d:.2}, {mean:?} against {fast:?}");
    }
}

/// A pixel put together from the graphics card's tables, the way its program does it, against the picture of the reference.
#[test]
fn tables_rebuild_the_live_picture() {
    let l = lib();
    let blend = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t) };
    // Between points, as a texture is read.
    let cube = |c: &Cube, d: [f32; 3]| -> [f32; 3] {
        let n: [usize; 3] = if c.rgb.len() == c.size { [c.size, 1, 1] } else { [c.size; 3] };
        let t: [f32; 3] = std::array::from_fn(|k| ((d[k] - c.low[k]) / (c.high[k] - c.low[k])).clamp(0.0, 1.0) * (n[k] - 1) as f32);
        let mut out = [0f32; 3];
        for corner in 0..8 {
            let (mut place, mut weight) = (0, 1.0);
            for k in 0..3 {
                let (i, f) = (t[k] as usize, t[k].fract());
                let up = corner >> k & 1;
                weight *= if up == 1 { f } else { 1.0 - f };
                place = place * n[k] + (i + up).min(n[k] - 1);
            }
            (0..3).for_each(|k| out[k] += weight * c.rgb[place][k]);
        }
        out
    };
    let line = |a: &[[f32; 4]], axis: (f32, f32), x: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|i| {
            let t = ((x[i] - axis.0) / (axis.1 - axis.0)).clamp(0.0, 1.0) * (POINTS - 1) as f32;
            let k = (t as usize).min(POINTS - 2);
            a[k][i] + (a[k + 1][i] - a[k][i]) * (t - k as f32)
        })
    };
    let mut wrong = Vec::new();
    let films = [("kodak_portra_400", 0), ("kodak_portra_800", 2), ("kodak_vision3_500t", 0), ("kodak_tri_x_400", 0), ("fujifilm_velvia_100", 0), ("kodak_kodachrome_64", 0)];
    for (id, development) in films {
        for colour in [[0.184f32; 3], [0.6, 0.25, 0.06], [0.01, 0.02, 0.05]] {
            let p = Params { development, ev: 0.5, recover: 0.0, ..quiet(id) };
            let photo = Photo::new(60, 40, vec![colour; 2400]);
            let start = std::time::Instant::now();
            let e = Exposed::new(&l, &photo, &p).unwrap();
            let between = start.elapsed();
            let t = Tables::new(&l, &e, &p).unwrap();
            println!("{id}: exposed in {between:.1?}, tables in {:.1?}", start.elapsed() - between);
            let x = e.light[0].map(|v| v + t.ev_log);
            let step = |k: usize| -> ([f32; 3], [f32; 3]) {
                let row = |r: usize| &t.curves[(k * ROWS + r) * POINTS..][..POINTS];
                let first = line(row(0), t.axis, x);
                let left = std::array::from_fn(|i| x[i] - (0..3).map(|j| t.matrix[k][i][j] * first[j]).sum::<f32>());
                (line(row(1), t.axis, left), line(row(3), t.axis, left))
            };
            let finished: [f32; 3] = {
                let dev = step(10).0;
                std::array::from_fn(|i| if i >= t.layers { 0.0 } else if t.slide { (t.amax[i] - dev[i]).max(0.0) } else { dev[i].min(t.amax[i]) })
            };
            let mut near = |what: &str, got: [f32; 3], want: [f32; 3]| {
                if (0..3).any(|k| (got[k] - want[k]).abs() > 0.025) {
                    wrong.push(format!("{id} {colour:?} {what}: {got:.3?} against {want:.3?}"));
                }
            };

            // The finished picture, also for film whose development cannot be followed.
            let positive = match &t.positive {
                Positive::Slide(c) => cube(c, finished),
                Positive::Print { log, balanced, axis, curve, paper, .. } => {
                    let h = cube(log, finished);
                    cube(paper, line(curve, *axis, std::array::from_fn(|k| h[k] + balanced[k])))
                }
            };
            // Read between table points, saturated colours near the screen's limits are a little off.
            let exact = Renderer::new().render(&l, photo.view(), &p, Space::Srgb).unwrap().rgb[820];
            let off = delta_e(screen_lab(positive), screen_lab(exact));
            assert!(off < 2.0, "{id} {colour:?} positive: {off:.2}, {positive:?} against {exact:?}");
            assert_eq!(t.watchable, id != "kodak_kodachrome_64");
            if !t.watchable {
                continue;
            }

            let v = Live::new(&l, &photo, &p).unwrap();
            let shot = Shot { size: (60, 40), ..Shot::default() };
            // Half-way through the fourth tenth of the (first) development, before the bleach: dye, black silver and pale salt.
            let run = 0.35;
            let (a, b) = (step(3), step(4));
            let (dev, silver) = (blend(a.0, b.0, 0.5), blend(a.1, b.1, 0.5));
            let dye = if t.slide { [0.0; 3] } else { dev };
            let lamp = 1.0 + (t.lamp - 1.0) * if t.slide { 0.0 } else { run };
            let lit = |d: [f32; 3], lamp: f32| cube(&t.film, d).map(|c| c.powf(2.2) * lamp).map(|c| (c / (1.0 + (c - 0.8).max(0.0))).powf(1.0 / 2.2));
            let (cream, soot) = ([0.96, 0.94, 0.89], [0.08f32; 3]);
            let mut spots = [soot, soot, soot, lit(dye, lamp)];
            let mut part = [0.0, 0.0, 0.0, 1.0f32];
            for i in (0..t.layers).rev() {
                let clear = (-(if t.layers == 3 { 0.17 } else { 0.34 }) * (t.area[i] - silver[i]).max(0.0)).exp();
                let open = if t.dyed { (-silver[i]).exp() } else { 1.0 };
                for j in i + 1..4 {
                    part[i] += part[j] * (1.0 - open);
                    part[j] *= open;
                    spots[j] = blend(cream, spots[j], clear);
                }
                spots[i] = blend(cream, soot, clear.sqrt());
            }
            let film = std::array::from_fn(|c| (0..4).map(|j| part[j] * spots[j][c].powf(2.2)).sum::<f32>().min(1.0).powf(1.0 / 2.2));
            near("development", film, v.picture(&Shot { minute: run as f64 * t.minutes, ..shot }).rgb[820]);
            let minute = t.minutes + t.second_minutes;
            near("finished film", lit(finished, t.lamp), v.picture(&Shot { minute, bleached: 1.0, fixed: 1.0, ..shot }).rgb[820]);
            if let Positive::Print { log, unbalanced, axis, curve, paper, .. } = &t.positive {
                let h = cube(log, finished);
                let raw = cube(paper, line(curve, *axis, std::array::from_fn(|k| h[k] + unbalanced[k])).map(|d| d * 0.5));
                near("raw scan", raw, v.picture(&Shot { minute, show: Show::Positive { tune: 0.0, grown: 0.5 }, ..shot }).rgb[820]);
            }
            assert_eq!(t.classes.len(), t.classes.iter().map(|c| c.id).collect::<std::collections::BTreeSet<_>>().len(), "{id}: crystal classes need different hashes");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn one_shot_export_matches_every_cached_pixel() {
    let library = lib();
    let mut rng = random(53);
    for (id, w, h) in [("kodak_portra_400", 323, 217), ("kodak_tri_x_400", 125, 267), ("fujifilm_velvia_100", 301, 89)] {
        // Uneven borders, sparse clipped highlights and texture exercise the
        // entire padded FFT, interaction, deterministic grain and print.
        let rgb = (0..w * h).map(|i| {
            if i % 127 == 0 { [1.0, 0.95, 0.7] } else { std::array::from_fn(|_| (rng() * 0.45) as f32) }
        }).collect();
        let photo = Photo::new(w, h, rgb);
        let p = Params { film: id.into(), recover: 1.0, frame_mm: 3.0, seed: 777, ..Params::default() };
        let reference = Renderer::new().render(&library, photo.view(), &p, Space::Srgb).unwrap();
        let actual = silverfox_core::render::render_once(&library, photo, &p, Space::Srgb).unwrap();
        assert_eq!((actual.w, actual.h), (w, h));
        assert_eq!(actual.rgb.len(), w * h);
        for (i, (a, b)) in actual.rgb.iter().zip(&reference.rgb).enumerate() {
            assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "{id} pixel {i}");
        }
    }
}

#[test]
fn creative_edge_is_local_and_matches_one_shot_at_each_setting() {
    let library = lib();
    let mut renderer = Renderer::new();
    let (w, h) = (1152, 96);
    let edge = Photo::new(w, h, (0..w * h).map(|i| {
        let x = i % w;
        if x < w / 2 { [1.0; 3] } else { [0.015; 3] }
    }).collect());
    let mut p = Params { recover: 1.0, ..quiet("kodak_portra_400") };
    let stock = renderer.render(&library, edge.view(), &p, Space::Srgb).unwrap();
    for (strength, spread) in [(0.0, 0.45), (35.0, 0.45), (100.0, 0.45), (100.0, 1.20)] {
        p.creative_halation = Some(halo::CreativeHalation { strength, spread });
        let cached = renderer.render(&library, edge.view(), &p, Space::Srgb).unwrap();
        let full = silverfox_core::render::render_once(&library, edge.clone(), &p, Space::Srgb).unwrap();
        assert!(cached.rgb == full.rgb, "preview/export differ");
        let band = |lo: usize, hi: usize| {
            let mut delta = [0.0; 3];
            for y in 0..h {
                for x in lo..hi {
                    let i = y * w + x;
                    for k in 0..3 {
                        delta[k] += (full.rgb[i][k] - stock.rgb[i][k]).abs() as f64;
                    }
                }
            }
            delta.map(|v| v * 255.0 / ((hi - lo) * h) as f64)
        };
        let near = band(w / 2 + 6, w / 2 + 18);
        let tail = band(w / 2 + 48, w / 2 + 64);
        let bright = band(0, 128);
        let dark = band(w - 128, w);
        println!("edge strength {strength} spread {spread} near {near:.3?} tail {tail:.3?} bright {bright:.5?} dark {dark:.5?}");
        assert!(bright.into_iter().chain(dark).all(|v| v < 0.01));
        if strength == 0.0 {
            assert!(stock.rgb == full.rgb);
        } else {
            assert!(near[0] > 20.0 && near[0] > near[2] * 2.0);
            assert_eq!(tail[0] > 10.0, spread > 1.0);
        }
    }
    p.creative_halation = None;
    assert!(renderer.render(&library, edge.view(), &p, Space::Srgb).unwrap().rgb == stock.rgb);
}

#[test]
fn black_mist_is_local_and_matches_export() {
    let library = lib();
    let mut renderer = Renderer::new();
    // Odd dimensions exercise both sides of the bounded highlight grid.
    // Include an unclipped reflection below the old 0.35 cutoff.
    for (w, bright) in [(513, 0.30), (1025, 1.0)] {
        let h = 95;
        let photo = Photo::new(w, h, (0..w * h).map(|i| {
            if i % w < w / 2 { [bright; 3] } else { [0.01; 3] }
        }).collect());
        let mut p = Params { halation: 0.0, ..quiet("kodak_portra_400") };
        let stock = renderer.render(&library, photo.view(), &p, Space::Srgb).unwrap();
        let near = (h / 2) * w + w / 2 + w / 100;
        let mut previous = stock.rgb[near][1];
        for level in silverfox_core::BlackMist::ALL.into_iter().skip(1) {
            p.black_mist = level;
            let preview = renderer.render(&library, photo.view(), &p, Space::Srgb).unwrap();
            let full = silverfox_core::render::render_once(&library, photo.clone(), &p, Space::Srgb).unwrap();
            assert!(preview.rgb == full.rgb);
            assert!(preview.rgb[near][1] > previous);
            previous = preview.rgb[near][1];
            for x in [w / 4, 3 * w / 4] {
                let i = h / 2 * w + x;
                assert!((preview.rgb[i][1] - stock.rgb[i][1]).abs() < 0.0001);
            }
        }
        // Strong must be visible even on the dimmer edge at 1% of the frame.
        assert!(previous - stock.rgb[near][1] > 0.03);
        p.black_mist = silverfox_core::BlackMist::Off;
        assert!(renderer.render(&library, photo.view(), &p, Space::Srgb).unwrap().rgb == stock.rgb);
    }
}

#[test]
fn black_mist_strength_override_preserves_desktop_default_tint_and_off_equivalence() {
    use silverfox_core::BlackMist;

    // Pin desktop default strengths (unchanged).
    assert_eq!(BlackMist::Off.strength(), 0.0);
    assert_eq!(BlackMist::Subtle.strength(), 0.12);
    assert_eq!(BlackMist::Medium.strength(), 0.36);
    assert_eq!(BlackMist::Strong.strength(), 0.72);

    // Pin effective_black_mist_strength semantics, including Off immunity and invalid-override fallback.
    let mut check = Params::default();
    assert_eq!(check.effective_black_mist_strength(), 0.0);
    check.black_mist_strength = Some(1.44);
    assert_eq!(check.effective_black_mist_strength(), 0.0);
    check.black_mist = BlackMist::Subtle;
    assert_eq!(check.effective_black_mist_strength(), 1.44);
    check.black_mist_strength = None;
    assert_eq!(check.effective_black_mist_strength(), 0.12);
    check.black_mist_strength = Some(f32::NAN);
    assert_eq!(check.effective_black_mist_strength(), 0.12);
    check.black_mist_strength = Some(-0.5);
    assert_eq!(check.effective_black_mist_strength(), 0.12);

    let library = lib();
    let mut renderer = Renderer::new();
    let (w, h) = (513, 95);
    let neutral = Photo::new(w, h, (0..w * h).map(|i| {
        if i % w < w / 2 { [1.0; 3] } else { [0.01; 3] }
    }).collect());
    let base = Params { halation: 0.0, ..quiet("kodak_portra_400") };
    let stock = renderer.render(&library, neutral.view(), &base, Space::Srgb).unwrap();

    // Off with a non-None strength override stays bit-identical to legacy Off.
    let off_override = renderer.render(
        &library,
        neutral.view(),
        &Params { black_mist: BlackMist::Off, black_mist_strength: Some(1.44), ..base.clone() },
        Space::Srgb,
    ).unwrap();
    assert!(off_override.rgb.iter().zip(&stock.rgb).all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits)));

    let near = (h / 2) * w + w / 2 + w / 100;
    let mut prev_mobile = stock.rgb[near][1];
    for (level, mobile_strength) in [
        (BlackMist::Subtle, 0.24f32),
        (BlackMist::Medium, 0.72f32),
        (BlackMist::Strong, 1.44f32),
    ] {
        let desktop_p = Params { black_mist: level, black_mist_strength: None, ..base.clone() };
        let desktop = renderer.render(&library, neutral.view(), &desktop_p, Space::Srgb).unwrap();
        let mobile_p = Params { black_mist: level, black_mist_strength: Some(mobile_strength), ..base.clone() };
        let mobile = renderer.render(&library, neutral.view(), &mobile_p, Space::Srgb).unwrap();
        let full = silverfox_core::render::render_once(&library, neutral.clone(), &mobile_p, Space::Srgb).unwrap();

        assert!(mobile.rgb == full.rgb, "preview and one-shot export must match for {level:?}");
        assert!(mobile.rgb[near][1] > desktop.rgb[near][1], "override must exceed desktop for {level:?}");
        assert!(mobile.rgb[near][1] > prev_mobile, "ordering must hold for {level:?}");
        prev_mobile = mobile.rgb[near][1];
        for x in [w / 4, 3 * w / 4] {
            let i = (h / 2) * w + x;
            assert!((mobile.rgb[i][1] - stock.rgb[i][1]).abs() < 0.0001);
        }
    }

    // Flat field remains unchanged even at high override strength.
    let uniform = flat(0.6, 64);
    let flat_stock = renderer.render(&library, uniform.view(), &base, Space::Srgb).unwrap();
    let flat_strong = renderer.render(
        &library,
        uniform.view(),
        &Params { black_mist: BlackMist::Strong, black_mist_strength: Some(1.44), ..base.clone() },
        Space::Srgb,
    ).unwrap();
    assert!(flat_strong.rgb.iter().zip(&flat_stock.rgb).all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)));

    // Coloured bright light keeps its tint at high override strength.
    let red_edge = Photo::new(w, h, (0..w * h).map(|i| {
        if i % w < w / 2 { [1.0, 0.04, 0.04] } else { [0.01; 3] }
    }).collect());
    let red_stock = renderer.render(&library, red_edge.view(), &base, Space::Srgb).unwrap();
    let red_strong = renderer.render(
        &library,
        red_edge.view(),
        &Params { black_mist: BlackMist::Strong, black_mist_strength: Some(1.44), ..base.clone() },
        Space::Srgb,
    ).unwrap();
    let dr = red_strong.rgb[near][0] - red_stock.rgb[near][0];
    let db = red_strong.rgb[near][2] - red_stock.rgb[near][2];
    assert!(dr > 0.05 && dr > db.abs() * 2.0, "red glow must preserve hue: dr={dr}, db={db}");

    // High strength stays finite and avoids dark cores on bright unclipped RAW-like highlights.
    let n = 128;
    let neon = Photo::new(n, n, (0..n * n).map(|i| {
        let (x, y) = (i % n, i / n);
        if x.abs_diff(n / 2) <= 6 && y.abs_diff(n / 2) <= 6 { [4.0, 0.01, 0.01] } else { [0.01; 3] }
    }).collect());
    let neon_strong = renderer.render(
        &library,
        neon.view(),
        &Params { black_mist: BlackMist::Strong, black_mist_strength: Some(1.44), recover: 0.0, ..base.clone() },
        Space::Srgb,
    ).unwrap();
    assert!(neon_strong.rgb.iter().flatten().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    let core_r = neon_strong.rgb[(n / 2) * n + (n / 2)][0];
    let corner_r = neon_strong.rgb[0][0];
    assert!(core_r > corner_r + 0.2, "bright highlight core must stay bright: core={core_r}, corner={corner_r}");

    // Halation remains independent: Off with halation matches legacy, Strong adds diffusion on top.
    let halo_off = renderer.render(&library, neutral.view(), &Params { halation: 2.0, ..base.clone() }, Space::Srgb).unwrap();
    let halo_off_override = renderer.render(
        &library,
        neutral.view(),
        &Params { halation: 2.0, black_mist: BlackMist::Off, black_mist_strength: Some(1.44), ..base.clone() },
        Space::Srgb,
    ).unwrap();
    assert!(halo_off_override.rgb.iter().zip(&halo_off.rgb).all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits)));
    let halo_strong = renderer.render(
        &library,
        neutral.view(),
        &Params { halation: 2.0, black_mist: BlackMist::Strong, black_mist_strength: Some(1.44), ..base },
        Space::Srgb,
    ).unwrap();
    assert!(halo_strong.rgb[near][1] > halo_off.rgb[near][1]);
}
