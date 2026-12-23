mod common;

use common::*;
use lec360::gl_offscreen::Offscreen;
use lec360::player::Player;
use lec360::probe::probe;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

struct Bench {
    player: Player,
    _off: Offscreen,
    _slot: Slot,
}

impl Bench {
    fn open(clip: &Path) -> Bench {
        let slot = slot();
        let off = Offscreen::new().unwrap();
        let mut player = Player::new(off.gl().clone(), off.get_proc(), || ()).unwrap();
        player.set_muted(true);
        player.open(&probe(clip).unwrap()).unwrap();
        Bench {
            player,
            _off: off,
            _slot: slot,
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Player, &[u32]) -> bool) -> Vec<u32> {
        let start = Instant::now();
        let mut seen = Vec::new();
        while !done(&self.player, &seen) {
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "{what} : vu {seen:?}"
            );
            match self.player.update() {
                Some((_, n)) => {
                    let image = self.player.image().unwrap().read_rgba();
                    assert_eq!(
                        burnt_numbers(&image, W),
                        [n; 2],
                        "numéro annoncé et images peintes"
                    );
                    seen.push(n);
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
        seen
    }

    fn reach(&mut self, frame: u32) -> Vec<u32> {
        self.until(&format!("image {frame}"), |_, seen| {
            seen.last() == Some(&frame)
        })
    }
}

#[test]
fn frame_number_is_exact() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.reach(0);
    for frame in [7, 29, 12, 0] {
        b.player.seek(frame, true);
        b.reach(frame);
    }
    for frame in 1..=4 {
        b.player.step(1);
        b.reach(frame);
    }
    b.player.step(-1);
    b.reach(3);
    b.player.step(10);
    b.reach(13);
}

#[test]
fn quick_steps_add_up() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.reach(0);
    for _ in 0..5 {
        b.player.step(1);
    }
    b.reach(5);
    b.player.step(-1);
    b.player.step(-1);
    b.reach(3);
}

#[test]
fn steps_stop_at_both_ends() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.reach(0);
    b.player.step(-1);
    b.player.step(100);
    b.reach(29);
    b.player.step(1);
    b.player.step(-1);
    b.reach(28);
}

#[test]
fn end_of_clip_pauses_then_play_restarts() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(false);
    // mpv peut annoncer la fin juste avant de donner la dernière image.
    let seen = b.until("fin du clip", |p, seen| {
        p.paused() && seen.last() == Some(&29)
    });
    assert!(seen.is_sorted(), "{seen:?}");
    b.player.set_paused(false);
    let again = b.until("nouvelle lecture", |_, seen| {
        seen.last().is_some_and(|n| *n < 10)
    });
    assert!(!b.player.paused(), "{again:?}");
}

/// La dernière image peut se perdre quand la fenêtre est occupée à ce moment-là.
#[test]
fn a_missing_last_image_is_asked_again_but_not_forever() {
    let mut clip = probe(&clip30()).unwrap();
    clip.frames += 1;
    let mut b = Bench::open(&clip30());
    b.player.open(&clip).unwrap();
    b.player.set_paused(false);
    b.until("fin du clip", |p, _| p.ended());
    let again = b.until("abandon", |p, _| !p.waiting());
    assert!(again.len() > 4 && again.last() == Some(&29), "{again:?}");
}

#[test]
fn next_clip_replaces_the_first() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.player.seek(20, true);
    b.reach(0);
    let other = fake_360(&shared_dir(), "clip12.360", 12);
    b.player.open(&probe(&other).unwrap()).unwrap();
    // Aucune image de l'ancien clip ne doit être annoncée comme venant du nouveau.
    let seen = b.until("premier numéro", |_, seen| !seen.is_empty());
    assert_eq!(seen, [0]);
    b.player.step(100);
    b.reach(11);
}

#[test]
fn vanished_clip_is_reported() {
    let dir = fresh_dir("disparu");
    let path = dir.join("a.360");
    std::fs::copy(clip30(), &path).unwrap();
    let clip = probe(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let mut b = Bench::open(&clip30());
    b.player.open(&clip).unwrap();
    let start = Instant::now();
    while b.player.take_error().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10));
        b.player.update();
    }
}

