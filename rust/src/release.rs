//! A newer official build, checked before it is saved or opened.
//!
//! The bytes come from one of two places, and nowhere else:
//! - a device this one is already paired with, over the sync connection (`p2p`)
//! - `https://github.com/Novuchuu/<repo>/releases/download/...` when the person opts in
//!
//! Either way the installer is refused unless `SHA256SUMS.txt` matches the file and a minisign
//! signature of that sums file checks out against the public key the app set with [`set_pubkey`].
//! The private key is never here. Nothing is opened unless the person asked, and the Windows
//! installer is not run silently.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use blake2::{Blake2b512, Digest as BlakeDigest};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use sha2::Sha256;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, UNIX_EPOCH};
use url::Url;

/// Largest installer Fuwa will accept. The same cap as the phone app sent by "Update from the PC".
pub const MAX_BYTES: u64 = 400 << 20;
const MAX_SUMS: u64 = 16 * 1024;
const MAX_SIG: u64 = 8 * 1024;

/// What a download is for. The two are not interchangeable: a phone may store the installer for the
/// version it is already running, and a PC may only open one that is newer than itself.
#[derive(Debug, Clone)]
pub enum FetchMode {
    /// This PC is behind. `version` must be newer than the app that is running.
    Install { version: String },
    /// Save the installer for the version this device is running, so an older paired PC can take it.
    CacheThisVersion,
}

struct Material {
    keynum: [u8; 8],
    pk: VerifyingKey,
}

static PUB: Mutex<Option<Material>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Remember the minisign public key (`minisign -G -E`). Later calls replace it. A bad key is refused
/// and the previous one stays. The key is public; the matching secret stays out of the repo.
pub fn set_pubkey(text: &str) -> Result<(), String> {
    let key = parse_pubkey(text)?;
    *PUB.lock().unwrap_or_else(|e| e.into_inner()) = Some(key);
    Ok(())
}

