use image::{DynamicImage, ExtendedColorType, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::{Value, json};
use silverfox_core::{
    Crystals, Library, Params, Photo, Renderer,
    bake::Space,
    export,
    render::render_crystals,
};
use silverfox_mobile::{catalog, render};
use std::{
    fs::{self, File},
    io::Cursor,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

fn real_profiles_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles")
}

fn synthetic_rgb(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| {
        let r = ((x * 255) / w.max(1)) as u8;
        let g = ((y * 255) / h.max(1)) as u8;
        let b = (((x + y) * 127) / (w + h).max(1)) as u8;
        Rgb([r, g, b])
    })
}

fn encode_jpeg(img: &RgbImage, quality: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(img.as_raw(), img.width(), img.height(), ExtendedColorType::Rgb8)
        .expect("encode synthetic jpeg");
    out
}

fn encode_png_rgb(img: &RgbImage) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgb8(img.clone())
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("encode synthetic rgb png");
    out
}

fn encode_png_rgba(img: &RgbaImage) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .expect("encode synthetic rgba png");
    out
}

fn inject_jpeg_segment(mut jpeg: Vec<u8>, marker: u8, payload: &[u8]) -> Vec<u8> {
    assert!(jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8);
    let mut seg = Vec::with_capacity(4 + payload.len());
    seg.push(0xFF);
    seg.push(marker);
    seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(payload);
    jpeg.splice(2..2, seg);
    jpeg
}

fn inject_exif_orientation_6(jpeg: Vec<u8>) -> Vec<u8> {
    // Little-endian TIFF EXIF with a single IFD0 entry: Orientation (0x0112) = 6 (Rotate 90 CW).
    let exif: &[u8] = &[
        b'E', b'x', b'i', b'f', 0, 0, // EXIF header
        b'I', b'I', 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00, // TIFF LE header, IFD0 at offset 8
        0x01, 0x00, // 1 directory entry
        0x12, 0x01, // Tag 0x0112 (Orientation)
        0x03, 0x00, // Type SHORT
        0x01, 0x00, 0x00, 0x00, // Count 1
        0x06, 0x00, 0x00, 0x00, // Value 6 (Rotate 90 CW)
        0x00, 0x00, 0x00, 0x00, // Next IFD offset 0
    ];
    inject_jpeg_segment(jpeg, 0xE1, exif)
}

fn inject_icc_profile(jpeg: Vec<u8>, icc: &[u8]) -> Vec<u8> {
    let mut payload = b"ICC_PROFILE\0\x01\x01".to_vec();
    payload.extend_from_slice(icc);
    inject_jpeg_segment(jpeg, 0xE2, &payload)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + data.len());
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32_ieee(&crc_input).to_be_bytes());
    out
}

fn insert_png_chunk_after_ihdr(mut png: Vec<u8>, kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    // 8-byte PNG signature + 25-byte IHDR chunk = offset 33.
    assert!(png.len() >= 33 && &png[0..8] == b"\x89PNG\r\n\x1a\n" && &png[12..16] == b"IHDR");
    let chunk = png_chunk(kind, data);
    png.splice(33..33, chunk);
    png
}

fn minimal_png_header(width: u32, height: u32, color_type: u8) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(color_type);
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&png_chunk(b"IEND", &[]));
    out
}

fn parse_json(raw: &str) -> Value {
    serde_json::from_str(raw).expect("valid JSON envelope")
}

fn assert_error_code(res: Result<String, String>, expected_code: &str) -> Value {
    let err_json = res.expect_err("expected error response");
    let v = parse_json(&err_json);
    assert_eq!(v["v"], 1);
    assert_eq!(v["ok"], false);
    assert_eq!(v["code"], expected_code, "full error envelope: {v}");
    let msg = v["message"].as_str().expect("error message string");
    assert!(!msg.is_empty());
    v
}

