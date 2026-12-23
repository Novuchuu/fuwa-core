//! Automatic backups on the desktop: one small file per day in the app's own data folder, newest 14 kept.
//! The app's data file (state.rs) is the working copy; these daily files are the safety net if it is ever lost.
//! Restoring is done by the person, through Settings > Your data > "choose a file".

use std::path::Path;

const KEEP: usize = 14;
const MAX_BYTES: usize = 64_000_000;
/// File names start with the app's slug: `fuwa-plan-2026-11-27.json`.
fn prefix() -> String {
    format!("{}-", crate::app().slug)
}

/// `day` must be a plain date like 2026-11-16: it becomes part of a file name, so nothing else is accepted.
fn is_date(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10
        && b.iter()
            .enumerate()
            .all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

pub fn write(dir: &Path, day: &str, data: &str) -> Result<(), String> {
    if !is_date(day) {
        return Err("not a date".into());
    }
    if data.is_empty() || data.len() > MAX_BYTES {
        return Err("backup is empty or too large".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = format!("{}{day}.json", prefix());
    let path = dir.join(&name);
    let tmp = dir.join(format!("{name}.tmp"));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        f.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    prune(dir);
    Ok(())
}

/// Remove the oldest daily files beyond KEEP. Only files this module wrote are ever touched.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut ours: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.strip_prefix(prefix().as_str())
                .and_then(|rest| rest.strip_suffix(".json"))
                .is_some_and(is_date)
        })
        .map(|e| e.path())
        .collect();
    ours.sort();
    let extra = ours.len().saturating_sub(KEEP);
    for old in ours.into_iter().take(extra) {
        let _ = std::fs::remove_file(old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_and_refuses_odd_names() {
        let dir = std::env::temp_dir().join(format!("fuwa-backup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for d in 1..=20 {
            write(&dir, &format!("2026-11-{d:02}"), "{}").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        write(&dir, "2026-11-21", "{}").unwrap();
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), KEEP + 1);
        assert_eq!(names[0], format!("{}2026-11-08.json", prefix()));
        assert!(names.contains(&"notes.txt".to_string()));
        assert!(write(&dir, "../../evil", "{}").is_err());
        assert!(write(&dir, "2026-11-22", "").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
