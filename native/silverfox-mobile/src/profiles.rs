//! Strict profile library loading and sorted catalog serialization.

use crate::protocol::{
    CatalogFilm, CatalogPrint, CatalogResponse, EngineError, ErrorCode, PROTOCOL_VERSION,
};
use silverfox_core::{
    Library,
    profile::{Polarity, Profile},
};
use std::path::Path;

pub fn load_library_strict(profiles_dir: &Path) -> Result<Library, EngineError> {
    if profiles_dir.as_os_str().is_empty() || !profiles_dir.is_dir() {
        return Err(EngineError::new(
            ErrorCode::Profiles,
            "profiles directory is missing or not a directory",
        ));
    }
    if !profiles_dir.join("film").is_dir() || !profiles_dir.join("print").is_dir() {
        return Err(EngineError::new(
            ErrorCode::Profiles,
            "profiles directory must contain film and print subdirectories",
        ));
    }

    let mut lib = Library::load(profiles_dir);
    if !lib.errors.is_empty() {
        let has_duplicate = lib
            .errors
            .iter()
            .any(|(_, err)| err.starts_with("duplicate id "));
        let msg = if has_duplicate {
            "duplicate profile id detected in profiles directory"
        } else {
            "one or more profile files are missing, unreadable, or malformed"
        };
        return Err(EngineError::new(ErrorCode::Profiles, msg));
    }
    if lib.films.is_empty() {
        return Err(EngineError::new(
            ErrorCode::Profiles,
            "no film profiles found",
        ));
    }
    if lib.prints.is_empty() {
        return Err(EngineError::new(
            ErrorCode::Profiles,
            "no print profiles found",
        ));
    }

    // Total deterministic ordering: (maker, name, id).
    lib.films
        .sort_by(|a, b| (&a.maker, &a.name, &a.id).cmp(&(&b.maker, &b.name, &b.id)));
    lib.prints
        .sort_by(|a, b| (&a.maker, &a.name, &a.id).cmp(&(&b.maker, &b.name, &b.id)));

    Ok(lib)
}

pub fn build_catalog(lib: &Library) -> CatalogResponse {
    let films = lib
        .films
        .iter()
        .map(|film| {
            let reversal = film.polarity == Polarity::Reversal;
            let usable = lib.prints_for(film);
            let default_print = if reversal {
                None
            } else {
                film.default_print
                    .as_ref()
                    .and_then(|id| usable.iter().find(|p| p.id == *id).copied())
                    .or_else(|| usable.first().copied())
                    .map(|p| p.id.clone())
            };
            let print_ids = usable.into_iter().map(|p| p.id.clone()).collect();
            CatalogFilm {
                id: film.id.clone(),
                maker: film.maker.clone(),
                name: film.name.clone(),
                process: film.process.clone(),
                quality: film.quality.clone(),
                iso: json_iso(film.iso),
                reversal,
                bw: film.is_bw(),
                developments: film.developments.iter().map(|d| d.name.clone()).collect(),
                default_print,
                print_ids,
                sources: film.sources.clone(),
            }
        })
        .collect();

    let prints = lib
        .prints
        .iter()
        .map(|print| CatalogPrint {
            id: print.id.clone(),
            maker: print.maker.clone(),
            name: print.name.clone(),
            quality: print.quality.clone(),
            grades: print.developments.iter().map(|d| d.name.clone()).collect(),
            sources: print.sources.clone(),
        })
        .collect();

    CatalogResponse {
        v: PROTOCOL_VERSION,
        ok: true,
        films,
        prints,
    }
}

pub fn resolve_default_print<'a>(lib: &'a Library, film: &Profile) -> Option<&'a Profile> {
    if film.polarity == Polarity::Reversal {
        return None;
    }
    let usable = lib.prints_for(film);
    film.default_print
        .as_ref()
        .and_then(|id| usable.iter().find(|p| p.id == *id).copied())
        .or_else(|| usable.first().copied())
}

fn json_iso(iso: Option<f64>) -> Option<serde_json::Number> {
    let v = iso?;
    if !v.is_finite() {
        return None;
    }
    if v >= 0.0 && v.fract() == 0.0 && v <= u64::MAX as f64 {
        Some(serde_json::Number::from(v as u64))
    } else {
        serde_json::Number::from_f64(v)
    }
}