#[test]
fn catalog_lists_actual_sorted_profiles() {
    let profiles = real_profiles_dir();
    let raw = catalog(&profiles).expect("catalog should succeed on repo profiles");
    let v = parse_json(&raw);

    assert_eq!(v["v"], 1);
    assert_eq!(v["ok"], true);

    let films = v["films"].as_array().expect("films array");
    let prints = v["prints"].as_array().expect("prints array");
    assert!(!films.is_empty());
    assert!(!prints.is_empty());

    // Verify sorted order (maker, name, id).
    let film_keys: Vec<(&str, &str, &str)> = films
        .iter()
        .map(|f| {
            (
                f["maker"].as_str().unwrap(),
                f["name"].as_str().unwrap(),
                f["id"].as_str().unwrap(),
            )
        })
        .collect();
    let mut sorted_film_keys = film_keys.clone();
    sorted_film_keys.sort();
    assert_eq!(film_keys, sorted_film_keys);

    let print_keys: Vec<(&str, &str, &str)> = prints
        .iter()
        .map(|p| {
            (
                p["maker"].as_str().unwrap(),
                p["name"].as_str().unwrap(),
                p["id"].as_str().unwrap(),
            )
        })
        .collect();
    let mut sorted_print_keys = print_keys.clone();
    sorted_print_keys.sort();
    assert_eq!(print_keys, sorted_print_keys);

    // Check required schema keys and semantics on representative films.
    let portra = films
        .iter()
        .find(|f| f["id"] == "kodak_portra_400")
        .expect("kodak_portra_400 present");
    assert_eq!(portra["maker"], "Kodak");
    assert_eq!(portra["process"], "C-41");
    assert_eq!(portra["quality"], "sheet");
    assert_eq!(portra["iso"], 400);
    assert_eq!(portra["reversal"], false);
    assert_eq!(portra["bw"], false);
    assert_eq!(portra["defaultPrint"], "generic_lab_scan");
    assert!(portra["developments"].as_array().unwrap().len() >= 1);
    assert!(
        portra["printIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "generic_lab_scan")
    );
    assert!(portra["sources"].is_object());

    let trix = films
        .iter()
        .find(|f| f["id"] == "kodak_tri_x_400")
        .expect("kodak_tri_x_400 present");
    assert_eq!(trix["reversal"], false);
    assert_eq!(trix["bw"], true);
    assert_eq!(trix["defaultPrint"], "ilford_multigrade_iv_rc");
    assert!(trix["developments"].as_array().unwrap().len() >= 2);
    assert!(
        trix["printIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "ilford_multigrade_iv_rc")
    );
    assert!(
        !trix["printIds"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| id == "generic_lab_scan")
    );

    let e100 = films
        .iter()
        .find(|f| f["id"] == "kodak_ektachrome_100")
        .expect("kodak_ektachrome_100 present");
    assert_eq!(e100["reversal"], true);
    assert_eq!(e100["bw"], false);
    assert!(e100["defaultPrint"].is_null());
    assert_eq!(e100["printIds"].as_array().unwrap().len(), 0);

    let mg = prints
        .iter()
        .find(|p| p["id"] == "ilford_multigrade_iv_rc")
        .expect("ilford_multigrade_iv_rc present");
    assert_eq!(mg["maker"], "Ilford");
    assert_eq!(mg["quality"], "sheet");
    assert!(mg["grades"].as_array().unwrap().len() >= 7);
    assert!(mg["sources"].is_object());
}

#[test]
fn catalog_fails_on_missing_malformed_and_duplicate_profiles() {
    let tmp = TempDir::new().unwrap();

    // Missing directory.
    let missing = tmp.path().join("does_not_exist");
    let err = assert_error_code(catalog(&missing), "PROFILES");
    assert!(
        !err["message"]
            .as_str()
            .unwrap()
            .contains(&tmp.path().to_string_lossy().to_string()),
        "error message must be sanitized and not leak host paths"
    );

    // Missing print/ subfolder.
    let no_print = tmp.path().join("no_print");
    fs::create_dir_all(no_print.join("film")).unwrap();
    fs::copy(
        real_profiles_dir().join("film/kodak_portra_400.json"),
        no_print.join("film/kodak_portra_400.json"),
    )
    .unwrap();
    assert_error_code(catalog(&no_print), "PROFILES");

    // Malformed JSON profile.
    let malformed = tmp.path().join("malformed");
    fs::create_dir_all(malformed.join("film")).unwrap();
    fs::create_dir_all(malformed.join("print")).unwrap();
    fs::write(malformed.join("film/broken.json"), "{ not valid json").unwrap();
    fs::copy(
        real_profiles_dir().join("print/generic_lab_scan.json"),
        malformed.join("print/generic_lab_scan.json"),
    )
    .unwrap();
    assert_error_code(catalog(&malformed), "PROFILES");

    // Duplicate profile ID.
    let dup = tmp.path().join("duplicate");
    fs::create_dir_all(dup.join("film")).unwrap();
    fs::create_dir_all(dup.join("print")).unwrap();
    fs::copy(
        real_profiles_dir().join("film/kodak_portra_400.json"),
        dup.join("film/a.json"),
    )
    .unwrap();
    fs::copy(
        real_profiles_dir().join("film/kodak_portra_400.json"),
        dup.join("film/b.json"),
    )
    .unwrap();
    fs::copy(
        real_profiles_dir().join("print/generic_lab_scan.json"),
        dup.join("print/generic_lab_scan.json"),
    )
    .unwrap();
    assert_error_code(catalog(&dup), "PROFILES");
}

#[test]
fn statistical_jpeg_downscale_and_independent_core_parity() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("input.jpg");
    let output = tmp.path().join("output.jpg");
    fs::write(&input, encode_jpeg(&synthetic_rgb(1280, 800), 92)).unwrap();

    let req = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_portra_400",
        "development": 0,
        "ev": 0.5,
        "grain": 0.75,
        "print": "generic_lab_scan",
        "grade": 0,
        "seed": 42
    })
    .to_string();

    let raw = render(&real_profiles_dir(), &input, &output, &req)
        .expect("statistical jpeg render should succeed");
    let v = parse_json(&raw);

    assert_eq!(v["v"], 1);
    assert_eq!(v["ok"], true);
    assert_eq!(v["mode"], "statistical");
    assert_eq!(v["sourceWidth"], 1280);
    assert_eq!(v["sourceHeight"], 800);
    assert_eq!(v["workingWidth"], 1024);
    assert_eq!(v["workingHeight"], 640);
    assert_eq!(v["width"], 1024);
    assert_eq!(v["height"], 640);
    assert_eq!(v["film"], "kodak_portra_400");
    assert_eq!(v["effectivePrint"], "generic_lab_scan");
    assert!(v["areaMm"].is_null());
    assert!(v["crystalCount"].is_null());
    assert!(v["elapsedMs"].as_u64().is_some());

    // Independent core parity check.
    let lib = Library::load(&real_profiles_dir());
    let photo = Photo::load(&input).unwrap().resized(1024);
    let params = Params {
        film: "kodak_portra_400".into(),
        development: 0,
        ev: 0.5,
        recover: 1.0,
        frame_mm: 36.0,
        grain: 0.75,
        print: Some("generic_lab_scan".into()),
        grade: 0,
        seed: 42,
        ..Params::default()
    };
    let expected_frame = Renderer::new()
        .render(&lib, photo.view(), &params, Space::Srgb)
        .unwrap();
    let expected_bytes = export::jpeg(&expected_frame, Space::Srgb, 95).unwrap();
    let actual_bytes = fs::read(&output).unwrap();
    assert_eq!(actual_bytes, expected_bytes);

    // Ensure no temporary sibling files remain.
    let entries: Vec<String> = fs::read_dir(tmp.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(entries.iter().all(|name| !name.contains(".tmp.")));
}

