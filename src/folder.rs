//! Clips voisins, pour passer de l'un à l'autre sans revenir au sélecteur de fichiers.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Clips `.360` du dossier, dans l'ordre de tournage.
pub fn clips(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("360")))
        .collect();
    found.sort_by_key(|p| order(p));
    found
}

pub fn user_dir(name: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        let name = if name == "VIDEOS" {
            "Movies"
        } else {
            "Pictures"
        };
        return std::env::home_dir().unwrap_or_default().join(name);
    }
    let out = Command::new("xdg-user-dir").arg(name).output();
    out.ok()
        .map(|o| PathBuf::from(OsStr::from_bytes(o.stdout.trim_ascii())))
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default())
}

pub fn own_dir(variable: &str, fallback: &str) -> PathBuf {
    let fallback = match fallback {
        _ if cfg!(not(target_os = "macos")) => fallback,
        ".cache" => "Library/Caches",
        _ => "Library/Application Support",
    };
    std::env::var_os(variable)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| std::env::home_dir().unwrap_or_default().join(fallback))
        .join("lec360")
}

/// Remplace un fichier d'un seul coup : une coupure laisse l'ancien ou le nouveau, jamais un
/// mélange.
pub fn write_atomic(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_added_extension(format!("{}.part", std::process::id()));
    let done = std::fs::write(&part, content).and_then(|()| std::fs::rename(&part, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

pub fn numbered(dir: &Path, name: &str, extension: &str) -> impl Iterator<Item = PathBuf> {
    (1..).map(move |n| match n {
        1 => dir.join(format!("{name}.{extension}")),
        n => dir.join(format!("{name}_{n}.{extension}")),
    })
}

/// La caméra coupe les longs enregistrements : `GS010001` puis `GS020001`. Le numéro
/// d'enregistrement passe donc avant celui du morceau.
fn order(path: &Path) -> (String, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let camera_name = stem.len() == 8
        && stem.starts_with("GS")
        && stem.as_bytes()[2..].iter().all(u8::is_ascii_digit);
    let take = if camera_name { &stem[4..] } else { &stem };
    (take.to_owned(), stem.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapters_of_one_recording_follow_each_other() {
        let mut names = ["GS010002", "GS020001", "Zoé", "GS010001", "été"].map(PathBuf::from);
        names.sort_by_key(|p| order(p));
        let names = names.map(|p| p.to_str().unwrap().to_owned());
        assert_eq!(names, ["GS010001", "GS020001", "GS010002", "Zoé", "été"]);
    }

    #[test]
    fn only_360_files_are_listed() {
        let dir = std::env::temp_dir().join(format!("lec360-dossier-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["b.360", "a.360", "c.mp4", "d.360.part"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let found = clips(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [dir.join("a.360"), dir.join("b.360")]);
        assert!(clips(Path::new("/nulle/part")).is_empty());
    }
}