/// Pendant qu'une image arrive, l'interface consulte le lecteur et lui parle à chaque affichage.
/// Un appel bloquant ferait attendre mpv, qui jetterait l'image : elle n'apparaîtrait jamais.
#[test]
fn image_arrives_while_the_interface_talks_to_the_player() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.reach(0);
    for frame in [22, 5, 28] {
        b.player.seek(frame, false);
        b.player.seek(frame, true);
        let start = Instant::now();
        let mut shown = None;
        while shown != Some(frame) {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "image {frame} perdue, reste {shown:?}"
            );
            b.player.dropped();
            b.player.set_muted(true);
            shown = b.player.update().map(|(_, n)| n).or(shown);
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

#[test]
fn jump_asked_while_the_clip_opens_is_honoured() {
    let mut b = Bench::open(&clip30());
    let clip = probe(&clip30()).unwrap();
    for order in 0..3 {
        b.player.open(&clip).unwrap();
        match order {
            0 => b.player.seek(17, true),
            1 => b.player.step(1),
            _ => (0..4).for_each(|_| b.player.step(1)),
        }
        b.reach([17, 1, 4][order]);
    }
}

/// mpv jette une image que la fenêtre, occupée ou cachée, n'a pas dessinée en 200 ms, et ne
/// l'annonce plus. Elle doit quand même finir par s'afficher.
#[test]
fn image_missed_while_the_window_was_busy_comes_back() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    std::thread::sleep(Duration::from_millis(1500));
    b.reach(0);
    b.player.seek(17, true);
    std::thread::sleep(Duration::from_millis(1500));
    b.reach(17);
    b.player.set_paused(false);
    std::thread::sleep(Duration::from_millis(1500));
    b.reach(29);
}

/// Fonction de rappel lente à libérer, qui note si on l'appelle pendant ou après sa libération.
struct Guard {
    alive: Arc<AtomicBool>,
    late: Arc<AtomicBool>,
}

impl Guard {
    fn call(&self) {
        if !self.alive.load(Ordering::SeqCst) {
            self.late.store(true, Ordering::SeqCst);
        }
    }
}

impl Clone for Guard {
    fn clone(&self) -> Guard {
        Guard {
            alive: Arc::new(AtomicBool::new(true)),
            late: self.late.clone(),
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::SeqCst);
        // Plus que les 200 ms pendant lesquelles mpv attend que son image soit dessinée.
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn closing_while_playing_is_safe() {
    let clip = probe(&clip30()).unwrap();
    let off = Offscreen::new().unwrap();
    let late = Arc::new(AtomicBool::new(false));
    let guard = Guard {
        alive: Arc::new(AtomicBool::new(true)),
        late: late.clone(),
    };
    let mut player = Player::new(off.gl().clone(), off.get_proc(), move || guard.call()).unwrap();
    player.set_muted(true);
    player.open(&clip).unwrap();
    player.set_paused(false);
    while player.update().is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(player);
    assert!(!late.load(Ordering::SeqCst));
}

#[test]
fn colours_match_the_exported_ones() {
    let mut b = Bench::open(&clip30());
    b.player.set_paused(true);
    b.reach(0);
    let shown = b.player.image().unwrap().read_rgba();
    for (cell, want) in FACE_RGB.iter().enumerate() {
        let (x, y) = (700 + 1376 * (cell % 3), 1344 * (cell / 3) + 600);
        let i = (y * W + x) * 4;
        for k in 0..3 {
            assert!(
                shown[i + k].abs_diff(want[k]) <= 3,
                "face {cell} : {:?}",
                &shown[i..i + 3]
            );
        }
    }
}

#[test]
fn mpv_errors_are_readable() {
    let mut b = Bench::open(&clip30());
    let mut clip = probe(&clip30()).unwrap();
    clip.path = fresh_dir("illisible").join("texte.360");
    std::fs::write(&clip.path, "ceci n'est pas une vidéo").unwrap();
    b.player.open(&clip).unwrap();
    let start = Instant::now();
    let message = loop {
        b.player.update();
        if let Some(message) = b.player.take_error() {
            break message;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "aucune erreur");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(message.contains("format"), "{message}");
}