#[test]
fn statistical_png_no_enlargement_bw_grade_and_slide_parity() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("input.png");
    let bw_out = tmp.path().join("bw.jpg");
    let slide_out = tmp.path().join("slide.jpg");
    fs::write(&input, encode_png_rgb(&synthetic_rgb(320, 240))).unwrap();

    // B&W negative with Push +2 (dev 1), default print (null), grade 4, negative Java int seed.
    let bw_req = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_tri_x_400",
        "development": 1,
        "ev": -0.5,
        "grain": 1.25,
        "print": null,
        "grade": 4,
        "seed": -12345
    })
    .to_string();

    let bw_res = parse_json(
        &render(&real_profiles_dir(), &input, &bw_out, &bw_req).expect("bw png render"),
    );
    assert_eq!(bw_res["sourceWidth"], 320);
    assert_eq!(bw_res["sourceHeight"], 240);
    assert_eq!(bw_res["workingWidth"], 320);
    assert_eq!(bw_res["workingHeight"], 240);
    assert_eq!(bw_res["width"], 320);
    assert_eq!(bw_res["height"], 240);
    assert_eq!(bw_res["effectivePrint"], "ilford_multigrade_iv_rc");

    let lib = Library::load(&real_profiles_dir());
    let photo = Photo::load(&input).unwrap().resized(1024);
    let bw_params = Params {
        film: "kodak_tri_x_400".into(),
        development: 1,
        ev: -0.5,
        recover: 1.0,
        frame_mm: 36.0,
        grain: 1.25,
        print: None,
        grade: 4,
        seed: (-12345i32) as u32,
        ..Params::default()
    };
    let bw_expected = export::jpeg(
        &Renderer::new()
            .render(&lib, photo.view(), &bw_params, Space::Srgb)
            .unwrap(),
        Space::Srgb,
        95,
    )
    .unwrap();
    assert_eq!(fs::read(&bw_out).unwrap(), bw_expected);

    // Slide film: print null, grade 0.
    let slide_req = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_ektachrome_100",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": null,
        "grade": 0,
        "seed": 1
    })
    .to_string();

    let slide_res = parse_json(
        &render(&real_profiles_dir(), &input, &slide_out, &slide_req).expect("slide png render"),
    );
    assert!(slide_res["effectivePrint"].is_null());

    let slide_params = Params {
        film: "kodak_ektachrome_100".into(),
        development: 0,
        ev: 0.0,
        recover: 1.0,
        frame_mm: 36.0,
        grain: 1.0,
        print: None,
        grade: 0,
        seed: 1,
        ..Params::default()
    };
    let slide_expected = export::jpeg(
        &Renderer::new()
            .render(&lib, photo.view(), &slide_params, Space::Srgb)
            .unwrap(),
        Space::Srgb,
        95,
    )
    .unwrap();
    assert_eq!(fs::read(&slide_out).unwrap(), slide_expected);
}

