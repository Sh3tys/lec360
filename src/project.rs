//! Réglages d'un clip, retrouvés à sa prochaine ouverture.

use crate::folder::write_atomic;
use crate::framing::{FOV_RANGE, Follow, Shot};
use crate::probe::ClipInfo;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u32,
    clip: String,
    size: u64,
    modified: i64,
    shot: Shot,
}

/// Nom propre à ce clip : il le suit d'un dossier à l'autre, et change si la vidéo est remplacée.
pub fn key(clip: &ClipInfo) -> String {
    name(&clip.path, clip.size, clip.mtime)
}

fn name(path: &Path, size: u64, modified: i64) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    // Un nom de fichier a une longueur limitée.
    let stem: String = stem.chars().take(40).collect();
    format!("{stem}-{size}-{modified}")
}

/// Au premier lancement, reprend les réglages laissés par la version 1, sans y toucher.
pub fn import(old: &Path, new: &Path) {
    if new.exists() {
        return;
    }
    let files = std::fs::read_dir(old).into_iter().flatten().flatten();
    let mut files: Vec<_> = files
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    // Un clip déplacé peut en avoir plusieurs : les plus récents en dernier.
    files.sort();
    for (_, file) in files {
        let text = std::fs::read(file).unwrap_or_default();
        if let Ok(s) = serde_json::from_slice::<Saved>(&text) {
            let name = name(s.clip.as_ref(), s.size, s.modified);
            let _ = write_atomic(&new.join(name + ".json"), &text);
        }
    }
}

pub fn load(dir: &Path, clip: &ClipInfo) -> Option<Shot> {
    let text = std::fs::read(dir.join(key(clip) + ".json")).ok()?;
    let saved: Saved = serde_json::from_slice(&text).ok()?;
    if saved.version != VERSION {
        return None;
    }
    let mut shot = saved.shot;
    let last = clip.frames - 1;
    shot.trim.1 = shot.trim.1.min(last);
    shot.trim.0 = shot.trim.0.min(shot.trim.1);
    shot.keyframes.retain(|k| k.frame <= last);
    shot.keyframes.sort_by_key(|k| k.frame);
    shot.keyframes.dedup_by_key(|k| k.frame);
    shot.subject = shot.subject.map(|s| s.fit(clip.frames));
    let framings = shot.keyframes.iter_mut().map(|k| &mut k.framing);
    for f in framings.chain([&mut shot.base]) {
        f.fov = f.fov.clamp(*FOV_RANGE.start(), *FOV_RANGE.end());
        if shot.subject.is_none() && f.follow == Follow::Subject {
            f.follow = Follow::Camera;
        }
    }
    Some(shot)
}

