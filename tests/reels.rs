//! Contrôles sur de vrais clips, lancés à la main (lecture seule) :
//! `LEC360_CLIPS=/dossier/des/clips cargo test --test reels -- --ignored --nocapture`

use lec360::export::{self, Codec, Event, Job, Quality};
use lec360::framing::{Aspect, Shot, View};
use lec360::gl_offscreen::Offscreen;
use lec360::gpmf;
use lec360::orientation::Track;
use lec360::player::Player;
use lec360::probe::{ClipInfo, probe};
use lec360::render::{Renderer, Source, Target};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn clips() -> Vec<ClipInfo> {
    let dir =
        std::env::var("LEC360_CLIPS").expect("LEC360_CLIPS doit désigner un dossier de clips");
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "360"))
        .collect();
    paths.sort();
    paths.iter().map(|p| probe(p).unwrap()).collect()
}

#[test]
#[ignore]
fn real_clips_are_recognised() {
    let clips = clips();
    assert!(!clips.is_empty());
    for c in &clips {
        println!(
            "{} {:?} {} images, pistes {:?}, son {:?}, données {:?}",
            c.path.file_name().unwrap().display(),
            c.mode,
            c.frames,
            c.video_streams,
            c.audio_stream,
            c.gpmf_stream
        );
        assert_eq!(c.video_streams, [0, 5]);
        assert_eq!((c.audio_stream, c.gpmf_stream), (Some(1), Some(3)));
    }
}

#[test]
#[ignore]
fn one_orientation_per_frame() {
    for c in clips() {
        let raw = gpmf::load(&c).unwrap().unwrap();
        let extra = raw.cori.len() as i64 - c.frames as i64;
        println!("{} : {extra} valeurs en trop", c.path.display());
        assert!((0..=3).contains(&extra));
        assert_eq!(raw.cori.len(), raw.grav.len());
        for q in &raw.cori {
            assert!((q.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 0.01);
        }
    }
}

#[test]
#[ignore]
fn playback_keeps_up() {
    let clip = clips().into_iter().max_by_key(|c| c.frames).unwrap();
    let off = Offscreen::new().unwrap();
    let gl = off.gl().clone();
    let card = unsafe { glow::HasContext::get_parameter_string(&*gl, glow::RENDERER) };
    let mut player = Player::new(gl.clone(), off.get_proc(), || ()).unwrap();
    let mut renderer = Renderer::new(gl.clone(), clip.mode.layout()).unwrap();
    let screen = Target::new(gl.clone(), (2560, 1600)).unwrap();
    let view = View {
        cam_from_view: glam::Quat::IDENTITY,
        fov: 100.0,
        fish: 0.0,
    };
    let mut show = |player: &mut Player| {
        let start = Instant::now();
        let (texture, n) = player.update()?;
        let got = start.elapsed();
        let height = player.image().unwrap().size().1;
        renderer.upload(Source::Rgba { texture, height }, n);
        screen.bind();
        renderer.draw(&view, (2560, 1600), true);
        screen.read_into(0, (1, 1), &mut [0; 4]); // attend la fin du dessin
        Some((
            n,
            got.as_secs_f64() * 1e3,
            start.elapsed().as_secs_f64() * 1e3,
        ))
    };
    player.set_muted(true);
    player.open(&clip).unwrap();
    player.set_paused(false);
    let start = Instant::now();
    let mut shown = Vec::new();
    while start.elapsed() < Duration::from_secs(10) {
        match show(&mut player) {
            Some(s) => shown.push(s),
            None => std::thread::sleep(Duration::from_micros(500)),
        }
    }
    let missing: u32 = shown
        .windows(2)
        .map(|w| (w[1].0 - w[0].0).saturating_sub(1))
        .sum();
    let percentile = |k: fn(&(u32, f64, f64)) -> f64, p: f64| {
        let mut v: Vec<f64> = shown.iter().skip(30).map(k).collect();
        v.sort_by(f64::total_cmp);
        v[((v.len() - 1) as f64 * p) as usize]
    };
    println!(
        "{card} : {} images de {} à {}, {missing} perdues ; mpv {:.1} ms (99 % : {:.1}), total {:.1} ms (99 % : {:.1}, max {:.1})",
        shown.len(),
        shown[0].0,
        shown.last().unwrap().0,
        percentile(|s| s.1, 0.5),
        percentile(|s| s.1, 0.99),
        percentile(|s| s.2, 0.5),
        percentile(|s| s.2, 0.99),
        percentile(|s| s.2, 1.0),
    );
    player.set_paused(true);
    let mut delays = Vec::new();
    for (frame, exact) in [
        (100, true),
        (1229, true),
        (3000, false),
        (2047, true),
        (2046, true),
        (500, false),
    ] {
        let start = Instant::now();
        player.seek(frame, exact);
        loop {
            match show(&mut player) {
                Some((n, ..)) if n == frame || !exact && n <= frame && frame - n < 31 => break,
                _ => std::thread::sleep(Duration::from_micros(500)),
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{frame}");
        }
        delays.push(format!(
            "{frame}{} {:.0} ms",
            if exact { "" } else { " (approché)" },
            start.elapsed().as_secs_f64() * 1e3
        ));
    }
    println!("sauts : {}", delays.join(", "));
}

/// Vitesse d'export, 10 s de vidéo par essai. Les fichiers restent dans `essais/export`.
#[test]
#[ignore]
fn export_speed() {
    let clips = clips();
    let clip = &clips[0];
    let raw = gpmf::load(clip).unwrap();
    let track = raw.and_then(|r| Track::build(&r, clip.frames, clip.rate()));
    let track = track.map(Arc::new);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("essais/export");
    std::fs::create_dir_all(&dir).unwrap();
    let start = clip.frames / 3;
    for (name, short_side, aspect, codec) in [
        ("1080p", 1080, Aspect::Wide16x9, Codec::H264),
        ("1080p-vertical", 1080, Aspect::Tall9x16, Codec::H264),
        ("1080p-h265", 1080, Aspect::Wide16x9, Codec::H265),
        ("4k", 2160, Aspect::Wide16x9, Codec::H264),
        ("4k-h265", 2160, Aspect::Wide16x9, Codec::H265),
    ] {
        let mut shot = Shot::new(clip.frames);
        shot.trim = (start, start + 299);
        shot.aspect = aspect;
        let began = Instant::now();
        let export = export::start(Job {
            clip: clip.clone(),
            shot,
            track: track.clone(),
            short_side,
            codec,
            quality: Quality::Standard,
            dir: dir.clone(),
            name: name.into(),
        });
        let (mut first, mut last) = (None, began);
        let file = loop {
            match export.events.recv().unwrap() {
                Event::Progress { .. } => {
                    last = Instant::now();
                    first.get_or_insert(last);
                }
                Event::Finished { file, .. } => break file,
                other => panic!("{other:?}"),
            }
        };
        let steady = 299.0 / (last - first.unwrap()).as_secs_f64();
        println!(
            "{name} : {steady:.0} images/s, démarrage {:.1} s, total {:.1} s, {:.1} Mo",
            (first.unwrap() - began).as_secs_f64(),
            began.elapsed().as_secs_f64(),
            std::fs::metadata(file).unwrap().len() as f64 / 1e6
        );
    }
}