pub fn clear_pubkey() {
    *PUB.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn pubkey_is_set() -> bool {
    PUB.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

fn pubkey() -> Result<Material, String> {
    let g = PUB.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_ref() {
        Some(k) => Ok(Material {
            keynum: k.keynum,
            pk: k.pk,
        }),
        None => {
            Err("This app hasn't set a release public key, so it won't install an update.".into())
        }
    }
}

/// `true` when a checked installer for this exact app version is sitting in the sync folder.
/// Cheap on purpose (it does not re-read the installer); sending it checks the bytes again.
pub fn has_setup(sync_dir: &Path) -> bool {
    quick_setup(sync_dir).is_ok()
}

/// The checked installer this device can hand to an older one, after reading the file again.
pub struct Offer {
    pub version: String,
    pub name: String,
    pub size: u64,
    pub sums: String,
    pub sig: String,
    pub path: PathBuf,
}

pub fn load_for_send(sync_dir: &Path, newer_than: &str) -> Result<Offer, String> {
    let version = crate::app().version;
    if !safe_version(version) || !version_newer(version, newer_than) {
        return Err("This device isn't on a newer version.".into());
    }
    let name = setup_name(crate::app().slug, version);
    let dir = release_dir(sync_dir, version)?;
    let path = dir.join(&name);
    let sums = read_text(&dir.join("SHA256SUMS.txt"), MAX_SUMS)?;
    let sig = read_text(&dir.join("SHA256SUMS.txt.minisig"), MAX_SIG)?;
    let (hash, size) = sha256_file(&path)?;
    if size == 0 || size > MAX_BYTES {
        return Err("The saved installer isn't a size Fuwa will share.".into());
    }
    let want = sum_line(&sums, &name).ok_or("SHA256SUMS.txt has no line for the installer.")?;
    if !hash.eq_ignore_ascii_case(&want) {
        return Err("The saved installer doesn't match SHA256SUMS.txt.".into());
    }
    verify_sums(sums.as_bytes(), &sig)?;
    Ok(Offer {
        version: version.to_string(),
        name,
        size,
        sums,
        sig,
        path,
    })
}

/// A checked phone app for this same version, when one was saved next to the installer.
pub fn cached_apk(sync_dir: &Path) -> Option<PathBuf> {
    let version = crate::app().version;
    if !safe_version(version) {
        return None;
    }
    let name = apk_name(crate::app().slug, version);
    let dir = release_dir(sync_dir, version).ok()?;
    let path = dir.join(&name);
    let sums = read_text(&dir.join("SHA256SUMS.txt"), MAX_SUMS).ok()?;
    let sig = read_text(&dir.join("SHA256SUMS.txt.minisig"), MAX_SIG).ok()?;
    verify_sums(sums.as_bytes(), &sig).ok()?;
    let want = sum_line(&sums, &name)?;
    let (hash, size) = sha256_file(&path).ok()?;
    (size > 0 && size <= MAX_BYTES && hash.eq_ignore_ascii_case(&want)).then_some(path)
}

/// Check `tmp` and, only if it matches, move it into the sync folder under its own version.
/// `rule` says whether this device may keep a copy of its own version or only a newer one.
#[derive(Debug, Clone)]
pub enum VersionRule {
    NewerThanThisApp,
    ThisAppVersion,
    /// Newer than this exact version. The sync code passes this device's own version.
    Baseline(String),
}

pub fn accept_installer(
    sync_dir: &Path,
    version: &str,
    sums: &str,
    sig: &str,
    tmp: &Path,
    rule: VersionRule,
) -> Result<PathBuf, String> {
    let version = require_version(version, rule)?;
    if sums.len() as u64 > MAX_SUMS || sig.len() as u64 > MAX_SIG {
        let _ = std::fs::remove_file(tmp);
        return Err("The checksum or the signature is far too long.".into());
    }
    verify_sums(sums.as_bytes(), sig).map_err(|e| {
        let _ = std::fs::remove_file(tmp);
        e
    })?;
    let name = setup_name(crate::app().slug, &version);
    let want = match sum_line(sums, &name) {
        Some(h) => h,
        None => {
            let _ = std::fs::remove_file(tmp);
            return Err("SHA256SUMS.txt has no line for the installer.".into());
        }
    };
    let (hash, size) = match sha256_file(tmp) {
        Ok(x) => x,
        Err(e) => {
            let _ = std::fs::remove_file(tmp);
            return Err(e);
        }
    };
    if size == 0 || size > MAX_BYTES || !hash.eq_ignore_ascii_case(&want) {
        let _ = std::fs::remove_file(tmp);
        return Err("The installer doesn't match SHA256SUMS.txt.".into());
    }
    let dir = release_dir(sync_dir, &version)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(&name);
    let part = dir.join(format!("{name}.part"));
    if tmp != part.as_path() && tmp != dest.as_path() {
        std::fs::rename(tmp, &part)
            .or_else(|_| {
                std::fs::copy(tmp, &part)
                    .map(|_| ())
                    .and_then(|_| std::fs::remove_file(tmp))
            })
            .map_err(|e| e.to_string())?;
    }
    std::fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    write_file(&dir.join("SHA256SUMS.txt"), sums.as_bytes())?;
    write_file(&dir.join("SHA256SUMS.txt.minisig"), sig.as_bytes())?;
    let mark = serde_json::json!({
        "version": version,
        "name": name,
        "sha256": hash.to_ascii_lowercase(),
        "size": size,
        "mtime": mtime(&dest),
    });
    write_file(&dir.join("verified.json"), mark.to_string().as_bytes())?;
    Ok(dest)
}

/// Download one official release. Only GitHub Releases for this app's own repo, and only after the
/// signature checks. Does not open the installer.
pub fn fetch(sync_dir: &Path, mode: FetchMode) -> Result<PathBuf, String> {
    let cache_apk = matches!(mode, FetchMode::CacheThisVersion);
    let (version, rule) = match mode {
        FetchMode::Install { version } => (
            require_version(&version, VersionRule::NewerThanThisApp)?,
            VersionRule::NewerThanThisApp,
        ),
        FetchMode::CacheThisVersion => (
            require_version(crate::app().version, VersionRule::ThisAppVersion)?,
            VersionRule::ThisAppVersion,
        ),
    };
    // Fail before any network use when the key is missing.
    let _ = pubkey()?;
    let slug = crate::app().slug;
    let (owner, repo) =
        repo_for(slug).ok_or("This app doesn't publish a release Fuwa will fetch.")?;
    let sums_name = "SHA256SUMS.txt";
    let sig_name = "SHA256SUMS.txt.minisig";
    let exe_name = setup_name(slug, &version);
    let digests = release_digests(owner, repo, &version);
    let sums_bytes = get_asset(owner, repo, &version, sums_name, MAX_SUMS, digests.as_ref())?;
    let sig_bytes = get_asset(owner, repo, &version, sig_name, MAX_SIG, digests.as_ref())?;
    let sums =
        String::from_utf8(sums_bytes).map_err(|_| "SHA256SUMS.txt isn't text.".to_string())?;
    let sig = String::from_utf8(sig_bytes).map_err(|_| "The signature isn't text.".to_string())?;
    verify_sums(sums.as_bytes(), &sig)?;
    let dir = std::env::temp_dir().join(format!("fuwa-release-{}-{}", std::process::id(), version));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{exe_name}.part"));
    download_to(
        &download_url(owner, repo, &version, &exe_name)?,
        &tmp,
        MAX_BYTES,
    )?;
    if let Some(map) = digests.as_ref() {
        if let Some(want) = map.get(&exe_name) {
            let (hash, _) = sha256_file(&tmp)?;
            if !hash.eq_ignore_ascii_case(want) {
                let _ = std::fs::remove_dir_all(&dir);
                return Err("The download doesn't match the checksum GitHub published.".into());
            }
        }
    }
    let path = accept_installer(sync_dir, &version, &sums, &sig, &tmp, rule)?;
    if cache_apk {
        let apk = apk_name(slug, &version);
        if sum_line(&sums, &apk).is_some() {
            let apk_tmp = dir.join(format!("{apk}.part"));
            if download_to(
                &download_url(owner, repo, &version, &apk)?,
                &apk_tmp,
                MAX_BYTES,
            )
            .is_ok()
            {
                let _ = accept_named(sync_dir, &version, &sums, &sig, &apk_tmp, &apk);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(path)
}

/// Open a Windows installer that was already checked and still matches. Refuses any other path.
/// On a phone or a Linux PC the file stays where it is and is not run.
pub fn launch(sync_dir: &Path, path: &Path) -> Result<(), String> {
    let root = sync_dir.join("releases");
    let path = path
        .canonicalize()
        .map_err(|_| "The installer isn't there.".to_string())?;
    let root = root
        .canonicalize()
        .map_err(|_| "The installer isn't there.".to_string())?;
    if !path.starts_with(&root) {
        return Err("That file isn't an installer this app checked.".into());
    }
    let version = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("");
    require_version(version, VersionRule::NewerThanThisApp)?;
    let name = setup_name(crate::app().slug, version);
    if path.file_name().and_then(|s| s.to_str()) != Some(name.as_str()) {
        return Err("That file isn't the Windows installer.".into());
    }
    let dir = path.parent().unwrap();
    let sums = read_text(&dir.join("SHA256SUMS.txt"), MAX_SUMS)?;
    let sig = read_text(&dir.join("SHA256SUMS.txt.minisig"), MAX_SIG)?;
    verify_sums(sums.as_bytes(), &sig)?;
    let want = sum_line(&sums, &name).ok_or("SHA256SUMS.txt has no line for the installer.")?;
    let (hash, size) = sha256_file(&path)?;
    if size == 0 || size > MAX_BYTES || !hash.eq_ignore_ascii_case(&want) {
        return Err("The installer doesn't match SHA256SUMS.txt.".into());
    }
    #[cfg(windows)]
    {
        std::process::Command::new(&path)
            .spawn()
            .map(|_| ())
            .map_err(|_| "The installer didn't open.".to_string())
    }
    #[cfg(not(windows))]
    {
        Err("This installer is for Windows. It was checked and saved, and was not opened.".into())
    }
}

fn accept_named(
    sync_dir: &Path,
    version: &str,
    sums: &str,
    sig: &str,
    tmp: &Path,
    name: &str,
) -> Result<PathBuf, String> {
    verify_sums(sums.as_bytes(), sig)?;
    let want = sum_line(sums, name).ok_or("SHA256SUMS.txt has no line for that file.")?;
    let (hash, size) = sha256_file(tmp)?;
    if size == 0 || size > MAX_BYTES || !hash.eq_ignore_ascii_case(&want) {
        let _ = std::fs::remove_file(tmp);
        return Err("That file doesn't match SHA256SUMS.txt.".into());
    }
    let dir = release_dir(sync_dir, version)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(name);
    std::fs::rename(tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn quick_setup(sync_dir: &Path) -> Result<(), String> {
    let version = crate::app().version;
    if !safe_version(version) {
        return Err("version".into());
    }
    let dir = release_dir(sync_dir, version)?;
    let mark: serde_json::Value =
        serde_json::from_str(&read_text(&dir.join("verified.json"), 4096)?)
            .map_err(|e| e.to_string())?;
    let name = setup_name(crate::app().slug, version);
    if mark.get("name").and_then(|v| v.as_str()) != Some(name.as_str()) {
        return Err("mark".into());
    }
    let size = mark.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
    let when = mark.get("mtime").and_then(|v| v.as_u64()).unwrap_or(0);
    let sha = mark.get("sha256").and_then(|v| v.as_str()).unwrap_or("");
    let path = dir.join(&name);
    let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
    if meta.len() != size || mtime(&path) != when || size == 0 || size > MAX_BYTES {
        return Err("mark".into());
    }
    let sums = read_text(&dir.join("SHA256SUMS.txt"), MAX_SUMS)?;
    let sig = read_text(&dir.join("SHA256SUMS.txt.minisig"), MAX_SIG)?;
    let want = sum_line(&sums, &name).ok_or("sums")?;
    if !sha.eq_ignore_ascii_case(&want) {
        return Err("sums".into());
    }
    verify_sums(sums.as_bytes(), &sig)
}

fn require_version(version: &str, rule: VersionRule) -> Result<String, String> {
    if !safe_version(version) {
        return Err("That isn't a version Fuwa will install.".into());
    }
    match rule {
        VersionRule::NewerThanThisApp if version_newer(version, crate::app().version) => {
            Ok(version.to_string())
        }
        VersionRule::NewerThanThisApp => Err("That release isn't newer than this app.".into()),
        VersionRule::ThisAppVersion if version == crate::app().version => Ok(version.to_string()),
        VersionRule::ThisAppVersion => {
            Err("Only the installer for this same version can be saved.".into())
        }
        VersionRule::Baseline(older) if version_newer(version, &older) => Ok(version.to_string()),
        VersionRule::Baseline(_) => Err("That release isn't newer than this app.".into()),
    }
}

fn safe_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 3
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
        })
}

fn version_newer(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.split(['.', '-'])
            .map(|x| x.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    let (a, b) = (n(a), n(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x > y;
        }
    }
    false
}

pub(crate) fn setup_name(slug: &str, version: &str) -> String {
    format!("{slug}-{version}-setup.exe")
}

fn apk_name(slug: &str, version: &str) -> String {
    format!("{slug}-{version}.apk")
}

fn release_dir(sync_dir: &Path, version: &str) -> Result<PathBuf, String> {
    if !safe_version(version) {
        return Err("That isn't a version Fuwa will install.".into());
    }
    Ok(sync_dir.join("releases").join(version))
}

/// The four apps, and only those. The test app has none, so a test cannot be pointed at another repo.
pub fn repo_for(slug: &str) -> Option<(&'static str, &'static str)> {
    Some(match slug {
        "fuwa-focus" => ("Novuchuu", "fuwa-focus"),
        "fuwa-plan" => ("Novuchuu", "fuwa-plan"),
        "fuwa-note" => ("Novuchuu", "fuwa-note"),
        "fuwa-cards" => ("Novuchuu", "Fuwa-card"),
        _ => return None,
    })
}

fn allowed_file(slug: &str, version: &str, file: &str) -> bool {
    file == "SHA256SUMS.txt"
        || file == "SHA256SUMS.txt.minisig"
        || file == setup_name(slug, version)
        || file == apk_name(slug, version)
}

/// The only URL a download may start at. `None` for anything else, including another host or another repo.
pub fn download_url(owner: &str, repo: &str, version: &str, file: &str) -> Result<String, String> {
    let slug = slug_for(owner, repo).ok_or("That isn't a Fuwa release.")?;
    if !safe_version(version) || !allowed_file(slug, version, file) {
        return Err("That isn't a file from a Fuwa release.".into());
    }
    Ok(format!(
        "https://github.com/{owner}/{repo}/releases/download/v{version}/{file}"
    ))
}

fn api_url(owner: &str, repo: &str, version: &str) -> Result<String, String> {
    let _ = slug_for(owner, repo).ok_or("That isn't a Fuwa release.")?;
    if !safe_version(version) {
        return Err("That isn't a version Fuwa will install.".into());
    }
    Ok(format!(
        "https://api.github.com/repos/{owner}/{repo}/releases/tags/v{version}"
    ))
}

fn slug_for<'a>(owner: &str, repo: &str) -> Option<&'a str> {
    match (owner, repo) {
        ("Novuchuu", "fuwa-focus") => Some("fuwa-focus"),
        ("Novuchuu", "fuwa-plan") => Some("fuwa-plan"),
        ("Novuchuu", "fuwa-note") => Some("fuwa-note"),
        ("Novuchuu", "Fuwa-card") => Some("fuwa-cards"),
        _ => None,
    }
}

fn initial_allowed(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw) else { return false };
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
    {
        return false;
    }
    let host = u.host_str().unwrap_or("");
    let path = u.path();
    if path.contains("..") || path.contains('\\') {
        return false;
    }
    match host {
        "github.com" => github_download_path(path),
        "api.github.com" => github_api_path(path),
        _ => false,
    }
}

fn github_download_path(path: &str) -> bool {
    let mut bits = path.trim_matches('/').split('/');
    let (Some(owner), Some(repo), Some("releases"), Some("download"), Some(tag), Some(file), None) = (
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
    ) else {
        return false;
    };
    let Some(version) = tag.strip_prefix('v') else {
        return false;
    };
    let Some(slug) = slug_for(owner, repo) else {
        return false;
    };
    safe_version(version) && allowed_file(slug, version, file)
}

fn github_api_path(path: &str) -> bool {
    let mut bits = path.trim_matches('/').split('/');
    let (Some("repos"), Some(owner), Some(repo), Some("releases"), Some("tags"), Some(tag), None) = (
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
        bits.next(),
    ) else {
        return false;
    };
    let Some(version) = tag.strip_prefix('v') else {
        return false;
    };
    slug_for(owner, repo).is_some() && safe_version(version)
}

fn redirect_allowed(raw: &str) -> bool {
    let Ok(u) = Url::parse(raw) else { return false };
    if u.scheme() != "https"
        || !u.username().is_empty()
        || u.password().is_some()
        || u.port().is_some()
        || u.fragment().is_some()
    {
        return false;
    }
    let host = u.host_str().unwrap_or("");
    match host {
        "github.com" | "api.github.com" => u.query().is_none() && initial_allowed(raw),
        "release-assets.githubusercontent.com"
        | "objects.githubusercontent.com"
        | "github-releases.githubusercontent.com" => {
            !u.path().contains("..") && !u.path().contains('\\')
        }
        _ => false,
    }
}

fn get_asset(
    owner: &str,
    repo: &str,
    version: &str,
    file: &str,
    max: u64,
    digests: Option<&std::collections::BTreeMap<String, String>>,
) -> Result<Vec<u8>, String> {
    let bytes = http_get(&download_url(owner, repo, version, file)?)?;
    if bytes.len() as u64 > max {
        return Err("The download is larger than a Fuwa release.".into());
    }
    if let Some(want) = digests.and_then(|m| m.get(file)) {
        let got = hex(&Sha256::digest(&bytes));
        if !got.eq_ignore_ascii_case(want) {
            return Err("The download doesn't match the checksum GitHub published.".into());
        }
    }
    Ok(bytes)
}

fn download_to(url: &str, dest: &Path, max: u64) -> Result<(), String> {
    let bytes = http_get(url)?;
    if bytes.len() as u64 > max || bytes.is_empty() {
        return Err("The download is larger than a Fuwa release.".into());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    write_file(dest, &bytes)
}

fn http_get(start: &str) -> Result<Vec<u8>, String> {
    if !initial_allowed(start) {
        return Err("That address isn't a Fuwa release.".into());
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(180))
        .build();
    let mut current = start.to_string();
    for hop in 0..5 {
        let mut req = agent
            .get(&current)
            .set("User-Agent", "fuwa-core")
            .set("Accept", "application/octet-stream, application/json");
        if hop == 0 {
            if let Some(token) = release_token() {
                req = req.set("Authorization", &format!("Bearer {token}"));
            }
        }
        match req.call() {
            Ok(resp) => return read_body(resp.into_reader()),
            Err(ureq::Error::Status(code, resp)) if (300..400).contains(&code) => {
                let loc = resp.header("Location").unwrap_or("").to_string();
                let next = Url::parse(&current)
                    .ok()
                    .and_then(|b| b.join(&loc).ok())
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                if !redirect_allowed(&next) {
                    return Err(
                        "The download was redirected somewhere that isn't a GitHub release.".into(),
                    );
                }
                current = next;
            }
            Err(ureq::Error::Status(404, _)) => {
                return Err("That version isn't on GitHub Releases.".into());
            }
            Err(ureq::Error::Status(_, _)) => {
                return Err("Couldn't download the release from GitHub.".into());
            }
            Err(_) => return Err("Couldn't reach GitHub Releases.".into()),
        }
    }
    Err("The download was redirected too many times.".into())
}

fn read_body(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut buf = Vec::new();
    reader
        .take(MAX_BYTES + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "The download stopped part-way.".to_string())?;
    if buf.len() as u64 > MAX_BYTES {
        return Err("The download is larger than a Fuwa release.".into());
    }
    Ok(buf)
}

/// Asset name → sha256 hex, from the release API. `None` when GitHub can't be asked (the signature
/// check still has to pass). An error when GitHub answered and this version isn't there.
fn release_digests(
    owner: &str,
    repo: &str,
    version: &str,
) -> Option<std::collections::BTreeMap<String, String>> {
    let url = api_url(owner, repo, version).ok()?;
    let bytes = http_get(&url).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let assets = v.get("assets")?.as_array()?;
    let mut out = std::collections::BTreeMap::new();
    for a in assets {
        let Some(name) = a.get("name").and_then(|n| n.as_str()) else {
            continue;
        };
        let Some(digest) = a.get("digest").and_then(|d| d.as_str()) else {
            continue;
        };
        let Some(hex) = digest.strip_prefix("sha256:") else {
            continue;
        };
        if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            out.insert(name.to_string(), hex.to_ascii_lowercase());
        }
    }
    Some(out)
}

/// A token the person put on this computer, sent only on the first request to github.com or
/// api.github.com (never to the download redirect, and never logged). Missing is fine for a public release.
fn release_token() -> Option<String> {
    if let Ok(t) = std::env::var("FUWA_RELEASE_TOKEN") {
        return clean_token(&t);
    }
    let path = crate::shared_dir()?.join("release-token");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).ok()?.permissions().mode();
        if mode & 0o077 != 0 {
            return None;
        }
    }
    clean_token(&std::fs::read_to_string(path).ok()?)
}

fn clean_token(t: &str) -> Option<String> {
    let t = t.trim();
    if (20..=200).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_graphic()) {
        Some(t.to_string())
    } else {
        None
    }
}

fn parse_pubkey(text: &str) -> Result<Material, String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
        .ok_or("That isn't a minisign public key.")?;
    let raw = B64
        .decode(line)
        .map_err(|_| "That isn't a minisign public key.".to_string())?;
    if raw.len() != 42 || &raw[0..2] != b"Ed" {
        return Err(
            "Fuwa checks an Ed25519 minisign key (minisign -G -E). This key is a different kind."
                .into(),
        );
    }
    let mut keynum = [0u8; 8];
    keynum.copy_from_slice(&raw[2..10]);
    let pk = VerifyingKey::from_bytes(raw[10..42].try_into().unwrap())
        .map_err(|_| "That isn't a minisign public key.".to_string())?;
    Ok(Material { keynum, pk })
}

