//! Versioned JSON protocol (v: 1), strict request validation, and sanitized errors.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use silverfox_core::halo::CreativeHalation;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 64 * 1024;
const MAX_ERROR_MESSAGE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest,
    Profiles,
    Input,
    Limit,
    Decode,
    Render,
    Write,
    Internal,
}

impl ErrorCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            ErrorCode::BadRequest => "BAD_REQUEST",
            ErrorCode::Profiles => "PROFILES",
            ErrorCode::Input => "INPUT",
            ErrorCode::Limit => "LIMIT",
            ErrorCode::Decode => "DECODE",
            ErrorCode::Render => "RENDER",
            ErrorCode::Write => "WRITE",
            ErrorCode::Internal => "INTERNAL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EngineError {
    pub code: ErrorCode,
    pub message: String,
}

impl EngineError {
    pub fn new(code: ErrorCode, message: impl AsRef<str>) -> Self {
        Self {
            code,
            message: sanitize_message(message.as_ref()),
        }
    }

    pub fn to_json(&self) -> String {
        error_json(self.code, &self.message)
    }
}

pub fn sanitize_message(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(MAX_ERROR_MESSAGE_CHARS));
    let mut last_space = true;
    for ch in raw.chars() {
        let mapped = if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') {
                ' '
            } else {
                continue;
            }
        } else {
            ch
        };
        if mapped.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(mapped);
            last_space = false;
        }
        if out.chars().count() >= MAX_ERROR_MESSAGE_CHARS {
            break;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        "operation failed".to_owned()
    } else {
        trimmed.to_owned()
    }
}

#[derive(Debug, Serialize)]
struct ErrorEnvelope<'a> {
    v: u32,
    ok: bool,
    code: &'static str,
    message: &'a str,
}

