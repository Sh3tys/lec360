//! Miniatures de la barre de temps.

mod common;

use common::*;
use image::imageops::{crop_imm, rotate180};
use lec360::gpmf;
use lec360::orientation::Track;
use lec360::probe::probe;
use lec360::thumbs::{COUNT, SIZE, strip};

#[test]
fn thumbnails_are_upright_and_cached() {
    let cache = fresh_dir("miniatures");
    let plain = probe(&clip30()).unwrap();
    let straight = strip(&cache, &plain, None, || true).unwrap();
    assert_eq!(straight.dimensions(), (SIZE.0 * COUNT, SIZE.1));

    // Filmé tête en bas, avec les données d'orientation : les miniatures sont redressées.
    let over = probe(&upside_down30()).unwrap();
    let raw = gpmf::load(&over).unwrap().unwrap();
    let track = Track::build(&raw, over.frames, over.rate()).unwrap();
    let righted = strip(&cache, &over, Some(&track), || true).unwrap();
    for i in 0..COUNT {
        let cell = |s| crop_imm(s, i * SIZE.0, 0, SIZE.0, SIZE.1).to_image();
        let (mean, _) = difference(&rotate180(&cell(&straight)), &cell(&righted));
        assert!(mean < 3.0, "miniature {i} : écart {mean}");
    }

    // La seconde fois, rien n'est décodé : le clip peut même avoir disparu.
    let mut gone = plain.clone();
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 2);
    let again = strip(&cache, &gone, None, || false).unwrap();
    assert!(difference(&straight, &again).0 < 3.0);
    gone.mtime += 1;
    assert!(strip(&cache, &gone, None, || false).is_none(), "abandonné");
}

#[test]
fn unreadable_clip_gives_no_thumbnails() {
    let mut clip = probe(&clip30()).unwrap();
    clip.path = "/nulle/part.360".into();
    assert!(strip(&fresh_dir("sans"), &clip, None, || true).is_none());
}