fn verify_sums(sums: &[u8], sig_text: &str) -> Result<(), String> {
    let key = pubkey()?;
    let lines: Vec<&str> = sig_text
        .lines()
        .map(|l| l.trim_end_matches(['\r', '\n']))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 4
        || !lines[0].starts_with("untrusted comment: ")
        || !lines[2].starts_with("trusted comment: ")
    {
        return Err("The signature isn't a minisign signature.".into());
    }
    let trusted = &lines[2]["trusted comment: ".len()..];
    // Minisign's own comment is "timestamp:…\tfile:…", so a tab is allowed. Other controls are not.
    if trusted.chars().any(|c| c != '\t' && c.is_control()) {
        return Err("The signature isn't a minisign signature.".into());
    }
    let raw = B64
        .decode(lines[1].trim())
        .map_err(|_| "The signature isn't a minisign signature.".to_string())?;
    if raw.len() != 74 {
        return Err("The signature isn't a minisign signature.".into());
    }
    let alg = &raw[0..2];
    if raw[2..10] != key.keynum {
        return Err("The signature was made by a different key.".into());
    }
    let sig = Signature::from_slice(&raw[10..74])
        .map_err(|_| "The signature isn't a minisign signature.".to_string())?;
    let signed: Vec<u8> = if alg == b"ED" {
        Blake2b512::digest(sums).to_vec()
    } else if alg == b"Ed" {
        sums.to_vec()
    } else {
        return Err("Fuwa checks Ed25519 minisign signatures, not this other kind.".into());
    };
    key.pk
        .verify(&signed, &sig)
        .map_err(|_| "The update's signature doesn't check out.".to_string())?;
    let global = B64
        .decode(lines[3].trim())
        .map_err(|_| "The signature isn't a minisign signature.".to_string())?;
    if global.len() != 64 {
        return Err("The signature isn't a minisign signature.".into());
    }
    let global = Signature::from_slice(&global)
        .map_err(|_| "The signature isn't a minisign signature.".to_string())?;
    let mut comment = raw[10..74].to_vec();
    comment.extend_from_slice(trusted.as_bytes());
    key.pk
        .verify(&comment, &global)
        .map_err(|_| "The update's signature doesn't check out.".to_string())?;
    Ok(())
}

