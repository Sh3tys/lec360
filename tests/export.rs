//! Export vidéo complet, relu ensuite avec ffmpeg.

mod common;

use common::*;
use lec360::export::{Codec, Event, Job, Problem, start};
use lec360::framing::{Curve, Framing};
use lec360::gl_offscreen::Offscreen;
use lec360::player::Player;
use lec360::render::{Renderer, Source, Target};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn exported(job: Job) -> PathBuf {
    match finish(job) {
        Event::Finished {
            file,
            repaired: false,
        } => file,
        other => panic!("{other:?}"),
    }
}

fn frames(file: &Path) -> Vec<Vec<u8>> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(file)
        .args(["-vf", "scale=flags=accurate_rnd+full_chroma_int"])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo"])
        .args(["-pix_fmt", "rgba", "pipe:1"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let size = (SMALL.0 * SMALL.1 * 4) as usize;
    assert_eq!(out.stdout.len() % size, 0);
    out.stdout.chunks(size).map(<[u8]>::to_vec).collect()
}

/// Numéro peint sur la face avant, tel qu'on le voit dans une vue droite de 100°.
fn number(image: &[u8]) -> u32 {
    let flat = |px: f32| {
        let angle = (px / 1344.0 * 2.0 - 1.0) * 45.0;
        angle.to_radians().tan() / 50_f32.to_radians().tan() * SMALL.0 as f32 / 2.0
    };
    let y = (SMALL.1 as f32 / 2.0 + flat(940.0)) as u32;
    (0..6).fold(0, |n, bit| {
        let x = (SMALL.0 as f32 / 2.0 + flat((472 + bit * 80) as f32)) as u32;
        n | ((image[((y * SMALL.0 + x) * 4) as usize] > 127) as u32) << bit
    })
}

fn numbers(file: &Path) -> Vec<u32> {
    frames(file).iter().map(|f| number(f)).collect()
}

#[test]
fn exports_exact_frame_count() {
    let dir = fresh_dir("exact");
    let file = exported(job(&clip30(), &dir, (5, 24)));
    assert_eq!(numbers(&file), (5..=24).collect::<Vec<_>>());
    assert_eq!(listing(&dir), ["sortie.mp4"]);
    assert_eq!(ffprobe(&file, "v", "stream=r_frame_rate"), "30000/1001");
    assert_eq!(ffprobe(&file, "v", "stream=width,height"), "640,360");
}

#[test]
fn both_tracks_are_in_step() {
    let mut job = job(&clip30(), &fresh_dir("arriere"), (7, 26));
    // La face arrière est filmée tournée d'un quart de tour.
    job.shot.base.yaw = 180.0;
    job.shot.base.roll = -90.0;
    assert_eq!(numbers(&exported(job)), (7..=26).collect::<Vec<_>>());
}

#[test]
fn audio_matches_duration() {
    let file = exported(job(&clip30(), &fresh_dir("son"), (5, 24)));
    let duration = |s| ffprobe(&file, s, "stream=duration").parse::<f64>().unwrap();
    let (video, audio) = (duration("v"), duration("a"));
    assert!((video - 20.0 / FPS).abs() < 0.005, "{video}");
    assert!((video - audio).abs() < 0.05, "{video} / {audio}");
    // Le son commence à l'image 15 du clip, donc 10 images après le début de l'export.
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(&file)
        .args([
            "-map", "0:a", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1",
        ])
        .output()
        .unwrap();
    let samples = out.stdout.as_chunks::<2>().0;
    let loud = |s: &[u8; 2]| i16::from_le_bytes(*s).abs() > 1000;
    let start = samples.iter().position(loud).unwrap() as f64 / 48000.0;
    assert!((start - 10.0 / FPS).abs() < 0.015, "son à {start} s");
}

#[test]
fn clip_without_sound_is_exported() {
    let fake = Fake {
        frames: [12, 12],
        audio: false,
    };
    let clip = fake_360_with(&shared_dir(), "muet12.360", &fake);
    let file = exported(job(&clip, &fresh_dir("muet"), (0, 11)));
    assert_eq!(numbers(&file).len(), 12);
    assert_eq!(ffprobe(&file, "a", "stream=index"), "");
}

#[test]
fn trim_to_last_frame_finishes() {
    let fake = Fake {
        frames: [31, 30],
        audio: true,
    };
    let clip = fake_360_with(&shared_dir(), "inegal30.360", &fake);
    let file = exported(job(&clip, &fresh_dir("fin"), (22, 29)));
    assert_eq!(numbers(&file), (22..=29).collect::<Vec<_>>());
    let one = exported(job(&clip, &fresh_dir("une"), (29, 29)));
    assert_eq!(numbers(&one), [29]);
}

#[test]
fn a_clean_cut_shows_nothing_in_between() {
    let mut job = job(&clip30(), &fresh_dir("coupe"), (5, 24));
    let front = job.shot.base;
    let back = Framing {
        yaw: 180.0,
        roll: -90.0,
        ..front
    };
    job.shot.set_keyframe(5, front);
    job.shot.set_keyframe(15, back);
    job.shot.keyframes[0].curve = Curve::Cut;
    let images = frames(&exported(job));
    // Le numéro n'est lisible que dans ces deux vues.
    let seen: Vec<u32> = images.iter().map(|f| number(f)).collect();
    assert_eq!(seen, (5..=24).collect::<Vec<_>>());
    let change = |i: usize| difference(&images[i], &images[i + 1]).0;
    let cut = (0..19).max_by(|a, b| change(*a).total_cmp(&change(*b)));
    assert_eq!(cut, Some(9), "entre les images 14 et 15");
}

#[test]
fn preview_and_export_match() {
    compare_preview_and_export("apercu", false);
}

#[test]
fn preview_and_export_match_with_the_fish() {
    compare_preview_and_export("apercu-poisson", true);
}

fn compare_preview_and_export(name: &str, fish: bool) {
    let path = clip30();
    let mut job = job(&path, &fresh_dir(name), (4, 20));
    job.shot.fish = fish;
    for (frame, yaw) in [(4, 40.0), (20, 110.0)] {
        let framing = Framing {
            yaw,
            pitch: -8.0,
            ..job.shot.base
        };
        job.shot.set_keyframe(frame, framing);
    }
    job.shot.keyframes[0].curve = Curve::Faster;
    let (clip, shot) = (job.clip.clone(), job.shot.clone());
    let images = frames(&exported(job));

    let _slot = slot();
    let off = Offscreen::new().unwrap();
    let gl = off.gl().clone();
    let mut player = Player::new(gl.clone(), off.get_proc(), || ()).unwrap();
    let mut renderer = Renderer::new(gl.clone(), clip.mode.layout()).unwrap();
    let target = Target::new(gl, SMALL).unwrap();
    player.open(&clip).unwrap();
    for frame in [4, 12, 20] {
        player.seek(frame, true);
        let start = Instant::now();
        let texture = loop {
            if let Some((texture, n)) = player.update()
                && n == frame
            {
                break texture;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "image {frame}");
            std::thread::sleep(Duration::from_millis(2));
        };
        let height = player.image().unwrap().size().1;
        renderer.upload(Source::Rgba { texture, height }, frame);
        target.bind();
        renderer.draw(&shot.view(None, frame, None), SMALL, false);
        let (preview, export) = (target.read_rgba(), &images[frame as usize - 4]);
        let (mean, _) = difference(&preview, export);
        let s = ssim(&preview, export, SMALL);
        assert!(s >= 0.95 && mean < 2.0, "image {frame} : {s}, écart {mean}");
    }
}

#[test]
fn unreadable_frames_do_not_void_the_export() {
    let clip = fake_360(&shared_dir(), "clip90.360", 90);
    // Piste, images abîmées, puis celles que l'erreur peut atteindre : jusqu'à l'image clé suivante.
    for (name, tracks, bad, reach) in [
        ("milieu", &[0, 1][..], 40..41, 36..61),
        ("debut", &[0][..], 0..1, 0..31),
        ("fin", &[0, 1][..], 89..90, 84..90),
    ] {
        let clip = damaged(&clip, name, tracks, bad);
        let end = finish(job(&clip, &fresh_dir(name), (0, 89)));
        let Event::Finished {
            file,
            repaired: true,
        } = end
        else {
            panic!("{name} : {end:?}");
        };
        let seen = numbers(&file);
        assert_eq!(seen.len(), 90, "{name}");
        for (i, n) in seen.iter().enumerate().filter(|(i, _)| !reach.contains(i)) {
            assert_eq!(*n, i as u32 % 64, "{name}, image {i}");
        }
    }
}

#[test]
fn source_lost_halfway_fails() {
    let clip = fake_360(&shared_dir(), "clip90.360", 90);
    let clip = damaged(&clip, "perdu", &[0, 1], 15..90);
    let dir = fresh_dir("perdu");
    let end = finish(job(&clip, &dir, (0, 89)));
    assert!(matches!(end, Event::Failed(Problem::Source(_))), "{end:?}");
    assert!(listing(&dir).is_empty());
}

#[test]
fn cancel_removes_part() {
    let dir = fresh_dir("annule");
    let clip = fake_360(&shared_dir(), "clip90.360", 90);
    let export = start(job(&clip, &dir, (0, 89)));
    let first = export.events.recv_timeout(Duration::from_secs(60));
    assert!(matches!(first, Ok(Event::Progress { .. })), "{first:?}");
    assert_eq!(listing(&dir), ["sortie.mp4.part"]);
    export.cancel();
    let end = loop {
        match export.events.recv_timeout(Duration::from_secs(10)) {
            Ok(Event::Progress { .. }) => {}
            end => break end.unwrap(),
        }
    };
    assert!(matches!(end, Event::Cancelled), "{end:?}");
    assert!(listing(&dir).is_empty());
}

#[test]
fn dropping_the_export_removes_part() {
    let dir = fresh_dir("ferme");
    let clip = fake_360(&shared_dir(), "clip90.360", 90);
    let export = start(job(&clip, &dir, (0, 89)));
    export.events.recv_timeout(Duration::from_secs(60)).unwrap();
    let asked = Instant::now();
    drop(export);
    // Au bout de 2 s, la fermeture n'attend plus : sans carte graphique, cela peut arriver.
    assert!(listing(&dir).is_empty() || asked.elapsed() >= Duration::from_secs(2));
}

#[test]
fn readonly_dir_fails_cleanly() {
    for dir in ["/proc", "/nulle/part"] {
        let end = finish(job(&clip30(), dir.as_ref(), (0, 9)));
        assert!(
            matches!(end, Event::Failed(Problem::Folder(_))),
            "{dir} : {end:?}"
        );
    }
}

#[test]
fn missing_source_fails_cleanly() {
    let dir = fresh_dir("disparu");
    let copy = dir.join("carte.360");
    std::fs::copy(clip30(), &copy).unwrap();
    let job = job(&copy, &dir, (0, 9));
    std::fs::remove_file(&copy).unwrap();
    let end = finish(job);
    assert!(matches!(end, Event::Failed(Problem::Source(_))), "{end:?}");
    assert!(listing(&dir).is_empty());
}

#[test]
fn existing_export_is_kept() {
    let dir = fresh_dir("existe");
    std::fs::write(dir.join("sortie.mp4"), "à garder").unwrap();
    let file = exported(job(&clip30(), &dir, (0, 2)));
    assert_eq!(file, dir.join("sortie_2.mp4"));
    let kept = std::fs::read_to_string(dir.join("sortie.mp4")).unwrap();
    assert_eq!(kept, "à garder");
}

#[test]
fn path_with_quotes_and_spaces() {
    let dir = fresh_dir("noms").join("l'été \"2026\" – 100 % vélo; $HOME");
    std::fs::create_dir(&dir).unwrap();
    let clip = dir.join("-mon clip [1], d'essai.360");
    std::fs::copy(clip30(), &clip).unwrap();
    let mut job = job(&clip, &dir, (3, 8));
    job.name = "-la 'descente' %03d".into();
    let file = exported(job);
    assert_eq!(file.file_name().unwrap(), "-la 'descente' %03d.mp4");
    assert_eq!(numbers(&file), (3..=8).collect::<Vec<_>>());
}

#[test]
fn h265_is_exported_too() {
    let mut job = job(&clip30(), &fresh_dir("h265"), (10, 19));
    job.codec = Codec::H265;
    let file = exported(job);
    assert_eq!(numbers(&file), (10..=19).collect::<Vec<_>>());
    // « hvc1 » : sans ça, les appareils Apple refusent le fichier.
    let codec = ffprobe(&file, "v", "stream=codec_name,codec_tag_string");
    assert_eq!(codec, "hevc,hvc1");
}

/// Repère posé avec la caméra : ffmpeg le recopiait de travers, en dehors de l'extrait.
#[test]
fn camera_marks_are_not_copied() {
    let dir = fresh_dir("repere");
    let clip = dir.join("clip.360");
    add_mark(&clip30(), &clip, 800);
    assert_eq!(ffprobe(&clip, "v", "chapter=start_time"), "0.800000");
    let file = exported(job(&clip, &dir, (0, 9)));
    assert_eq!(ffprobe(&file, "v", "chapter=start_time"), "");
}
