//! Core mobile render execution: 1 active render gate, 2-thread Rayon cap, statistical/crystal rendering, atomic JPEG95 output.

use crate::{
    input::load_bounded_photo,
    profiles::{build_catalog, load_library_strict, resolve_default_print},
    protocol::{
        EngineError, ErrorCode, PROTOCOL_VERSION, RenderMode, RenderRequest, RenderResponse,
    },
};
use silverfox_core::{
    BlackMist, Crystals, Params, Renderer,
    bake::Space,
    export,
    profile::Polarity,
    render::{inspect_crystals, render_once},
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

const FRAME_MM: f64 = 36.0;
const RECOVER_STOPS: f64 = 1.0;
const CRYSTAL_AREA_MM: f64 = 1.0;
const CRYSTAL_CELL_UM: f64 = 1.0;
const CRYSTAL_PIXEL_UM: f64 = 4.0;
const JPEG_QUALITY: u8 = 95;
const MAX_RAYON_THREADS: usize = 2;

/// Android/mobile Diffusion Filter strengths (2x desktop's 0.12 / 0.36 / 0.72)
/// so each enabled level is visibly stronger while leaving desktop output unchanged.
pub const fn mobile_diffusion_strength(level: BlackMist) -> f32 {
    match level {
        BlackMist::Off => 0.0,
        BlackMist::Subtle => 0.24,
        BlackMist::Medium => 0.72,
        BlackMist::Strong => 1.44,
    }
}

static RENDER_GATE: Mutex<()> = Mutex::new(());
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

fn render_pool() -> Result<&'static rayon::ThreadPool, EngineError> {
    static POOL: OnceLock<Result<rayon::ThreadPool, String>> = OnceLock::new();
    let pool = POOL.get_or_init(|| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(MAX_RAYON_THREADS)
            .thread_name(|idx| format!("silverfox-mobile-{idx}"))
            .build()
            .map_err(|e| e.to_string())
    });
    match pool {
        Ok(p) => Ok(p),
        Err(_) => Err(EngineError::new(
            ErrorCode::Internal,
            "failed to initialize render thread pool",
        )),
    }
}

pub fn catalog_impl(profiles: &Path) -> Result<String, EngineError> {
    let lib = load_library_strict(profiles)?;
    let resp = build_catalog(&lib);
    serde_json::to_string(&resp)
        .map_err(|_| EngineError::new(ErrorCode::Internal, "failed to serialize catalog JSON"))
}

