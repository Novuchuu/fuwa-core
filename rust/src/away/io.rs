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
    VM.get().expect("JavaVM set above").attach_current_thread().map_err(|e| e.to_string())
}

#[cfg(target_os = "android")]
fn android_ctx<'a>() -> Result<jni::objects::JObject<'a>, String> {
    let raw = ndk_context::android_context().context().cast();
    Ok(unsafe { jni::objects::JObject::from_raw(raw) })
}

#[cfg(target_os = "android")]
fn jni_list(uri: &str, app_dir: &str) -> Result<Vec<String>, String> {
    let mut env = jni_env()?;
    let ctx = android_ctx()?;
    let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
    let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
    let arr = env
        .call_static_method(
            "app/fuwa/core/AwayFolder",
            "listBins",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)[Ljava/lang/String;",
            &[
                jni::objects::JValue::Object(&ctx),
                jni::objects::JValue::Object(&uri_s),
                jni::objects::JValue::Object(&sub_s),
            ],
        )
        .map_err(|e| e.to_string())?
        .l()
        .map_err(|e| e.to_string())?;
    let arr = jni::objects::JObjectArray::from(arr);
    let len = env.get_array_length(&arr).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for i in 0..len {
        let obj = env.get_object_array_element(&arr, i).map_err(|e| e.to_string())?;
        let js = jni::objects::JString::from(obj);
        let s = env.get_string(&js).map_err(|e| e.to_string())?;
        out.push(s.into());
    }
    Ok(out)
}

#[cfg(target_os = "android")]
fn jni_read(uri: &str, app_dir: &str, name: &str) -> Result<Vec<u8>, String> {
    let mut env = jni_env()?;
    let ctx = android_ctx()?;
    let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
    let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
    let name_s = env.new_string(name).map_err(|e| e.to_string())?;
    let arr = env
        .call_static_method(
            "app/fuwa/core/AwayFolder",
            "readFile",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)[B",
            &[
                jni::objects::JValue::Object(&ctx),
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
}

#[cfg(target_os = "android")]
fn jni_write(uri: &str, app_dir: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
    let mut env = jni_env()?;
    let ctx = android_ctx()?;
    let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
    let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
    let name_s = env.new_string(name).map_err(|e| e.to_string())?;
    let jbytes = env.byte_array_from_slice(bytes).map_err(|e| e.to_string())?;
    let ok = env
        .call_static_method(
            "app/fuwa/core/AwayFolder",
            "writeFile",
            "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;[B)Z",
            &[
                jni::objects::JValue::Object(&ctx),
                jni::objects::JValue::Object(&uri_s),
                jni::objects::JValue::Object(&sub_s),
                jni::objects::JValue::Object(&name_s),
                jni::objects::JValue::Object(&jbytes),
            ],
        )
        .map_err(|e| e.to_string())?
        .z()
        .map_err(|e| e.to_string())?;
    if ok {
        Ok(())
    } else {
        Err("Couldn't write to that folder.".into())
    }
}

#[cfg(target_os = "android")]
fn jni_delete(uri: &str, app_dir: &str, name: &str) -> Result<(), String> {
    let mut env = jni_env()?;
    let ctx = android_ctx()?;
    let uri_s = env.new_string(uri).map_err(|e| e.to_string())?;
    let sub_s = env.new_string(app_dir).map_err(|e| e.to_string())?;
    let name_s = env.new_string(name).map_err(|e| e.to_string())?;
    let _ = env.call_static_method(
        "app/fuwa/core/AwayFolder",
        "deleteFile",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
        &[
            jni::objects::JValue::Object(&ctx),
            jni::objects::JValue::Object(&uri_s),
            jni::objects::JValue::Object(&sub_s),
            jni::objects::JValue::Object(&name_s),
        ],
    );
    Ok(())
}