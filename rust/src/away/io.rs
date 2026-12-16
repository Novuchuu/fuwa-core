use super::store::Target;
use std::fs;
use std::path::Path;

pub fn list_bins(target: &Target) -> Result<Vec<String>, String> {
    match target {
        Target::Path(folder) => list_bins_path(folder),
        #[cfg(target_os = "android")]
        Target::Uri { root, app_dir } => jni_list(root, app_dir),
        #[cfg(not(target_os = "android"))]
        Target::Uri { .. } => Ok(Vec::new()),
    }
}

pub fn read_file(target: &Target, name: &str) -> Result<Vec<u8>, String> {
    match target {
        Target::Path(folder) => read_path(folder, name),
        #[cfg(target_os = "android")]
        Target::Uri { root, app_dir } => jni_read(root, app_dir, name),
        #[cfg(not(target_os = "android"))]
        Target::Uri { .. } => Err("no folder".into()),
    }
}

pub fn write_atomic(target: &Target, name: &str, bytes: &[u8]) -> Result<(), String> {
    match target {
        Target::Path(folder) => write_path_atomic(folder, name, bytes),
        #[cfg(target_os = "android")]
        Target::Uri { root, app_dir } => jni_write(root, app_dir, name, bytes),
        #[cfg(not(target_os = "android"))]
        Target::Uri { .. } => Err("no folder".into()),
    }
}

pub fn delete_file(target: &Target, name: &str) -> Result<(), String> {
    match target {
        Target::Path(folder) => {
            let p = folder.join(name);
            let _ = fs::remove_file(p);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Target::Uri { root, app_dir } => jni_delete(root, app_dir, name),
        #[cfg(not(target_os = "android"))]
        Target::Uri { .. } => Ok(()),
    }
}

fn list_bins_path(folder: &Path) -> Result<Vec<String>, String> {
    if !folder.is_dir() {
        return Err("folder unavailable".into());
    }
    let rd = fs::read_dir(folder).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_prefix("fuwa-").and_then(|s| s.strip_suffix(".bin")) {
            if !id.contains('.') && safe_short_id(id) {
                out.push(id.to_string());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn read_path(folder: &Path, name: &str) -> Result<Vec<u8>, String> {
    if !folder.is_dir() {
        return Err("folder unavailable".into());
    }
    fs::read(folder.join(name)).map_err(|e| e.to_string())
}

fn write_path_atomic(folder: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    if !folder.is_dir() {
        return Err("folder unavailable".into());
    }
    let tmp = folder.join(format!("{name}.tmp"));
    let dest = folder.join(name);
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    match fs::rename(&tmp, &dest) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e.to_string())
        }
    }
}

fn safe_short_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

#[cfg(target_os = "android")]
fn jni_env() -> Result<jni::AttachGuard<'static>, String> {
    static VM: std::sync::OnceLock<jni::JavaVM> = std::sync::OnceLock::new();
    if VM.get().is_none() {
        let ctx = ndk_context::android_context();
        let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }.map_err(|e| e.to_string())?;
        let _ = VM.set(vm);
    }
    let Some(vm) = VM.get() else {
        return Err("JavaVM unavailable".into());
    };
    vm.attach_current_thread().map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn android_ctx<'a>() -> jni::objects::JObject<'a> {
    let raw = ndk_context::android_context().context().cast();
    unsafe { jni::objects::JObject::from_raw(raw) }
}

/// Clear a pending Java exception. Android aborts the whole app if a thread goes back to Java,
/// or a later JNI call runs, while an exception is still pending.
#[cfg(target_os = "android")]
fn clear_pending(env: &mut jni::JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
}

/// `app.fuwa.core.AwayFolder`, looked up once. A native thread attached from Rust sees only the
/// system class loader with `FindClass`, so load it through the app context's class loader.
#[cfg(target_os = "android")]
fn away_class(env: &mut jni::JNIEnv) -> Result<jni::objects::GlobalRef, String> {
    static CLASS: std::sync::OnceLock<jni::objects::GlobalRef> = std::sync::OnceLock::new();
    if let Some(c) = CLASS.get() {
        return Ok(c.clone());
    }
    let found = load_away_class(env).or_else(|first| {
        clear_pending(env);
        env.find_class("app/fuwa/core/AwayFolder").map_err(|e| format!("{first}; {e}"))
    });
    let class = match found {
        Ok(c) => c,
        Err(e) => {
            clear_pending(env);
            return Err(format!("AwayFolder class not found: {e}"));
        }
    };
    let global = env.new_global_ref(&class).map_err(|e| e.to_string());
    clear_pending(env);
    let global = global?;
    let _ = CLASS.set(global.clone());
    Ok(global)
}

#[cfg(target_os = "android")]
fn load_away_class<'a>(env: &mut jni::JNIEnv<'a>) -> Result<jni::objects::JClass<'a>, String> {
    let ctx = android_ctx();
    let loader = env
        .call_method(&ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])
        .and_then(|v| v.l())
        .map_err(|e| e.to_string())?;
    if loader.is_null() {
        return Err("no class loader".into());
    }
    let name = env.new_string("app.fuwa.core.AwayFolder").map_err(|e| e.to_string())?;
    let class = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&name)],
        )
        .and_then(|v| v.l())
        .map_err(|e| e.to_string())?;
    if class.is_null() {
        return Err("class loader returned null".into());
    }
    Ok(jni::objects::JClass::from(class))
}

