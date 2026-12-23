//! JNI exports for `org.silverfox.mobile.Native` using `jni = 0.22.5`.

use crate::protocol::{ErrorCode, error_json};
use jni::{
    Env, EnvUnowned,
    errors::ThrowRuntimeExAndDefault,
    objects::{JClass, JObject, JString},
    JValue, jni_sig, jni_str,
    sys::jstring,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

fn read_jstring(env: &mut Env<'_>, value: &JString<'_>, field: &str, check_path: bool) -> Result<String, String> {
    if value.as_raw().is_null() {
        return Err(error_json(
            ErrorCode::BadRequest,
            &format!("{field} must not be null"),
        ));
    }
    let text = value.try_to_string(env).map_err(|_| {
        error_json(
            ErrorCode::BadRequest,
            &format!("invalid {field} string"),
        )
    })?;
    if check_path && text.contains('\0') {
        return Err(error_json(
            ErrorCode::BadRequest,
            &format!("{field} contains invalid NUL character"),
        ));
    }
    Ok(text)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_silverfox_mobile_Native_catalog<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JClass<'local>,
    profiles: JString<'local>,
) -> jstring {
    unowned_env
        .with_env(|env| -> jni::errors::Result<_> {
            let json = match catch_unwind(AssertUnwindSafe(|| {
                let profiles = match read_jstring(env, &profiles, "profiles", true) {
                    Ok(s) => s,
                    Err(err_json) => return err_json,
                };
                match crate::catalog(Path::new(&profiles)) {
                    Ok(ok_json) | Err(ok_json) => ok_json,
                }
            })) {
                Ok(s) => s,
                Err(_) => error_json(ErrorCode::Internal, "internal native error"),
            };
            env.new_string(json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
        .into_raw()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_silverfox_mobile_Native_render<'local>(
    unowned_env: EnvUnowned<'local>,
    _class: JClass<'local>,
    profiles: JString<'local>,
    input: JString<'local>,
    output: JString<'local>,
    request_json: JString<'local>,
) -> jstring {
    render_jni(unowned_env, profiles, input, output, request_json, None)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_silverfox_mobile_Native_renderWithProgress<'local>(
    unowned_env: EnvUnowned<'local>,
    _class: JClass<'local>,
    profiles: JString<'local>,
    input: JString<'local>,
    output: JString<'local>,
    request_json: JString<'local>,
    listener: JObject<'local>,
) -> jstring {
    render_jni(unowned_env, profiles, input, output, request_json, Some(listener))
}

fn render_jni<'local>(
    mut unowned_env: EnvUnowned<'local>,
    profiles: JString<'local>,
    input: JString<'local>,
    output: JString<'local>,
    request_json: JString<'local>,
    listener: Option<JObject<'local>>,
) -> jstring {
    unowned_env
        .with_env(|env| -> jni::errors::Result<_> {
            let json = match catch_unwind(AssertUnwindSafe(|| {
                let profiles = match read_jstring(env, &profiles, "profiles", true) {
                    Ok(s) => s,
                    Err(err_json) => return err_json,
                };
                let input = match read_jstring(env, &input, "input", true) {
                    Ok(s) => s,
                    Err(err_json) => return err_json,
                };
                let output = match read_jstring(env, &output, "output", true) {
                    Ok(s) => s,
                    Err(err_json) => return err_json,
                };
                let request_json = match read_jstring(env, &request_json, "request_json", false) {
                    Ok(s) => s,
                    Err(err_json) => return err_json,
                };
                // The Rayon workers cannot use the caller's local refs or JNIEnv.
                let callback = listener.filter(|l| !l.is_null()).and_then(|l| {
                    Some((env.get_java_vm().ok()?, env.new_global_ref(&l).ok()?))
                });
                let progress = |fraction| {
                    if let Some((vm, target)) = &callback {
                        let _ = vm.attach_current_thread_for_scope(|worker| -> jni::errors::Result<()> {
                            if worker.call_method(
                                target, jni_str!("onProgress"), jni_sig!("(D)V"),
                                &[JValue::Double(fraction)],
                            ).is_err() {
                                worker.exception_clear();
                            }
                            Ok(())
                        });
                    }
                };
                match crate::engine::render_impl(
                    Path::new(&profiles),
                    Path::new(&input),
                    Path::new(&output),
                    &request_json,
                    &progress,
                ) {
                    Ok(json) => json,
                    Err(err) => err.to_json(),
                }
            })) {
                Ok(s) => s,
                Err(_) => error_json(ErrorCode::Internal, "internal native error"),
            };
            env.new_string(json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
        .into_raw()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_silverfox_mobile_Native_inspectInput<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JClass<'local>,
    input: JString<'local>,
) -> jstring {
    unowned_env
        .with_env(|env| -> jni::errors::Result<_> {
            let json = catch_unwind(AssertUnwindSafe(|| {
                let path = match read_jstring(env, &input, "input", true) {
                    Ok(path) => path,
                    Err(error) => return error,
                };
                crate::input::inspect_input(Path::new(&path)).unwrap_or_else(|e| e.to_json())
            }))
            .unwrap_or_else(|_| error_json(ErrorCode::Internal, "internal native error"));
            env.new_string(json)
        })
        .resolve::<ThrowRuntimeExAndDefault>()
        .into_raw()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_silverfox_mobile_Native_sensorPreview<'local>(
    mut unowned_env: EnvUnowned<'local>,
    _class: JClass<'local>,
    input: JString<'local>,
    output: JString<'local>,
) -> jstring {
    unowned_env.with_env(|env| -> jni::errors::Result<_> {
        let json = catch_unwind(AssertUnwindSafe(|| {
            let input = read_jstring(env, &input, "input", true)?;
            let output = read_jstring(env, &output, "output", true)?;
            crate::engine::sensor_preview(Path::new(&input), Path::new(&output)).map_err(|e| e.to_json())
        })).unwrap_or_else(|_| Err(error_json(ErrorCode::Internal, "internal native error")))
            .unwrap_or_else(|e| e);
        env.new_string(json)
    }).resolve::<ThrowRuntimeExAndDefault>().into_raw()
}