pub fn save(dir: &Path, clip: &ClipInfo, shot: &Shot) -> io::Result<()> {
    let saved = Saved {
        version: VERSION,
        clip: clip.path.display().to_string(),
        size: clip.size,
        modified: clip.mtime,
        shot: shot.clone(),
    };
    let text = serde_json::to_vec_pretty(&saved)?;
    write_atomic(&dir.join(key(clip) + ".json"), &text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::framing::{Aspect, Curve, Framing};
    use crate::pursuit::Place;
    use crate::session::tests::clip;
    use crate::subject::Subject;
    use glam::Vec3;
    use std::path::PathBuf;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("lec360-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn edited() -> Shot {
        let mut shot = Shot::new(100);
        shot.aspect = Aspect::Tall9x16;
        shot.trim = (10, 80);
        shot.base.yaw = -12.345678;
        shot.fish = true;
        for frame in [20, 60] {
            let framing = Framing {
                yaw: frame as f32,
                follow: Follow::Nothing,
                ..Framing::default()
            };
            shot.set_keyframe(frame, framing);
        }
        shot.keyframes[0].curve = Curve::Swift;
        shot
    }

    #[test]
    fn roundtrip() {
        let (dir, clip) = (dir("aller-retour"), clip(100));
        assert_eq!(load(&dir, &clip), None);
        save(&dir, &clip, &edited()).unwrap();
        assert_eq!(load(&dir, &clip), Some(edited()));
        save(&dir, &clip, &Shot::new(100)).unwrap();
        assert_eq!(load(&dir, &clip), Some(Shot::new(100)));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn changed_file_is_not_matched() {
        let (dir, original) = (dir("change"), clip(100));
        save(&dir, &original, &edited()).unwrap();
        let mut other = original.clone();
        other.size += 1;
        assert_eq!(load(&dir, &other), None, "autre taille");
        let mut other = original.clone();
        other.mtime += 1;
        assert_eq!(load(&dir, &other), None, "autre date");
        let mut other = original.clone();
        other.path = "/videos/b.360".into();
        assert_eq!(load(&dir, &other), None, "autre nom");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_clip_keeps_its_settings_when_moved() {
        let (dir, original) = (dir("range"), clip(100));
        save(&dir, &original, &edited()).unwrap();
        let mut moved = original.clone();
        moved.path = "/ailleurs/tri".into();
        moved.path.push(original.path.file_name().unwrap());
        assert_eq!(load(&dir, &moved), Some(edited()));
        save(&dir, &moved, &Shot::new(100)).unwrap();
        assert_eq!(load(&dir, &original), Some(Shot::new(100)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// La version 1 nommait ces fichiers d'après le dossier du clip.
    #[test]
    fn settings_of_version_1_are_taken_over_once() {
        let (old, clip) = (dir("version-1"), clip(100));
        let new = old.join("v2");
        let text = |shot: &Shot| {
            serde_json::json!({
                "version": 1, "clip": "/avant/a.360", "size": 1, "modified": 1, "shot": shot
            })
            .to_string()
        };
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("a-0123456789abcdef.json"), text(&edited())).unwrap();
        std::fs::write(old.join("abime.json"), "{").unwrap();
        import(&old, &new);
        assert_eq!(load(&new, &clip), Some(edited()));
        assert_eq!(std::fs::read_dir(&new).unwrap().count(), 1);
        std::fs::write(old.join("a-0123456789abcdef.json"), text(&Shot::new(100))).unwrap();
        import(&old, &new);
        assert_eq!(load(&new, &clip), Some(edited()));
        std::fs::remove_dir_all(&old).unwrap();
    }

    #[test]
    fn settings_from_older_versions_still_load() {
        let (dir, clip) = (dir("anciens"), clip(100));
        save(&dir, &clip, &edited()).unwrap();
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&text).unwrap();
        let shot = &mut old["shot"];
        shot.as_object_mut().unwrap().remove("fish").unwrap();
        for k in shot["keyframes"].as_array_mut().unwrap() {
            k.as_object_mut().unwrap().remove("curve").unwrap();
        }
        std::fs::write(file.path(), old.to_string()).unwrap();
        let mut want = edited();
        want.fish = false;
        want.keyframes[0].curve = Curve::Smooth;
        assert_eq!(load(&dir, &clip), Some(want));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn corrupt_json_is_ignored() {
        let (dir, clip) = (dir("abime"), clip(100));
        save(&dir, &clip, &edited()).unwrap();
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        for bad in [
            "",
            "{",
            "null",
            &text[..text.len() / 2],
            &text.replace("\"version\": 1", "\"version\": 2"),
        ] {
            std::fs::write(file.path(), bad).unwrap();
            assert_eq!(load(&dir, &clip), None, "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn trim_is_clamped_to_clip() {
        let (dir, clip) = (dir("bornes"), clip(50));
        let mut shot = edited();
        shot.keyframes.reverse();
        shot.keyframes.push(shot.keyframes[1]);
        shot.keyframes[1].framing.fov = 900.0;
        save(&dir, &clip, &shot).unwrap();
        let loaded = load(&dir, &clip).unwrap();
        assert_eq!(loaded.trim, (10, 49));
        let frames: Vec<_> = loaded.keyframes.iter().map(|k| k.frame).collect();
        assert_eq!(frames, [20], "triés, sans double ni point après la fin");
        assert_eq!(loaded.keyframes[0].framing.fov, 320.0);
        shot.trim = (90, 95);
        save(&dir, &clip, &shot).unwrap();
        assert_eq!(load(&dir, &clip).unwrap().trim, (49, 49));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_subject_comes_back_with_the_clip() {
        let (dir, clip) = (dir("sujet"), clip(100));
        let mut shot = edited();
        shot.base.follow = Follow::Subject;
        shot.subject = Some(Subject::new(40).with(&[(3, Some(Place::point(Vec3::Z))), (4, None)]));
        save(&dir, &clip, &shot).unwrap();
        let loaded = load(&dir, &clip).unwrap();
        assert_eq!(loaded.base.follow, Follow::Subject);
        let path = loaded.subject.unwrap();
        assert!(path.is_seen(9) && !path.is_seen(12));
        assert_eq!(
            path.steps(),
            34,
            "un relevé sur trois images, jusqu'au bout du clip"
        );
        shot.subject = None;
        save(&dir, &clip, &shot).unwrap();
        assert_eq!(load(&dir, &clip).unwrap().base.follow, Follow::Camera);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unwritable_folder_is_reported() {
        assert!(save("/proc/lec360".as_ref(), &clip(10), &edited()).is_err());
    }
}