#[test]
fn crystal_mode_matches_independent_core_parity_and_rejects_narrow_frame() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("crystal_in.png");
    let output = tmp.path().join("crystal_out.jpg");
    fs::write(&input, encode_png_rgb(&synthetic_rgb(240, 160))).unwrap();

    let req = json!({
        "v": 1,
        "mode": "crystal",
        "film": "kodak_tri_x_400",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": null,
        "grade": 0,
        "seed": 99
    })
    .to_string();

    let raw = render(&real_profiles_dir(), &input, &output, &req)
        .expect("crystal render should succeed");
    let v = parse_json(&raw);

    assert_eq!(v["v"], 1);
    assert_eq!(v["ok"], true);
    assert_eq!(v["mode"], "crystal");
    assert_eq!(v["sourceWidth"], 240);
    assert_eq!(v["sourceHeight"], 160);
    assert_eq!(v["workingWidth"], 240);
    assert_eq!(v["workingHeight"], 160);
    assert_eq!(v["width"], 250);
    assert_eq!(v["height"], 250);
    assert_eq!(v["effectivePrint"], "ilford_multigrade_iv_rc");

    let area = v["areaMm"].as_array().expect("areaMm array");
    assert_eq!(area.len(), 4);
    assert!((area[0].as_f64().unwrap() - 17.5).abs() < 1e-9);
    assert!((area[1].as_f64().unwrap() - 11.5).abs() < 1e-9);
    assert!((area[2].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!((area[3].as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!(v["crystalCount"].as_u64().unwrap() > 0);

    // Independent core crystal parity check.
    let lib = Library::load(&real_profiles_dir());
    let photo = Photo::load(&input).unwrap().resized(1024);
    let params = Params {
        film: "kodak_tri_x_400".into(),
        development: 0,
        ev: 0.0,
        recover: 1.0,
        frame_mm: 36.0,
        grain: 1.0,
        print: None,
        grade: 0,
        seed: 99,
        ..Params::default()
    };
    let crystals = Crystals {
        cell_um: 1.0,
        pixel_um: 4.0,
        area_mm: Some([17.5, 11.5, 1.0, 1.0]),
    };
    let (expected_frame, expected_count) =
        render_crystals(&lib, photo.view(), &params, Space::Srgb, &crystals, &|_| {}).unwrap();
    let expected_bytes = export::jpeg(&expected_frame, Space::Srgb, 95).unwrap();
    assert_eq!(fs::read(&output).unwrap(), expected_bytes);
    assert_eq!(
        v["crystalCount"].as_u64().unwrap(),
        expected_count.round() as u64
    );

    // Narrow panorama whose short side is < 1 mm on a 36 mm frame must be rejected.
    let narrow_in = tmp.path().join("narrow.png");
    let narrow_out = tmp.path().join("narrow_out.jpg");
    fs::write(&narrow_in, encode_png_rgb(&synthetic_rgb(1024, 16))).unwrap();
    assert_error_code(
        render(&real_profiles_dir(), &narrow_in, &narrow_out, &req),
        "LIMIT",
    );
    assert!(!narrow_out.exists());
}

#[test]
fn exif_orientation_icc_color_and_determinism() {
    let tmp = TempDir::new().unwrap();

    // 1. EXIF orientation = 6 rotates 180x120 -> 120x180 and embeds core sRGB ICC in output JPEG.
    let oriented_in = tmp.path().join("oriented.jpg");
    let oriented_out = tmp.path().join("oriented_out.jpg");
    let oriented_bytes = inject_exif_orientation_6(encode_jpeg(&synthetic_rgb(180, 120), 95));
    fs::write(&oriented_in, oriented_bytes).unwrap();

    let req_seed_a = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_portra_400",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": "generic_lab_scan",
        "grade": 0,
        "seed": 777
    })
    .to_string();

    let res_a = parse_json(
        &render(&real_profiles_dir(), &oriented_in, &oriented_out, &req_seed_a)
            .expect("oriented jpeg render"),
    );
    assert_eq!(res_a["sourceWidth"], 120);
    assert_eq!(res_a["sourceHeight"], 180);
    assert_eq!(res_a["width"], 120);
    assert_eq!(res_a["height"], 180);

    let out_bytes_a = fs::read(&oriented_out).unwrap();
    assert_eq!(&out_bytes_a[0..2], &[0xFF, 0xD8]);
    assert!(
        out_bytes_a
            .windows(b"ICC_PROFILE\0\x01\x01".len())
            .any(|w| w == b"ICC_PROFILE\0\x01\x01"),
        "output JPEG must embed ICC_PROFILE APP2 segment"
    );
    assert!(
        out_bytes_a
            .windows(b"sRGB (Silverfox)".len())
            .any(|w| w == b"sRGB (Silverfox)"),
        "output JPEG must embed core sRGB ICC profile"
    );

    // 2. Determinism: same seed gives identical bytes; different seed changes grain output.
    let oriented_out_repeat = tmp.path().join("oriented_out_repeat.jpg");
    render(
        &real_profiles_dir(),
        &oriented_in,
        &oriented_out_repeat,
        &req_seed_a,
    )
    .expect("repeat render");
    assert_eq!(out_bytes_a, fs::read(&oriented_out_repeat).unwrap());

    let req_seed_b = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_portra_400",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": "generic_lab_scan",
        "grade": 0,
        "seed": 778
    })
    .to_string();
    let oriented_out_b = tmp.path().join("oriented_out_b.jpg");
    render(
        &real_profiles_dir(),
        &oriented_in,
        &oriented_out_b,
        &req_seed_b,
    )
    .expect("different seed render");
    assert_ne!(out_bytes_a, fs::read(&oriented_out_b).unwrap());

    // 3. Display P3 ICC input produces different colours from untagged sRGB and matches core.
    let red_patch = RgbImage::from_pixel(128, 128, Rgb([230, 40, 30]));
    let srgb_in = tmp.path().join("red_srgb.jpg");
    let p3_in = tmp.path().join("red_p3.jpg");
    let srgb_out = tmp.path().join("red_srgb_out.jpg");
    let p3_out = tmp.path().join("red_p3_out.jpg");
    let base_jpeg = encode_jpeg(&red_patch, 98);
    fs::write(&srgb_in, &base_jpeg).unwrap();
    fs::write(&p3_in, inject_icc_profile(base_jpeg, &export::icc(Space::DisplayP3))).unwrap();

    render(&real_profiles_dir(), &srgb_in, &srgb_out, &req_seed_a).expect("srgb render");
    render(&real_profiles_dir(), &p3_in, &p3_out, &req_seed_a).expect("p3 render");

    let srgb_rendered = fs::read(&srgb_out).unwrap();
    let p3_rendered = fs::read(&p3_out).unwrap();
    assert_ne!(
        srgb_rendered, p3_rendered,
        "Display P3 ICC input must be decoded with P3 primaries, not sRGB"
    );

    let lib = Library::load(&real_profiles_dir());
    let p3_core = Photo::load(&p3_in).unwrap().resized(1024);
    let params = Params {
        film: "kodak_portra_400".into(),
        development: 0,
        ev: 0.0,
        recover: 1.0,
        frame_mm: 36.0,
        grain: 1.0,
        print: Some("generic_lab_scan".into()),
        grade: 0,
        seed: 777,
        ..Params::default()
    };
    let p3_expected = export::jpeg(
        &Renderer::new()
            .render(&lib, p3_core.view(), &params, Space::Srgb)
            .unwrap(),
        Space::Srgb,
        95,
    )
    .unwrap();
    assert_eq!(p3_rendered, p3_expected);
}

#[test]
fn bounded_input_rejects_transparency_animation_raw_limits_and_corrupt_files() {
    let tmp = TempDir::new().unwrap();
    let out = tmp.path().join("out.jpg");
    let req = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_portra_400",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": "generic_lab_scan",
        "grade": 0,
        "seed": 1
    })
    .to_string();

    // Missing input file.
    assert_error_code(
        render(&real_profiles_dir(), &tmp.path().join("missing.jpg"), &out, &req),
        "INPUT",
    );

    // Transparent RGBA PNG.
    let rgba_path = tmp.path().join("rgba.png");
    let rgba_img = RgbaImage::from_pixel(32, 32, Rgba([200, 100, 50, 128]));
    fs::write(&rgba_path, encode_png_rgba(&rgba_img)).unwrap();
    assert_error_code(render(&real_profiles_dir(), &rgba_path, &out, &req), "INPUT");

    // RGB PNG with tRNS transparency chunk.
    let trns_path = tmp.path().join("trns.png");
    let base_png = encode_png_rgb(&synthetic_rgb(32, 32));
    let trns_png = insert_png_chunk_after_ihdr(base_png.clone(), b"tRNS", &[0, 0, 0, 0, 0, 0]);
    fs::write(&trns_path, trns_png).unwrap();
    assert_error_code(render(&real_profiles_dir(), &trns_path, &out, &req), "INPUT");

    // Animated PNG (APNG with acTL chunk).
    let apng_path = tmp.path().join("anim.png");
    let apng = insert_png_chunk_after_ihdr(base_png, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    fs::write(&apng_path, apng).unwrap();
    assert_error_code(render(&real_profiles_dir(), &apng_path, &out, &req), "INPUT");

    // A misleading extension cannot change the decoder.
    let raw_path = tmp.path().join("camera.dng");
    fs::write(&raw_path, encode_jpeg(&synthetic_rgb(32, 32), 90)).unwrap();
    render(&real_profiles_dir(), &raw_path, &out, &req).expect("JPEG with incorrect extension");

    // Unsupported TIFF bytes.
    let tif_path = tmp.path().join("photo.tif");
    fs::write(&tif_path, b"II*\0\x08\0\0\0\0\0\0\0\0\0").unwrap();
    assert_error_code(render(&real_profiles_dir(), &tif_path, &out, &req), "INPUT");

    // Corrupted JPEG fails with DECODE.
    let bad_jpg = tmp.path().join("corrupt.jpg");
    fs::write(&bad_jpg, [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, 0xDE, 0xAD, 0xBE, 0xEF]).unwrap();
    assert_error_code(render(&real_profiles_dir(), &bad_jpg, &out, &req), "DECODE");

    // Over 64 MiB encoded file fails with LIMIT.
    let huge_path = tmp.path().join("huge.jpg");
    let huge_file = File::create(&huge_path).unwrap();
    huge_file.set_len(64 * 1024 * 1024 + 1).unwrap();
    drop(huge_file);
    assert_error_code(render(&real_profiles_dir(), &huge_path, &out, &req), "LIMIT");

    // Preallocation > 16384 px dimension fails with LIMIT.
    let wide_png = tmp.path().join("wide_16385.png");
    fs::write(&wide_png, minimal_png_header(16385, 1, 2)).unwrap();
    assert_error_code(render(&real_profiles_dir(), &wide_png, &out, &req), "LIMIT");

    // Preallocation > 64 MP fails with LIMIT.
    let big_mp_png = tmp.path().join("over_limit.png");
    fs::write(&big_mp_png, minimal_png_header(8000, 8001, 2)).unwrap();
    assert_error_code(render(&real_profiles_dir(), &big_mp_png, &out, &req), "LIMIT");
}