pub fn render_impl(
    profiles: &Path,
    input: &Path,
    output: &Path,
    request_json: &str,
    progress: &(dyn Fn(f64) + Sync),
) -> Result<String, EngineError> {
    let started = Instant::now();
    let req = RenderRequest::parse(request_json)?;
    let lib = load_library_strict(profiles)?;

    let film = lib
        .films
        .iter()
        .find(|f| f.id == req.film)
        .ok_or_else(|| EngineError::new(ErrorCode::BadRequest, "unknown film id"))?;

    if req.development >= film.developments.len() {
        return Err(EngineError::new(
            ErrorCode::BadRequest,
            "development index out of range for film",
        ));
    }

    let effective_print = if film.polarity == Polarity::Reversal {
        if req.print.as_deref().is_some() {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "slide films require print to be null",
            ));
        }
        if req.grade != 0 {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "slide films require grade 0",
            ));
        }
        None
    } else {
        let usable = lib.prints_for(film);
        let print_profile = match req.print.as_deref() {
            Some(id) => usable
                .iter()
                .find(|p| p.id == id)
                .copied()
                .ok_or_else(|| {
                    EngineError::new(
                        ErrorCode::BadRequest,
                        "unknown or incompatible print id for film",
                    )
                })?,
            None => resolve_default_print(&lib, film).ok_or_else(|| {
                EngineError::new(
                    ErrorCode::Profiles,
                    "no compatible print profile available for film",
                )
            })?,
        };
        if req.grade >= print_profile.developments.len() {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "grade index out of range for print profile",
            ));
        }
        Some(print_profile.id.clone())
    };

    validate_output_path(output)?;
    // Reject aliases as well. An atomic rename over the source still destroys it.
    if output.exists() && fs::canonicalize(input).ok() == fs::canonicalize(output).ok() {
        return Err(EngineError::new(ErrorCode::Write, "output must differ from input"));
    }

    let _guard = RENDER_GATE.lock().unwrap_or_else(|e| e.into_inner());
    let pool = render_pool()?;

    let (frame, loaded_source_w, loaded_source_h, working_w, working_h, area_mm, crystal_count) =
        pool.install(|| -> Result<_, EngineError> {
            let loaded = load_bounded_photo(input, req.full_resolution, req.smaller_raw)?;
            let working_w = loaded.working.w;
            let working_h = loaded.working.h;
            let view = loaded.working.view();

            let black_mist_strength = (req.black_mist != BlackMist::Off)
                .then(|| mobile_diffusion_strength(req.black_mist));
            let params = Params {
                film: film.id.clone(),
                development: req.development,
                ev: req.ev,
                recover: RECOVER_STOPS,
                frame_mm: FRAME_MM,
                grain: req.grain,
                black_mist: req.black_mist,
                black_mist_strength,
                halation: if req.mode == RenderMode::Crystal { 1.0 } else { req.halation },
                creative_halation: req.creative_halation,
                print: effective_print.clone(),
                grade: req.grade,
                seed: req.seed as u32,
                ..Params::default()
            };

            match req.mode {
                RenderMode::Statistical => {
                    let frame = if req.full_resolution {
                        render_once(&lib, loaded.working, &params, Space::Srgb)
                            .map_err(|detail| EngineError::new(ErrorCode::Render, detail))?
                    } else {
                        Renderer::new().render(&lib, view, &params, Space::Srgb)
                            .map_err(|_| EngineError::new(ErrorCode::Render, "statistical render failed"))?
                    };
                    Ok((
                        frame,
                        loaded.source_width,
                        loaded.source_height,
                        working_w,
                        working_h,
                        None,
                        None,
                    ))
                }
                RenderMode::Crystal => {
                    let px_um = view.px_um_per_mm * params.frame_mm;
                    let frame_w_mm = view.w as f64 * px_um / 1000.0;
                    let frame_h_mm = view.h as f64 * px_um / 1000.0;
                    if frame_w_mm < CRYSTAL_AREA_MM || frame_h_mm < CRYSTAL_AREA_MM {
                        return Err(EngineError::new(
                            ErrorCode::Limit,
                            "working frame is too narrow for the central 1x1 mm crystal area",
                        ));
                    }
                    let area = [
                        (frame_w_mm - CRYSTAL_AREA_MM) * 0.5,
                        (frame_h_mm - CRYSTAL_AREA_MM) * 0.5,
                        CRYSTAL_AREA_MM,
                        CRYSTAL_AREA_MM,
                    ];
                    let crystals = Crystals {
                        cell_um: CRYSTAL_CELL_UM,
                        pixel_um: CRYSTAL_PIXEL_UM,
                        area_mm: Some(area),
                    };
                    let (frame, count) =
                        inspect_crystals(&lib, view, &params, Space::Srgb, &crystals, progress)
                            .map_err(|_| {
                                EngineError::new(ErrorCode::Render, "crystal render failed")
                            })?;
                    if !count.is_finite() || count < 0.0 {
                        return Err(EngineError::new(
                            ErrorCode::Render,
                            "crystal render produced invalid crystal count",
                        ));
                    }
                    Ok((
                        frame,
                        loaded.source_width,
                        loaded.source_height,
                        working_w,
                        working_h,
                        Some(area),
                        Some(count.round() as u64),
                    ))
                }
            }
        })?;

    let jpeg_bytes = pool.install(|| {
        export::jpeg(&frame, Space::Srgb, JPEG_QUALITY)
            .map_err(|_| EngineError::new(ErrorCode::Write, "failed to encode JPEG output"))
    })?;
    write_atomic_sibling(output, &jpeg_bytes)?;

    let resp = RenderResponse {
        v: PROTOCOL_VERSION,
        ok: true,
        mode: req.mode,
        width: frame.w,
        height: frame.h,
        source_width: loaded_source_w,
        source_height: loaded_source_h,
        working_width: working_w,
        working_height: working_h,
        film: film.id.clone(),
        effective_print,
        area_mm,
        crystal_count,
        creative_halation: req.creative_halation,
        elapsed_ms: started.elapsed().as_millis() as u64,
    };
    serde_json::to_string(&resp)
        .map_err(|_| EngineError::new(ErrorCode::Internal, "failed to serialize render JSON"))
}