pub fn error_json(code: ErrorCode, message: &str) -> String {
    let clean = sanitize_message(message);
    serde_json::to_string(&ErrorEnvelope {
        v: PROTOCOL_VERSION,
        ok: false,
        code: code.as_str(),
        message: &clean,
    })
    .unwrap_or_else(|_| {
        format!(
            r#"{{"v":1,"ok":false,"code":"{}","message":"operation failed"}}"#,
            code.as_str()
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderMode {
    Statistical,
    Crystal,
}

/// Required JSON field that accepts either a string or `null`, but rejects omission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequiredNullableString {
    Null,
    Some(String),
}

impl RequiredNullableString {
    pub fn as_deref(&self) -> Option<&str> {
        match self {
            RequiredNullableString::Null => None,
            RequiredNullableString::Some(s) => Some(s.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for RequiredNullableString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = RequiredNullableString;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string or null")
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Null)
            }

            fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                String::deserialize(deserializer).map(RequiredNullableString::Some)
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Some(v.to_owned()))
            }

            fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
                Ok(RequiredNullableString::Some(v))
            }
        }

        // Unlike deserialize_option, this cannot turn Serde's missing-field sentinel into null.
        deserializer.deserialize_any(Visitor)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderRequest {
    pub v: u32,
    pub mode: RenderMode,
    pub film: String,
    pub development: usize,
    pub ev: f64,
    pub grain: f64,
    #[serde(default, rename = "blackMist")]
    pub black_mist: silverfox_core::BlackMist,
    #[serde(default = "stock_halation")]
    pub halation: f64,
    #[serde(default, rename = "creativeHalation", deserialize_with = "creative_object")]
    pub creative_halation: Option<CreativeHalation>,
    /// Explicit smaller sensor export. Finished pictures are sampled by Android.
    #[serde(default, rename = "smallerRaw")]
    pub smaller_raw: bool,
    pub print: RequiredNullableString,
    pub grade: usize,
    pub seed: i32,
    /// Only statistical renders can request the entire supplied raster.
    /// Omission preserves the v1 preview contract for existing clients.
    #[serde(default, rename = "fullResolution")]
    pub full_resolution: bool,
}

// Only omission disables the effect. Reject null, positional arrays and
// duplicate keys instead of silently accepting ambiguous settings.
fn creative_object<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<CreativeHalation>, D::Error> {
    struct Object;
    impl<'de> serde::de::Visitor<'de> for Object {
        type Value = CreativeHalation;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a creative halation object")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
            CreativeHalation::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(Object).map(Some)
}

fn stock_halation() -> f64 { 1.0 }

impl RenderRequest {
    pub fn parse(raw: &str) -> Result<Self, EngineError> {
        if raw.len() > MAX_REQUEST_BYTES {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "request JSON exceeds maximum allowed size",
            ));
        }
        // Serde also accepts positional sequences for structs. Require named fields.
        if !raw.trim_start().starts_with('{') {
            return Err(EngineError::new(ErrorCode::BadRequest, "render request must be a JSON object"));
        }
        let req: RenderRequest = serde_json::from_str(raw).map_err(|_| {
            EngineError::new(
                ErrorCode::BadRequest,
                "invalid render request JSON or field type",
            )
        })?;
        req.validate_static()?;
        Ok(req)
    }

    fn validate_static(&self) -> Result<(), EngineError> {
        if self.v != PROTOCOL_VERSION {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "unsupported request version: expected v = 1",
            ));
        }
        if self.full_resolution && self.mode != RenderMode::Statistical {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "full resolution is only available for statistical photos",
            ));
        }
        if self.film.trim().is_empty() {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "film id must not be empty",
            ));
        }
        if !self.ev.is_finite() || !(-3.0..=3.0).contains(&self.ev) {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "ev must be a finite number in [-3, 3]",
            ));
        }
        if !self.grain.is_finite() || !(0.0..=10.0).contains(&self.grain) {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "grain must be a finite number in [0, 10]",
            ));
        }
        if !self.halation.is_finite() || !(0.0..=5.0).contains(&self.halation) {
            return Err(EngineError::new(ErrorCode::BadRequest, "halation must be finite in [0, 5]"));
        }
        if let Some(effect) = self.creative_halation {
            if self.mode != RenderMode::Statistical || !effect.valid() {
                return Err(EngineError::new(ErrorCode::BadRequest,
                    "creativeHalation requires a photo, strength in [0, 100] and spread in [0.20, 1.20] mm"));
            }
        }
        if self.smaller_raw && !self.full_resolution {
            return Err(EngineError::new(ErrorCode::BadRequest, "smallerRaw requires a photo export"));
        }
        if self.seed == 0 {
            return Err(EngineError::new(
                ErrorCode::BadRequest,
                "seed must be a non-zero 32-bit signed integer",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogResponse {
    pub v: u32,
    pub ok: bool,
    pub films: Vec<CatalogFilm>,
    pub prints: Vec<CatalogPrint>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogFilm {
    pub id: String,
    pub maker: String,
    pub name: String,
    pub process: String,
    pub quality: String,
    pub iso: Option<serde_json::Number>,
    pub reversal: bool,
    pub bw: bool,
    pub developments: Vec<String>,
    pub default_print: Option<String>,
    pub print_ids: Vec<String>,
    pub sources: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPrint {
    pub id: String,
    pub maker: String,
    pub name: String,
    pub quality: String,
    pub grades: Vec<String>,
    pub sources: BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderResponse {
    pub v: u32,
    pub ok: bool,
    pub mode: RenderMode,
    pub width: usize,
    pub height: usize,
    pub source_width: usize,
    pub source_height: usize,
    pub working_width: usize,
    pub working_height: usize,
    pub film: String,
    pub effective_print: Option<String>,
    pub area_mm: Option<[f64; 4]>,
    pub crystal_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creative_halation: Option<CreativeHalation>,
    pub elapsed_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_request_rejects_positional_fields() {
        let raw = r#"  [1,"statistical","kodak_portra_400",0,0,0,1,{"strength":60,"spread":0.45},false,null,0,9,false]"#;
        assert_eq!(RenderRequest::parse(raw).unwrap_err().code, ErrorCode::BadRequest);
    }

    #[test]
    fn creative_halation_is_explicit_and_strict() {
        let base = r#"{"v":1,"mode":"statistical","film":"kodak_portra_400","development":0,"ev":0,"grain":0,"print":null,"grade":0,"seed":9"#;
        let parse = |value: &str| RenderRequest::parse(&format!(r#"{base},"creativeHalation":{value}}}"#));
        let old = RenderRequest::parse(&format!("{base}}}")).unwrap();
        assert_eq!(old.halation, 1.0);
        assert!(old.creative_halation.is_none());
        for value in ["null", "false", "{}", "[60,0.45]", r#"{"strength":60}"#, r#"{"spread":0.3}"#,
            r#"{"strength":30,"spread":0.5,"x":1}"#, r#"{"strength":30,"strength":60,"spread":0.5}"#] {
            assert_eq!(parse(value).unwrap_err().code, ErrorCode::BadRequest, "{value}");
        }
        for bad in ["null", "NaN", "Infinity", "-1", "1e999", "false", r#""1""#, "100.01"] {
            for value in [format!(r#"{{"strength":{bad},"spread":0.45}}"#),
                          format!(r#"{{"strength":60,"spread":{bad}}}"#)] {
                assert_eq!(parse(&value).unwrap_err().code, ErrorCode::BadRequest, "{value}");
            }
        }
        for spread in [0.19, 1.201] {
            assert!(parse(&format!(r#"{{"strength":60,"spread":{spread}}}"#)).is_err());
        }
        for strength in [0.0, 37.5, 100.0] {
            for step in 0..=20 {
                let spread = (20 + step * 5) as f64 / 100.0;
                let raw = format!(r#"{{"strength":{strength},"spread":{spread}}}"#);
                let mut req = parse(&raw).unwrap();
                assert_eq!(req.creative_halation.unwrap(), CreativeHalation { strength, spread });
                req.mode = RenderMode::Crystal;
                assert!(req.validate_static().is_err());
            }
        }
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!CreativeHalation { strength: bad, spread: 0.45 }.valid());
            assert!(!CreativeHalation { strength: 60.0, spread: bad }.valid());
        }
    }
}