#[test]
fn rejects_all_invalid_requests_and_write_errors() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("in.png");
    let output = tmp.path().join("out.jpg");
    fs::write(&input, encode_png_rgb(&synthetic_rgb(64, 64))).unwrap();

    let invalid_requests = [
        // Not JSON
        "not json".to_owned(),
        // Missing required `print` field (must be explicit null, not omitted)
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0, "grade": 0, "seed": 1
        })
        .to_string(),
        // Unknown extra field
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0, "print": null,
            "grade": 0, "seed": 1, "extra": true
        })
        .to_string(),
        // Wrong version
        json!({
            "v": 2, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // Invalid mode
        json!({
            "v": 1, "mode": "fast", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // Unknown film
        json!({
            "v": 1, "mode": "statistical", "film": "no_such_film",
            "development": 0, "ev": 0.0, "grain": 1.0, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // Out-of-bounds development index
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 9, "ev": 0.0, "grain": 1.0, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // ev out of [-3, 3]
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 3.5, "grain": 1.0, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // grain out of [0, 10]
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 10.1, "print": null, "grade": 0, "seed": 1
        })
        .to_string(),
        // Incompatible B&W print for colour film
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0,
            "print": "ilford_multigrade_iv_rc", "grade": 0, "seed": 1
        })
        .to_string(),
        // Out-of-bounds grade
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0,
            "print": "generic_lab_scan", "grade": 1, "seed": 1
        })
        .to_string(),
        // Slide film with non-null print
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_ektachrome_100",
            "development": 0, "ev": 0.0, "grain": 1.0,
            "print": "generic_lab_scan", "grade": 0, "seed": 1
        })
        .to_string(),
        // Slide film with non-zero grade
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_ektachrome_100",
            "development": 0, "ev": 0.0, "grain": 1.0,
            "print": null, "grade": 1, "seed": 1
        })
        .to_string(),
        // Zero seed
        json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 1.0, "print": null, "grade": 0, "seed": 0
        })
        .to_string(),
        // Seed overflowing signed 32-bit Java int
        r#"{"v":1,"mode":"statistical","film":"kodak_portra_400","development":0,"ev":0.0,"grain":1.0,"print":null,"grade":0,"seed":2147483648}"#
            .to_owned(),
    ];

    for bad in &invalid_requests {
        assert_error_code(
            render(&real_profiles_dir(), &input, &output, bad),
            "BAD_REQUEST",
        );
    }

    // Output directory does not exist -> WRITE error.
    let valid_req = json!({
        "v": 1,
        "mode": "statistical",
        "film": "kodak_portra_400",
        "development": 0,
        "ev": 0.0,
        "grain": 1.0,
        "print": null,
        "grade": 0,
        "seed": 1
    })
    .to_string();
    let bad_output = tmp.path().join("missing_dir/out.jpg");
    assert_error_code(
        render(&real_profiles_dir(), &input, &bad_output, &valid_req),
        "WRITE",
    );
}

#[test]
fn cli_catalog_and_render_round_trip() {
    let bin = env!("CARGO_BIN_EXE_silverfox-mobile-cli");
    let profiles = real_profiles_dir();
    let tmp = TempDir::new().unwrap();

    // CLI catalog
    let cat_out = Command::new(bin)
        .arg("catalog")
        .arg(&profiles)
        .output()
        .expect("run cli catalog");
    assert!(cat_out.status.success());
    let cat_json = parse_json(std::str::from_utf8(&cat_out.stdout).unwrap());
    assert_eq!(cat_json["v"], 1);
    assert_eq!(cat_json["ok"], true);
    assert!(!cat_json["films"].as_array().unwrap().is_empty());

    // CLI render
    let input = tmp.path().join("cli_in.jpg");
    let output = tmp.path().join("cli_out.jpg");
    let req_path = tmp.path().join("req.json");
    fs::write(&input, encode_jpeg(&synthetic_rgb(160, 120), 92)).unwrap();
    fs::write(
        &req_path,
        json!({
            "v": 1,
            "mode": "statistical",
            "film": "kodak_portra_400",
            "development": 0,
            "ev": 0.0,
            "grain": 0.5,
            "print": null,
            "grade": 0,
            "seed": 7
        })
        .to_string(),
    )
    .unwrap();

    let render_out = Command::new(bin)
        .arg("render")
        .arg(&profiles)
        .arg(&input)
        .arg(&output)
        .arg(&req_path)
        .output()
        .expect("run cli render");
    assert!(render_out.status.success());
    let render_json = parse_json(std::str::from_utf8(&render_out.stdout).unwrap());
    assert_eq!(render_json["v"], 1);
    assert_eq!(render_json["ok"], true);
    assert_eq!(render_json["width"], 160);
    assert_eq!(render_json["height"], 120);
    assert!(output.is_file());

    // CLI invalid args returns BAD_REQUEST JSON and non-zero exit.
    let bad_out = Command::new(bin).arg("bogus").output().expect("run cli bad");
    assert!(!bad_out.status.success());
    let bad_json = parse_json(std::str::from_utf8(&bad_out.stdout).unwrap());
    assert_eq!(bad_json["v"], 1);
    assert_eq!(bad_json["ok"], false);
    assert_eq!(bad_json["code"], "BAD_REQUEST");
}