/// Run one JNI call to AwayFolder. Any failure (including a Rust panic inside the bridge) comes
/// back as an error, and no Java exception is left pending.
#[cfg(target_os = "android")]
fn jni_call<T>(
    f: impl FnOnce(&mut jni::JNIEnv, &jni::objects::JObject, &jni::objects::GlobalRef) -> Result<T, String>,
) -> Result<T, String> {
    let run = || -> Result<T, String> {
        let mut env = jni_env()?;
        clear_pending(&mut env);
        let class = away_class(&mut env)?;
        let ctx = android_ctx();
        let out = f(&mut env, &ctx, &class);
        clear_pending(&mut env);
        out
    };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)) {
        Ok(r) => r,
        Err(_) => Err("The away folder couldn't be used on this phone.".into()),
    }
}

#[cfg(target_os = "android")]
fn jni_list(uri: &str, app_dir: &str) -> Result<Vec<String>, String> {
    jni_call(|env, ctx, class| {
        let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
        let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
        let arr = env
            .call_static_method(
                class,
                "listBins",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)[Ljava/lang/String;",
                &[
                    jni::objects::JValue::Object(ctx),
                    jni::objects::JValue::Object(&uri_s),
                    jni::objects::JValue::Object(&sub_s),
                ],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        if arr.is_null() {
            return Ok(Vec::new());
        }
        let arr = jni::objects::JObjectArray::from(arr);
        let len = env.get_array_length(&arr).map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for i in 0..len {
            let obj = env.get_object_array_element(&arr, i).map_err(|e| e.to_string())?;
            if obj.is_null() {
                continue;
            }
            let js = jni::objects::JString::from(obj);
            let s = env.get_string(&js).map_err(|e| e.to_string())?;
            out.push(String::from(s));
        }
        if let Some(err) = out.iter().find_map(|s| s.strip_prefix("ERR:")) {
            return Err(err.to_string());
        }
        Ok(out)
    })
}

#[cfg(target_os = "android")]
fn jni_read(uri: &str, app_dir: &str, name: &str) -> Result<Vec<u8>, String> {
    jni_call(|env, ctx, class| {
        let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
        let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
        let name_s = env.new_string(name).map_err(|e| e.to_string())?;
        let arr = env
            .call_static_method(
                class,
                "readFile",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)[B",
                &[
                    jni::objects::JValue::Object(ctx),
                    jni::objects::JValue::Object(&uri_s),
                    jni::objects::JValue::Object(&sub_s),
                    jni::objects::JValue::Object(&name_s),
                ],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        if arr.is_null() {
            return Err("Couldn't read that file.".into());
        }
        let arr = jni::objects::JByteArray::from(arr);
        let len = env.get_array_length(&arr).map_err(|e| e.to_string())?;
        let mut out = vec![0i8; len as usize];
        env.get_byte_array_region(&arr, 0, &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.into_iter().map(|b| b as u8).collect())
    })
}

#[cfg(target_os = "android")]
fn jni_write(uri: &str, app_dir: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    jni_call(|env, ctx, class| {
        let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
        let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
        let name_s = env.new_string(name).map_err(|e| e.to_string())?;
        let jbytes = env.byte_array_from_slice(bytes).map_err(|e| e.to_string())?;
        let res = env
            .call_static_method(
                class,
                "writeFile",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)Ljava/lang/String;",
                &[
                    jni::objects::JValue::Object(ctx),
                    jni::objects::JValue::Object(&uri_s),
                    jni::objects::JValue::Object(&sub_s),
                    jni::objects::JValue::Object(&name_s),
                    jni::objects::JValue::Object(&jbytes),
                ],
            )
            .map_err(|e| e.to_string())?
            .l()
            .map_err(|e| e.to_string())?;
        let why = java_string(env, res)?;
        if why.is_empty() {
            Ok(())
        } else {
            Err(why)
        }
    })
}

#[cfg(target_os = "android")]
fn jni_delete(uri: &str, app_dir: &str, name: &str) -> Result<(), String> {
    jni_call(|env, ctx, class| {
        let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
        let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
        let name_s = env.new_string(name).map_err(|e| e.to_string())?;
        let res = env
            .call_static_method(
            class,
            "deleteFile",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            &[
                jni::objects::JValue::Object(ctx),
                jni::objects::JValue::Object(&uri_s),
                jni::objects::JValue::Object(&sub_s),
                jni::objects::JValue::Object(&name_s),
            ],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
        let why = java_string(env, res)?;
        if why.is_empty() {
            Ok(())
        } else {
            Err(why)
        }
    })
}

#[cfg(target_os = "android")]
fn java_string(env: &mut jni::JNIEnv, obj: jni::objects::JObject) -> Result<String, String> {
    if obj.is_null() {
        return Ok(String::new());
    }
    let js = jni::objects::JString::from(obj);
    Ok(env.get_string(&js).map_err(|e| e.to_string())?.into())
}