fn sum_line(sums: &str, name: &str) -> Option<String> {
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return None;
    }
    for line in sums.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut bits = line.split_whitespace();
        let hash = bits.next()?;
        let file = bits.next()?;
        if bits.next().is_some() || file != name {
            continue;
        }
        if hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
        return None;
    }
    None
}

fn sha256_file(path: &Path) -> Result<(String, u64), String> {
    let mut f = File::open(path).map_err(|_| "The installer isn't there.".to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut n = 0u64;
    loop {
        let k = f
            .read(&mut buf)
            .map_err(|_| "The installer couldn't be read.".to_string())?;
        if k == 0 {
            break;
        }
        n += k as u64;
        if n > MAX_BYTES {
            return Err("The installer is larger than a Fuwa release.".into());
        }
        hasher.update(&buf[..k]);
    }
    Ok((hex(&hasher.finalize()), n))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn read_text(path: &Path, max: u64) -> Result<String, String> {
    let f = File::open(path).map_err(|_| "A release file is missing.".to_string())?;
    let mut buf = Vec::new();
    f.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.len() as u64 > max {
        return Err("A release file is far too long.".into());
    }
    String::from_utf8(buf).map_err(|_| "A release file isn't text.".to_string())
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut f = File::create(path).map_err(|e| e.to_string())?;
    f.write_all(bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    Ok(())
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) fn test_signature(sums: &str) -> (String, String) {
    let signed = tests::sign_sums(sums, true);
    (signed.pub_text, signed.sig)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer;

    pub(super) struct Signed {
        pub(super) pub_text: String,
        pub(super) sums: String,
        pub(super) sig: String,
    }

    pub(super) fn sign_sums(sums: &str, prehash: bool) -> Signed {
        let mut seed = [0u8; 32];
        getrandom::getrandom(&mut seed).unwrap();
        let signing = ed25519_dalek::SigningKey::from_bytes(&seed);
        let verify = signing.verifying_key();
        let mut keynum = [7u8; 8];
        getrandom::getrandom(&mut keynum).unwrap();
        let mut pk = Vec::new();
        pk.extend_from_slice(b"Ed");
        pk.extend_from_slice(&keynum);
        pk.extend_from_slice(verify.as_bytes());
        let body = if prehash {
            Blake2b512::digest(sums.as_bytes()).to_vec()
        } else {
            sums.as_bytes().to_vec()
        };
        let sig = signing.sign(&body);
        let mut raw = Vec::new();
        raw.extend_from_slice(if prehash { b"ED" } else { b"Ed" });
        raw.extend_from_slice(&keynum);
        raw.extend_from_slice(&sig.to_bytes());
        let trusted = "timestamp:1\tfile:SHA256SUMS.txt\thashed";
        let mut comment = sig.to_bytes().to_vec();
        comment.extend_from_slice(trusted.as_bytes());
        let global = signing.sign(&comment);
        let sig_text = format!(
            "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {trusted}\n{}\n",
            B64.encode(&raw),
            B64.encode(global.to_bytes())
        );
        Signed {
            pub_text: format!(
                "untrusted comment: minisign public key\n{}\n",
                B64.encode(pk)
            ),
            sums: sums.to_string(),
            sig: sig_text,
        }
    }

    fn with_key<T>(text: &str, f: impl FnOnce() -> T) -> T {
        let _g = lock();
        set_pubkey(text).unwrap();
        let out = f();
        clear_pubkey();
        out
    }

    #[test]
    fn a_prehash_signature_checks_and_a_changed_byte_does_not() {
        let sums = format!(
            "{}  fuwa-test-9.9.9-setup.exe\n",
            hex(&Sha256::digest(b"MZ-fake-installer"))
        );
        let signed = sign_sums(&sums, true);
        with_key(&signed.pub_text, || {
            verify_sums(signed.sums.as_bytes(), &signed.sig).unwrap();
            let mut bad = signed.sums.clone();
            bad.push(' ');
            assert!(verify_sums(bad.as_bytes(), &signed.sig).is_err());
        });
        clear_pubkey();
        assert!(verify_sums(signed.sums.as_bytes(), &signed.sig).is_err());
    }

    #[test]
    fn a_legacy_raw_signature_checks_too() {
        let sums = "ab".repeat(32) + "  SHA256SUMS.txt\n";
        let signed = sign_sums(&sums, false);
        with_key(&signed.pub_text, || {
            verify_sums(signed.sums.as_bytes(), &signed.sig).unwrap()
        });
    }

    #[test]
    fn another_key_and_a_slh_key_are_refused() {
        let signed = sign_sums("aa\n", true);
        let other = sign_sums("aa\n", true);
        with_key(&other.pub_text, || {
            assert!(
                verify_sums(signed.sums.as_bytes(), &signed.sig)
                    .unwrap_err()
                    .contains("different key")
            );
        });
        assert!(set_pubkey("untrusted comment: x\nAAAA\n").is_err());
        let mut slh = b"SL".to_vec();
        slh.extend_from_slice(&[0u8; 40]);
        let text = format!(
            "untrusted comment: minisign2 public key\n{}\n",
            B64.encode(slh)
        );
        assert!(set_pubkey(&text).unwrap_err().contains("Ed25519"));
    }

    #[test]
    fn only_novu_release_urls_are_built() {
        let ok = download_url(
            "Novuchuu",
            "fuwa-plan",
            "0.1.2",
            "fuwa-plan-0.1.2-setup.exe",
        )
        .unwrap();
        assert_eq!(
            ok,
            "https://github.com/Novuchuu/fuwa-plan/releases/download/v0.1.2/fuwa-plan-0.1.2-setup.exe"
        );
        assert!(initial_allowed(&ok));
        assert!(download_url("Novuchuu", "fuwa-plan", "0.1.2", "../secret").is_err());
        assert!(download_url("evil", "fuwa-plan", "0.1.2", "SHA256SUMS.txt").is_err());
        assert!(
            download_url(
                "Novuchuu",
                "fuwa-plan",
                "0.1.2",
                "fuwa-note-0.1.2-setup.exe"
            )
            .is_err()
        );
        assert!(download_url("Novuchuu", "Fuwa-card", "1.0.0", "fuwa-cards-1.0.0.apk").is_ok());
        assert!(repo_for("fuwa-test").is_none());
        assert!(!initial_allowed(
            "http://github.com/Novuchuu/fuwa-plan/releases/download/v0.1.2/SHA256SUMS.txt"
        ));
        assert!(!initial_allowed(
            "https://user:pw@github.com/Novuchuu/fuwa-plan/releases/download/v0.1.2/SHA256SUMS.txt"
        ));
        assert!(!initial_allowed(
            "https://github.com.evil/Novuchuu/fuwa-plan/releases/download/v0.1.2/SHA256SUMS.txt"
        ));
        assert!(!initial_allowed(
            "https://github.com/other/fuwa-plan/releases/download/v0.1.2/SHA256SUMS.txt"
        ));
        assert!(!initial_allowed("https://objects.githubusercontent.com/x"));
        assert!(redirect_allowed(
            "https://objects.githubusercontent.com/github-production-release-asset/x?token=1"
        ));
        assert!(redirect_allowed(
            "https://release-assets.githubusercontent.com/github-production-release-asset/x"
        ));
        assert!(!redirect_allowed("https://evil.githubusercontent.com/x"));
        assert!(!redirect_allowed(
            "https://raw.githubusercontent.com/Novuchuu/fuwa-plan/main/README.md"
        ));
        assert!(!redirect_allowed("http://objects.githubusercontent.com/x"));
    }

    #[test]
    fn a_newer_signed_installer_is_kept_and_a_stray_file_is_not_opened() {
        let _g = lock();
        clear_pubkey();
        let exe = b"MZ-setup-bytes";
        let hash = hex(&Sha256::digest(exe));
        let version = "9.9.9";
        let name = setup_name("fuwa-test", version);
        let sums = format!("{hash}  {name}\n");
        let signed = sign_sums(&sums, true);
        set_pubkey(&signed.pub_text).unwrap();
        let root = std::env::temp_dir().join(format!("fuwa-rel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sync = root.join("sync");
        std::fs::create_dir_all(&sync).unwrap();
        let tmp = root.join("in.part");
        std::fs::write(&tmp, exe).unwrap();
        let path = accept_installer(
            &sync,
            version,
            &signed.sums,
            &signed.sig,
            &tmp,
            VersionRule::NewerThanThisApp,
        )
        .unwrap();
        assert!(path.ends_with(&name));
        assert!(
            !has_setup(&sync),
            "has_setup is about this app's own version"
        );
        let outside = root.join("evil-setup.exe");
        std::fs::write(&outside, exe).unwrap();
        assert!(
            launch(&sync, &outside)
                .unwrap_err()
                .contains("isn't an installer")
        );
        let opened = launch(&sync, &path).unwrap_err();
        assert!(
            opened.contains("Windows") || opened.contains("didn't open"),
            "{opened}"
        );
        clear_pubkey();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_running_version_can_be_saved_for_another_device() {
        let _g = lock();
        let version = crate::app().version;
        if !safe_version(version) {
            return;
        }
        let exe = b"this-version";
        let name = setup_name(crate::app().slug, version);
        let hash = hex(&Sha256::digest(exe));
        let sums = format!("{hash}  {name}\n");
        let signed = sign_sums(&sums, true);
        set_pubkey(&signed.pub_text).unwrap();
        let sync = std::env::temp_dir().join(format!("fuwa-rel-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&sync);
        std::fs::create_dir_all(&sync).unwrap();
        let tmp = sync.join("part");
        std::fs::write(&tmp, exe).unwrap();
        accept_installer(
            &sync,
            version,
            &signed.sums,
            &signed.sig,
            &tmp,
            VersionRule::ThisAppVersion,
        )
        .unwrap();
        assert!(has_setup(&sync));
        let offer = load_for_send(&sync, "0.0.1").unwrap();
        assert_eq!(offer.version, version);
        assert!(
            load_for_send(&sync, version).is_err(),
            "not newer than itself"
        );
        let bad = sync.join("releases").join(version).join(&name);
        std::fs::write(&bad, b"tampered").unwrap();
        assert!(load_for_send(&sync, "0.0.1").is_err());
        clear_pubkey();
        let _ = std::fs::remove_dir_all(&sync);
    }
}