fn photo_request() -> Value {
    json!({
        "v": 1, "mode": "statistical", "film": "kodak_portra_400",
        "development": 0, "ev": 0.0, "grain": 1.0, "print": null,
        "grade": 0, "seed": 777
    })
}

#[test]
fn full_photo_over_six_mp_preserves_oriented_source_and_preview() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("camera.jpg");
    let preview = tmp.path().join("preview.jpg");
    let export = tmp.path().join("full.jpg");
    let bytes = inject_exif_orientation_6(encode_jpeg(&synthetic_rgb(3072, 2048), 94));
    fs::write(&input, &bytes).unwrap();
    let profiles = real_profiles_dir();
    let mut req = photo_request();
    let small = parse_json(&render(&profiles, &input, &preview, &req.to_string()).unwrap());
    assert_eq!(small["workingHeight"], 1024);
    assert_eq!(image::image_dimensions(&preview).unwrap(), (683, 1024));
    let preview_bytes = fs::read(&preview).unwrap();

    req["fullResolution"] = json!(true);
    assert_error_code(render(&profiles, &input, &input, &req.to_string()), "WRITE");
    let full = parse_json(&render(&profiles, &input, &export, &req.to_string()).unwrap());
    for key in ["sourceWidth", "workingWidth", "width"] {
        assert_eq!(full[key], 2048);
    }
    for key in ["sourceHeight", "workingHeight", "height"] {
        assert_eq!(full[key], 3072);
    }
    assert_eq!(image::image_dimensions(&export).unwrap(), (2048, 3072));
    assert_eq!(fs::read(&input).unwrap(), bytes);
    assert_eq!(fs::read(&preview).unwrap(), preview_bytes);
    req["mode"] = json!("crystal");
    assert_error_code(render(&profiles, &input, &export, &req.to_string()), "BAD_REQUEST");
}

#[test]
fn full_resolution_parity_and_recovery_after_rejected_source() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("source.png");
    let output = tmp.path().join("full.jpg");
    let profiles = real_profiles_dir();
    let mut req = photo_request();
    req["fullResolution"] = json!(true);
    for (w, h) in [(16385, 10), (8000, 8001), (16384, 16384)] {
        fs::write(&input, minimal_png_header(w, h, 2)).unwrap();
        assert_error_code(render(&profiles, &input, &output, &req.to_string()), "LIMIT");
        assert!(!output.exists());
    }
    let bytes = encode_png_rgb(&synthetic_rgb(1281, 713));
    fs::write(&input, &bytes).unwrap();
    render(&profiles, &input, &output, &req.to_string()).unwrap();
    let photo = Photo::load(&input).unwrap();
    let params = Params {
        film: "kodak_portra_400".into(), frame_mm: 36.0, recover: 1.0,
        grain: 1.0, seed: 777, ..Params::default()
    };
    let frame = Renderer::new()
        .render(&Library::load(&profiles), photo.view(), &params, Space::Srgb)
        .unwrap();
    assert_eq!(fs::read(&output).unwrap(), export::jpeg(&frame, Space::Srgb, 95).unwrap());
    assert_eq!(fs::read(input).unwrap(), bytes);
}

#[test]
fn seed_changes_crystal_realization_even_with_grain_off() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("source.png");
    let output = tmp.path().join("result.jpg");
    fs::write(&input, encode_png_rgb(&synthetic_rgb(180, 120))).unwrap();
    let profiles = real_profiles_dir();
    let mut req = photo_request();
    req["film"] = json!("kodak_tri_x_400");
    let run = |mode: &str, grain: f64, seed: i32| {
        let mut request = req.clone();
        request["mode"] = json!(mode);
        request["grain"] = json!(grain);
        request["seed"] = json!(seed);
        render(&profiles, &input, &output, &request.to_string()).unwrap();
        fs::read(&output).unwrap()
    };
    assert!(run("statistical", 0.0, 1) == run("statistical", 0.0, 2));
    let patch = run("crystal", 0.0, 1);
    assert!(patch == run("crystal", 2.0, 1));
    assert!(patch != run("crystal", 0.0, 2));
}

#[test]
fn creative_photo_matches_exact_core_settings_in_preview_and_export() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("lamp.png");
    let output = tmp.path().join("develop.jpg");
    let photo = RgbImage::from_fn(1301, 255, |x, y| {
        if x.abs_diff(640).pow(2) + y.abs_diff(125).pow(2) < 18 * 18 {
            Rgb([255, 251, 237])
        } else {
            Rgb([8, 10, 12])
        }
    });
    fs::write(&input, encode_png_rgb(&photo)).unwrap();
    let profiles = real_profiles_dir();
    let lib = Library::load(&profiles);
    let mut req = json!({
        "v": 1, "mode": "statistical", "film": "kodak_portra_400", "development": 0,
        "ev": 0.25, "grain": 0.3, "halation": 2.7, "print": null, "grade": 0, "seed": 19,
        "creativeHalation": { "strength": 73.5, "spread": 0.65 }
    });
    let params = Params {
        film: "kodak_portra_400".into(), print: Some("generic_lab_scan".into()),
        recover: 1.0, grain: 0.3, ev: 0.25, seed: 19, halation: 2.7,
        creative_halation: Some(silverfox_core::halo::CreativeHalation { strength: 73.5, spread: 0.65 }),
        ..Params::default()
    };
    for full in [false, true] {
        req["fullResolution"] = json!(full);
        let response = parse_json(&render(&profiles, &input, &output, &req.to_string()).unwrap());
        let mut source = Photo::load(&input).unwrap();
        if !full { source = source.resized(1024); }
        assert_eq!(response["creativeHalation"], req["creativeHalation"]);
        assert_eq!(response["sourceWidth"], 1301);
        assert_eq!(response["width"], source.w);
        assert_eq!(response["workingHeight"], source.h);
        let frame = Renderer::new().render(&lib, source.view(), &params, Space::Srgb).unwrap();
        let actual = fs::read(&output).unwrap();
        assert!(actual == export::jpeg(&frame, Space::Srgb, 95).unwrap());
        println!("creative full={full} {response} JPEG bytes {}", actual.len());
        req["creativeHalation"] = Value::Null;
        assert_error_code(render(&profiles, &input, &output, &req.to_string()), "BAD_REQUEST");
        assert!(actual == fs::read(&output).unwrap());
        req["creativeHalation"] = response["creativeHalation"].clone();
    }
}

