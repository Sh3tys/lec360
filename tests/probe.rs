mod common;

use common::*;
use lec360::layout::Mode;
use lec360::probe::{ClipError, probe, tool};

#[test]
fn probe_reads_fake_clip() {
    let path = clip30();
    let clip = probe(&path).unwrap();
    assert_eq!(clip.mode, Mode::Max5k6);
    assert_eq!(clip.fps, (30000, 1001));
    assert_eq!(clip.frames, 30);
    assert_eq!(
        clip.video_streams,
        [0, 2],
        "le son est entre les deux pistes vidéo"
    );
    assert_eq!(clip.audio_stream, Some(1));
    assert_eq!(clip.gpmf_stream, None);
    assert_eq!(clip.size, std::fs::metadata(&path).unwrap().len());
    assert!(clip.mtime > 1_600_000_000);
}

#[test]
fn frames_is_the_shortest_track() {
    let fake = Fake {
        frames: [12, 10],
        audio: false,
    };
    let clip = probe(&fake_360_with(&shared_dir(), "inegal.360", &fake)).unwrap();
    assert_eq!(clip.frames, 10);
    assert_eq!(clip.audio_stream, None);
}

#[test]
fn probe_accepts_spaces_and_accents() {
    let dir = fresh_dir("accents");
    let path = dir.join("L'été à vélo.360");
    std::fs::copy(clip30(), &path).unwrap();
    assert_eq!(probe(&path).unwrap().frames, 30);
}

#[test]
fn truncated_file_is_incomplete() {
    let dir = fresh_dir("coupe");
    let bytes = std::fs::read(clip30()).unwrap();
    let path = dir.join("coupe.360");
    std::fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();
    assert!(matches!(probe(&path), Err(ClipError::Incomplete)));
}

#[test]
fn plain_mp4_is_not_360() {
    let dir = fresh_dir("mp4");
    let path = dir.join("plat.mp4");
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "color=red:s=640x480:d=0.2",
        path.to_str().unwrap(),
    ]);
    assert!(matches!(probe(&path), Err(ClipError::NotThreeSixty)));
}

#[test]
fn text_file_is_not_360() {
    let path = fresh_dir("texte").join("notes.360");
    std::fs::write(&path, "bonjour, ceci n'est pas une vidéo").unwrap();
    assert!(matches!(probe(&path), Err(ClipError::NotThreeSixty)));
}

#[test]
fn unknown_size_is_reported() {
    let dir = fresh_dir("taille");
    let path = dir.join("petit.360");
    let src = "color=red:s=640x480:d=0.2";
    ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        src,
        "-f",
        "lavfi",
        "-i",
        src,
        "-map",
        "0",
        "-map",
        "1",
        "-f",
        "mp4",
        path.to_str().unwrap(),
    ]);
    assert!(matches!(
        probe(&path),
        Err(ClipError::UnsupportedMode { w: 640, h: 480 })
    ));
}

#[test]
fn missing_file() {
    assert!(matches!(
        probe("/nulle/part.360".as_ref()),
        Err(ClipError::NotFound)
    ));
}

#[test]
fn a_tool_delivered_with_lec360_goes_first() {
    let name = "outil-livre-avec-lec360";
    let ours = std::env::current_exe().unwrap().with_file_name(name);
    std::fs::write(&ours, "").unwrap();
    let found = tool(name).get_program().to_owned();
    std::fs::remove_file(&ours).unwrap();
    assert_eq!(found, ours);
    assert_eq!(tool(name).get_program(), name);
}
