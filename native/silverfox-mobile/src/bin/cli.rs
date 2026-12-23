//! CLI entrypoint for `silverfox-mobile-cli`.
//!
//! Usage:
//!   silverfox-mobile-cli catalog PROFILES
//!   silverfox-mobile-cli render PROFILES INPUT OUTPUT REQUEST.json

use silverfox_mobile::{
    ErrorCode, catalog, error_json,
    protocol::MAX_REQUEST_BYTES,
    render,
};
use std::{
    env,
    fs::{self, File},
    io::Read,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    process::ExitCode,
};

fn read_request_file(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|_| {
        error_json(
            ErrorCode::BadRequest,
            "request JSON file does not exist or is unreadable",
        )
    })?;
    if !meta.is_file() {
        return Err(error_json(
            ErrorCode::BadRequest,
            "request JSON path is not a regular file",
        ));
    }
    if meta.len() > MAX_REQUEST_BYTES as u64 {
        return Err(error_json(
            ErrorCode::BadRequest,
            "request JSON file exceeds maximum allowed size",
        ));
    }
    let file = File::open(path)
        .map_err(|_| error_json(ErrorCode::BadRequest, "failed to open request JSON file"))?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error_json(ErrorCode::BadRequest, "failed to read request JSON file"))?;
    if bytes.len() > MAX_REQUEST_BYTES {
        return Err(error_json(
            ErrorCode::BadRequest,
            "request JSON file exceeds maximum allowed size",
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| error_json(ErrorCode::BadRequest, "request JSON file is not valid UTF-8"))
}

fn run() -> Result<String, String> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [cmd, profiles] if cmd == "catalog" => catalog(Path::new(profiles)),
        [cmd, profiles, input, output, request_path] if cmd == "render" => {
            let request_json = read_request_file(Path::new(request_path))?;
            render(
                Path::new(profiles),
                Path::new(input),
                Path::new(output),
                &request_json,
            )
        }
        _ => Err(error_json(
            ErrorCode::BadRequest,
            "usage: silverfox-mobile-cli catalog PROFILES | render PROFILES INPUT OUTPUT REQUEST.json",
        )),
    }
}

fn main() -> ExitCode {
    match catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(json)) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Ok(Err(json)) => {
            println!("{json}");
            ExitCode::FAILURE
        }
        Err(_) => {
            println!("{}", error_json(ErrorCode::Internal, "internal CLI error"));
            ExitCode::FAILURE
        }
    }
}