#[test]
fn mist_and_extended_grain_reach_preview_and_export() {
    let tmp = TempDir::new().unwrap();
    let input = tmp.path().join("lights.png");
    let output = tmp.path().join("output.jpg");
    let profiles = real_profiles_dir();
    let lib = Library::load(&profiles);
    fs::write(&input, encode_png_rgb(&synthetic_rgb(1051, 175))).unwrap();
    let mut req = photo_request();
    req["grain"] = json!(6.5);
    req["seed"] = json!(-1);
    req["blackMist"] = json!("medium");
    for full in [false, true] {
        req["fullResolution"] = json!(full);
        render(&profiles, &input, &output, &req.to_string()).unwrap();
        let mut photo = Photo::load(&input).unwrap();
        if !full { photo = photo.resized(1024); }
        let p = Params {
            film: req["film"].as_str().unwrap().into(),
            recover: 1.0, grain: 6.5, seed: u32::MAX,
            black_mist: silverfox_core::BlackMist::Medium,
            black_mist_strength: Some(silverfox_mobile::mobile_diffusion_strength(
                silverfox_core::BlackMist::Medium,
            )),
            ..Params::default()
        };
        let reference = Renderer::new().render(&lib, photo.view(), &p, Space::Srgb).unwrap();
        let actual = fs::read(&output).unwrap();
        assert!(actual == export::jpeg(&reference, Space::Srgb, 95).unwrap());

        let desktop = Params { black_mist_strength: None, ..p };
        let desktop_ref = Renderer::new().render(&lib, photo.view(), &desktop, Space::Srgb).unwrap();
        assert!(actual != export::jpeg(&desktop_ref, Space::Srgb, 95).unwrap());
    }
    req["blackMist"] = json!("invalid");
    assert_error_code(render(&profiles, &input, &output, &req.to_string()), "BAD_REQUEST");
}

