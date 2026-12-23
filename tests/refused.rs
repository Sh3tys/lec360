//! Une carte graphique qui accepte l'essai, puis refuse la vidéo. À part des autres : ce test change
//! le `PATH`.

mod common;

use common::*;
use lec360::export::Event;

/// Faux ffmpeg : la carte graphique est déjà prise par d'autres vidéos.
const BUSY: &str = r#"#!/bin/sh
PATH=${PATH#*:}
case "$*" in
    *pipe:0*_nvenc*|*pipe:0*_vaapi*|*pipe:0*_videotoolbox*)
        echo "OpenEncodeSessionEx failed: incompatible client key (21)" >&2; exit 1 ;;
    *_nvenc*|*_vaapi*|*_videotoolbox*) exit 0 ;;
esac
exec ffmpeg "$@"
"#;

#[test]
fn the_next_encoder_takes_over() {
    fake_ffmpeg("carte-prise", BUSY);
    let dir = fresh_dir("carte-prise-sortie");
    let end = finish(job(&clip30(), &dir, (0, 29)));
    let Event::Finished { file, .. } = end else {
        panic!("{end:?}");
    };
    assert_eq!(ffprobe(&file, "v:0", "stream=nb_frames"), "30");
    let encoder = ffprobe(&file, "v:0", "stream_tags=encoder");
    assert!(encoder.contains("libx264"), "{encoder}");
    assert_eq!(listing(&dir).len(), 1);
}