fn validate_output_path(output: &Path) -> Result<(), EngineError> {
    if output.as_os_str().is_empty() {
        return Err(EngineError::new(
            ErrorCode::Write,
            "output path must not be empty",
        ));
    }
    if output.file_name().is_none() {
        return Err(EngineError::new(
            ErrorCode::Write,
            "output path must include a file name",
        ));
    }
    if output.is_dir() {
        return Err(EngineError::new(
            ErrorCode::Write,
            "output path points to a directory",
        ));
    }
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
        && !parent.is_dir()
    {
        return Err(EngineError::new(
            ErrorCode::Write,
            "output parent directory does not exist",
        ));
    }
    Ok(())
}

fn write_atomic_sibling(output: &Path, bytes: &[u8]) -> Result<(), EngineError> {
    let parent = match output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let stem = output
        .file_name()
        .map(|n| n.to_string_lossy())
        .ok_or_else(|| EngineError::new(ErrorCode::Write, "output path must include a file name"))?;

    let pid = std::process::id();
    let mut created: Option<(PathBuf, fs::File)> = None;
    for _ in 0..32 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".{stem}.tmp.{pid}.{seq}"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                created = Some((candidate, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                return Err(EngineError::new(
                    ErrorCode::Write,
                    "failed to create temporary output file",
                ));
            }
        }
    }

    let Some((tmp_path, mut file)) = created else {
        return Err(EngineError::new(
            ErrorCode::Write,
            "failed to allocate unique temporary output file",
        ));
    };

    let write_res = file.write_all(bytes).and_then(|_| file.flush());
    drop(file);
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::new(
            ErrorCode::Write,
            "failed to write temporary output file",
        ));
    }

    if fs::rename(&tmp_path, output).is_err() {
        let _ = fs::remove_file(&tmp_path);
        return Err(EngineError::new(
            ErrorCode::Write,
            "failed to move rendered output into place",
        ));
    }
    Ok(())
}

// Unprocessed comparison only. This JPEG is never used as input to a render.
pub fn sensor_preview(input: &Path, output: &Path) -> Result<String, EngineError> {
    use silverfox_core::{bake::encode, render::Frame, spectra::{REC2020, SRGB, apply, inv, mul, rgb_to_xyz}};
    validate_output_path(output)?;
    if output.exists() && fs::canonicalize(input).ok() == fs::canonicalize(output).ok() {
        return Err(EngineError::new(ErrorCode::Write, "output must differ from input"));
    }
    let _guard = RENDER_GATE.lock().unwrap_or_else(|e| e.into_inner());
    render_pool()?.install(|| {
        let photo = load_bounded_photo(input, false, false)?.working;
        if !photo.raw { return Err(EngineError::new(ErrorCode::Input, "expected sensor data")); }
        let matrix = mul(&inv(&rgb_to_xyz(&SRGB)), &rgb_to_xyz(&REC2020));
        let mut frame = Frame { w: photo.w, h: photo.h, rgb: photo.rgb };
        for pixel in &mut frame.rgb {
            *pixel = apply(&matrix, pixel.map(f64::from)).map(|x| encode(x.clamp(0.0,1.0)) as f32);
        }
        let bytes = export::jpeg(&frame, Space::Srgb, JPEG_QUALITY)
            .map_err(|_| EngineError::new(ErrorCode::Write, "cannot encode sensor preview"))?;
        write_atomic_sibling(output, &bytes)?;
        Ok(serde_json::json!({"v":1,"ok":true,"width":frame.w,"height":frame.h}).to_string())
    })
}