#[test]
fn mobile_diffusion_filter_strengths_ordering_tint_and_off_equivalence() {
    use silverfox_core::BlackMist;
    use silverfox_mobile::mobile_diffusion_strength;

    // Pin old (desktop) and new (mobile) strengths.
    assert_eq!(BlackMist::Off.strength(), 0.0);
    assert_eq!(BlackMist::Subtle.strength(), 0.12);
    assert_eq!(BlackMist::Medium.strength(), 0.36);
    assert_eq!(BlackMist::Strong.strength(), 0.72);

    assert_eq!(mobile_diffusion_strength(BlackMist::Off), 0.0);
    assert_eq!(mobile_diffusion_strength(BlackMist::Subtle), 0.24);
    assert_eq!(mobile_diffusion_strength(BlackMist::Medium), 0.72);
    assert_eq!(mobile_diffusion_strength(BlackMist::Strong), 1.44);
    for level in [BlackMist::Subtle, BlackMist::Medium, BlackMist::Strong] {
        assert!(mobile_diffusion_strength(level) > level.strength());
    }
    assert!(
        mobile_diffusion_strength(BlackMist::Off) < mobile_diffusion_strength(BlackMist::Subtle)
            && mobile_diffusion_strength(BlackMist::Subtle) < mobile_diffusion_strength(BlackMist::Medium)
            && mobile_diffusion_strength(BlackMist::Medium) < mobile_diffusion_strength(BlackMist::Strong)
    );

    let tmp = TempDir::new().unwrap();
    let profiles = real_profiles_dir();
    let lib = Library::load(&profiles);

    let band_mean = |jpeg: &[u8], far: bool| -> [f64; 3] {
        let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)
            .expect("decode rendered jpeg")
            .into_rgb8();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let (x0, x1) = if far {
            (w * 7 / 8, w - 4)
        } else {
            (w / 2 + (w / 120).max(4), w / 2 + (w / 50).max(12))
        };
        let (y0, y1) = (h / 4, 3 * h / 4);
        let mut sum = [0.0; 3];
        let mut count = 0usize;
        for y in y0..y1 {
            for x in x0..x1 {
                let p = img.get_pixel(x as u32, y as u32).0;
                for k in 0..3 {
                    sum[k] += f64::from(p[k]);
                }
                count += 1;
            }
        }
        sum.map(|v| v / count as f64)
    };
    let luma = |rgb: [f64; 3]| 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];

    // Neutral bright-to-dark edge (> 1024 px wide so preview downscales and export runs full-res).
    let neutral_in = tmp.path().join("neutral.png");
    let output = tmp.path().join("out.jpg");
    let neutral_img = RgbImage::from_fn(1120, 160, |x, _| {
        if x < 560 { Rgb([255, 255, 255]) } else { Rgb([16, 16, 16]) }
    });
    fs::write(&neutral_in, encode_png_rgb(&neutral_img)).unwrap();

    for full in [false, true] {
        let mut legacy_req = json!({
            "v": 1, "mode": "statistical", "film": "kodak_portra_400",
            "development": 0, "ev": 0.0, "grain": 0.0, "halation": 0.0,
            "print": null, "grade": 0, "seed": 19, "fullResolution": full
        });
        render(&profiles, &neutral_in, &output, &legacy_req.to_string()).unwrap();
        let legacy_bytes = fs::read(&output).unwrap();

        legacy_req["blackMist"] = json!("off");
        render(&profiles, &neutral_in, &output, &legacy_req.to_string()).unwrap();
        let off_bytes = fs::read(&output).unwrap();
        assert_eq!(off_bytes, legacy_bytes, "explicit off must match legacy omission (full={full})");

        let mut photo = Photo::load(&neutral_in).unwrap();
        if !full { photo = photo.resized(1024); }
        let base_params = Params {
            film: "kodak_portra_400".into(),
            recover: 1.0,
            grain: 0.0,
            halation: 0.0,
            seed: 19,
            ..Params::default()
        };
        let core_off = Renderer::new().render(&lib, photo.view(), &base_params, Space::Srgb).unwrap();
        assert_eq!(off_bytes, export::jpeg(&core_off, Space::Srgb, 95).unwrap());

        let off_far = luma(band_mean(&off_bytes, true));
        let mut prev_luma = luma(band_mean(&off_bytes, false));
        for (wire, level) in [
            ("subtle", BlackMist::Subtle),
            ("medium", BlackMist::Medium),
            ("strong", BlackMist::Strong),
        ] {
            legacy_req["blackMist"] = json!(wire);
            render(&profiles, &neutral_in, &output, &legacy_req.to_string()).unwrap();
            let mobile_bytes = fs::read(&output).unwrap();

            let mobile_params = Params {
                black_mist: level,
                black_mist_strength: Some(mobile_diffusion_strength(level)),
                ..base_params.clone()
            };
            let mobile_ref = Renderer::new().render(&lib, photo.view(), &mobile_params, Space::Srgb).unwrap();
            assert_eq!(mobile_bytes, export::jpeg(&mobile_ref, Space::Srgb, 95).unwrap());

            let desktop_params = Params {
                black_mist: level,
                black_mist_strength: None,
                ..base_params.clone()
            };
            let desktop_ref = Renderer::new().render(&lib, photo.view(), &desktop_params, Space::Srgb).unwrap();
            let desktop_bytes = export::jpeg(&desktop_ref, Space::Srgb, 95).unwrap();

            let mobile_luma = luma(band_mean(&mobile_bytes, false));
            let desktop_luma = luma(band_mean(&desktop_bytes, false));
            let mobile_far = luma(band_mean(&mobile_bytes, true));

            assert!(
                mobile_luma > desktop_luma + 1.0,
                "mobile {wire} (full={full}) glow {mobile_luma:.2} must exceed desktop {desktop_luma:.2}"
            );
            assert!(
                mobile_luma > prev_luma + 1.0,
                "mobile {wire} (full={full}) glow {mobile_luma:.2} must exceed previous {prev_luma:.2}"
            );
            assert!(
                (mobile_far - off_far).abs() < 2.0,
                "mobile {wire} (full={full}) must not lift far background: {mobile_far:.2} vs {off_far:.2}"
            );
            prev_luma = mobile_luma;
        }
    }

    // Coloured bright source keeps its tint (red source casts predominantly red glow).
    let red_in = tmp.path().join("red.png");
    let red_img = RgbImage::from_fn(512, 128, |x, _| {
        if x < 256 { Rgb([255, 24, 24]) } else { Rgb([16, 16, 16]) }
    });
    fs::write(&red_in, encode_png_rgb(&red_img)).unwrap();
    let mut red_req = json!({
        "v": 1, "mode": "statistical", "film": "kodak_portra_400",
        "development": 0, "ev": 0.0, "grain": 0.0, "halation": 0.0,
        "print": null, "grade": 0, "seed": 19, "blackMist": "off"
    });
    render(&profiles, &red_in, &output, &red_req.to_string()).unwrap();
    let red_off = band_mean(&fs::read(&output).unwrap(), false);
    red_req["blackMist"] = json!("strong");
    render(&profiles, &red_in, &output, &red_req.to_string()).unwrap();
    let red_strong = band_mean(&fs::read(&output).unwrap(), false);
    let dr = red_strong[0] - red_off[0];
    let dg = red_strong[1] - red_off[1];
    let db = red_strong[2] - red_off[2];
    assert!(
        dr > 15.0 && dr > dg.abs() * 2.0 && dr > db.abs() * 2.0,
        "red glow must preserve source tint: dr={dr:.2}, dg={dg:.2}, db={db:.2}"
    );

    // Halation independence: halation and diffusion combine independently, and Off matches legacy.
    let mut halo_legacy = json!({
        "v": 1, "mode": "statistical", "film": "kodak_portra_400",
        "development": 0, "ev": 0.0, "grain": 0.0, "halation": 2.0,
        "print": null, "grade": 0, "seed": 19
    });
    render(&profiles, &neutral_in, &output, &halo_legacy.to_string()).unwrap();
    let halo_legacy_bytes = fs::read(&output).unwrap();
    halo_legacy["blackMist"] = json!("off");
    render(&profiles, &neutral_in, &output, &halo_legacy.to_string()).unwrap();
    assert_eq!(fs::read(&output).unwrap(), halo_legacy_bytes);
    halo_legacy["blackMist"] = json!("strong");
    render(&profiles, &neutral_in, &output, &halo_legacy.to_string()).unwrap();
    let halo_strong_bytes = fs::read(&output).unwrap();
    assert_ne!(halo_strong_bytes, halo_legacy_bytes);
    halo_legacy["halation"] = json!(0.0);
    render(&profiles, &neutral_in, &output, &halo_legacy.to_string()).unwrap();
    assert_ne!(halo_strong_bytes, fs::read(&output).unwrap());

    // Invalid legacy key values are rejected cleanly.
    for bad in [json!(null), json!(123), json!("extreme")] {
        halo_legacy["blackMist"] = bad;
        assert_error_code(render(&profiles, &neutral_in, &output, &halo_legacy.to_string()), "BAD_REQUEST");
    }
}
