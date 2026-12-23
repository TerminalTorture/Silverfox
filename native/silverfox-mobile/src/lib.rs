//! Silverfox mobile native engine library, JNI bridge, and shared backend for `silverfox-mobile-cli`.

mod engine;
mod input;
mod jni_bridge;
mod profiles;
mod sensor;
pub mod protocol;

pub use engine::mobile_diffusion_strength;
pub use jni_bridge::{
    Java_org_silverfox_mobile_Native_catalog, Java_org_silverfox_mobile_Native_render,
    Java_org_silverfox_mobile_Native_renderWithProgress,
};
pub use protocol::{ErrorCode, error_json};

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

/// Enumerate the sorted film and print profile catalog as a version-1 JSON envelope.
///
/// Returns `Ok(json)` with `"ok": true` on success, or `Err(json)` with `"ok": false` and a
/// sanitized error code/message on failure.
pub fn catalog(profiles: &Path) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| engine::catalog_impl(profiles))) {
        Ok(Ok(json)) => Ok(json),
        Ok(Err(err)) => Err(err.to_json()),
        Err(_) => Err(error_json(ErrorCode::Internal, "internal engine error")),
    }
}

/// Render an photo or sensor mosaic through Silverfox according to `request_json` and write sRGB JPEG95 to `output`.
///
/// Returns `Ok(json)` with `"ok": true` on success, or `Err(json)` with `"ok": false` and a
/// sanitized error code/message on failure.
pub fn render(
    profiles: &Path,
    input: &Path,
    output: &Path,
    request_json: &str,
) -> Result<String, String> {
    match catch_unwind(AssertUnwindSafe(|| {
        engine::render_impl(profiles, input, output, request_json, &|_| {})
    })) {
        Ok(Ok(json)) => Ok(json),
        Ok(Err(err)) => Err(err.to_json()),
        Err(_) => Err(error_json(ErrorCode::Internal, "internal engine error")),
    }
}
