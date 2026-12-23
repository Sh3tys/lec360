//! Arrêter un export quand ffmpeg ne répond plus. À part des autres : ce test change le `PATH`.

mod common;

use common::*;
use lec360::export::{Event, start};
use lec360::gl_offscreen::Offscreen;
use std::time::{Duration, Instant};

/// Faux ffmpeg : se bloque à l'étape écrite dans `etape`, et passe la main au vrai pour le reste.
const STUCK: &str = r#"#!/bin/sh
here=${0%/*}
PATH=${PATH#*:}
case "$(cat "$here/etape") $*" in
    essai*" -f null -" | decodage*vstack*) touch "$here/bloque"; exec sleep 9 ;;
    fin*pipe:0*) ffmpeg "$@"; touch "$here/bloque"; exec sleep 9 ;;
    tenace*vstack*) touch "$here/bloque"; sleep 9; exit ;;
esac
exec ffmpeg "$@"
"#;

#[test]
fn export_stops_at_once_even_when_ffmpeg_hangs() {
    let clip = clip30();
    let tools = fake_ffmpeg("outils-bloques", STUCK);
    // Sans carte graphique, le premier chargement d'OpenGL prend parfois des secondes.
    drop(Offscreen::new());

    let stuck_at = |step: &str| {
        let _ = std::fs::remove_file(tools.join("bloque"));
        std::fs::write(tools.join("etape"), step).unwrap();
        let dir = fresh_dir(step);
        let export = start(job(&clip, &dir, (0, 29)));
        let begin = Instant::now();
        while !tools.join("bloque").exists() {
            assert!(begin.elapsed() < Duration::from_secs(20), "{step}");
            std::thread::sleep(Duration::from_millis(5));
        }
        (export, dir)
    };
    for step in ["essai", "decodage", "fin"] {
        let (export, dir) = stuck_at(step);
        let asked = Instant::now();
        export.cancel();
        let end = last_event(&export);
        assert!(matches!(end, Event::Cancelled), "{step} : {end:?}");
        assert!(asked.elapsed() < Duration::from_secs(3), "{step}, annulé");
        assert!(listing(&dir).is_empty(), "{step}, annulé");

        let (export, dir) = stuck_at(step);
        let asked = Instant::now();
        drop(export);
        // Au bout de 2 s, la fermeture n'attend plus.
        let limit = Duration::from_millis(1900);
        assert!(asked.elapsed() < limit, "{step}, quitté");
        assert!(listing(&dir).is_empty(), "{step}, quitté");
    }
    // Un programme impossible à arrêter ne retient pas la fermeture, et ne laisse rien derrière lui.
    let (export, dir) = stuck_at("tenace");
    let asked = Instant::now();
    drop(export);
    assert!(asked.elapsed() < Duration::from_secs(4), "tenace");
    assert!(listing(&dir).is_empty(), "tenace");
}
