//! Parcours réels dans la fenêtre, pilotée par de faux événements.

mod common;

use common::window::Window;
use common::*;
use eframe::egui::{
    Event, Key, Modifiers, Pos2, Rect, UserAttentionType, ViewportCommand, pos2, vec2,
};
use lec360::framing::{Aspect, Curve, Follow};
use lec360::shortcuts::{Keys, Shortcut};
use lec360::ui::SMALLEST;
use std::time::{Duration, Instant};

const SIZE: (u32, u32) = (1280, 860);

fn key_down(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn open(clip: &std::path::Path) -> Window {
    Window::open(SIZE, 1.0, clip)
}

/// Clip de 3 s : assez long pour agir pendant la lecture, même sur un PC chargé.
fn clip90() -> std::path::PathBuf {
    fake_360(&shared_dir(), "clip90.360", 90)
}

fn picture() -> Pos2 {
    pos2(640.0, 380.0)
}

fn band(w: &Window) -> Rect {
    w.rect("Barre de temps", "Timeline")
}

fn at_frame(w: &Window, frame: u32) -> Pos2 {
    let (r, last) = (band(w), w.session().clip.frames - 1);
    pos2(
        r.left() + r.width() * frame as f32 / last as f32,
        r.top() + 4.0,
    )
}

#[test]
fn clip_opens_and_plays() {
    let mut w = open(&long_clip());
    assert!(!w.app.player().paused());
    w.until("lecture", |w| w.session().frame > 5);
    w.key(Key::Space);
    assert!(w.app.player().paused());
    assert!(
        w.commands
            .iter()
            .any(|c| format!("{c:?}").contains("long30.360")),
        "titre"
    );
}

/// Nom venu d'un ancien Windows ou d'une archive mal décompressée, un panneau étant affiché. Un Mac
/// refuse de tels noms.
#[cfg(target_os = "linux")]
#[test]
fn clip_whose_name_is_not_utf8_opens_with_a_panel_shown() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let odd = fresh_dir("octets").join(OsStr::from_bytes(b"\xe9t\xe9.360"));
    std::fs::copy(clip30(), &odd).unwrap();
    let mut w = open(&clip30());
    w.key(Key::S);
    let ctx = w.ctx.clone();
    w.app.open(&ctx, &odd);
    w.until("clip au nom étrange", |w| {
        w.app.is_ready() && w.session().clip.path == odd
    });
    assert_eq!(w.app.notice_text(), None);
}

#[test]
fn buttons_without_motion_data_are_greyed() {
    let mut w = open(&clip30());
    w.frame();
    for (fr, en) in [
        ("Horizon", "Horizon"),
        ("Stabiliser", "Stabilise"),
        ("Suivre", "Follow"),
    ] {
        assert!(!w.find(fr, en).unwrap().2, "{fr} devrait être grisé");
    }
}

#[test]
fn upside_down_camera_is_righted() {
    let mut w = open(&upside_down30());
    w.pause_at(15);
    let up = |w: &Window| (w.session().view().cam_from_view * glam::Vec3::Y).y;
    assert!(up(&w) < -0.99, "l'image doit être retournée");
    w.click("Horizon", "Horizon");
    assert!(up(&w) > 0.99, "sans horizon, telle que filmée");
}

#[test]
fn rotating_the_view_turns_follow_off() {
    let mut w = open(&upside_down30());
    w.pause_at(10);
    assert_eq!(w.session().framing().follow, Follow::Camera);
    w.drag(picture(), picture() + vec2(200.0, 60.0));
    let f = w.session().framing();
    assert_eq!(f.follow, Follow::Nothing);
    assert!(f.yaw < -10.0 && f.pitch > 2.0, "{f:?}");
    w.click("Suivre", "Follow");
    assert_eq!(w.session().framing().follow, Follow::Camera);
    w.key_with(Key::Z, Modifiers::COMMAND);
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert!(
        w.session().framing().yaw.abs() < 1.0,
        "un glisser = une étape"
    );
}

#[test]
fn the_grabbed_point_stays_under_the_pointer() {
    let mut w = open(&clip30());
    w.pause_at(0);
    // Un cran de zoom arrière pour voir le carré blanc de la face avant.
    w.wheel(picture(), -3.0);
    let find = |w: &Window| {
        let image = w.image();
        let (mut sum, mut n) = (vec2(0.0, 0.0), 0.0);
        for y in 80..700 {
            for x in 150..600 {
                let i = (y * SIZE.0 as usize + x) * 4;
                if image[i..i + 3].iter().all(|c| *c > 225) {
                    sum += vec2(x as f32, y as f32);
                    n += 1.0;
                }
            }
        }
        assert!(n > 200.0, "carré blanc introuvable");
        pos2(sum.x / n, sum.y / n)
    };
    let before = find(&w);
    w.drag(picture(), picture() + vec2(40.0, 25.0));
    let moved = find(&w) - before;
    assert!(
        (moved - vec2(40.0, 25.0)).length() < 14.0,
        "déplacé de {moved:?}"
    );
}

#[test]
fn wheel_zooms_and_double_click_recentres() {
    let mut w = open(&clip30());
    w.pause_at(3);
    w.wheel(picture(), 4.0);
    let fov = w.session().framing().fov;
    assert!((fov - nearer(1.1_f32.powi(4))).abs() < 0.5, "{fov}");
    w.drag(picture(), picture() + vec2(100.0, 0.0));
    for _ in 0..2 {
        w.press(picture(), true);
        w.press(picture(), false);
    }
    w.frame();
    assert_eq!(w.session().framing(), Default::default());
}

fn nearer(times: f32) -> f32 {
    4.0 * (25_f32.to_radians().tan() / times).atan().to_degrees()
}

#[test]
fn zooming_out_ends_with_the_little_planet() {
    let mut w = open(&clip30());
    w.pause_at(3);
    w.wheel(picture(), -40.0);
    let fov = w.session().framing().fov;
    assert!((fov - 320.0).abs() < 0.01, "{fov}");
    w.drag(picture(), picture() + vec2(0.0, -100.0));
    let pitch = w.session().framing().pitch;
    assert!((-45.0..-15.0).contains(&pitch), "{pitch}");
    w.drag(picture(), picture() + vec2(0.0, -300.0));
    assert_eq!(w.session().framing().pitch, -90.0, "vue du dessus");
    w.key(Key::H);
    w.frames(3);
    let (fr, en) = (
        "Dézoomer à fond, puis tirer l'image vers le haut",
        "Zoom all the way out, then drag the picture up",
    );
    assert!(w.find(fr, en).is_some(), "l'aide donne ce geste");
}

#[test]
fn a_pinch_zooms_and_is_undone_at_once() {
    let mut w = open(&clip30());
    w.pause_at(3);
    w.move_to(picture());
    // Les doigts s'écartent deux fois, avec une hésitation au milieu de chaque geste. Une seule image :
    // deux dépasseraient déjà la fin du geste sur un ordinateur très lent.
    for _ in 0..2 {
        for factor in [1.1, 1.0, 1.1] {
            w.events.push(eframe::egui::Event::Zoom(factor));
            w.frame();
        }
        std::thread::sleep(Duration::from_millis(450));
        w.frames(2);
    }
    let fov = |w: &Window| w.session().framing().fov;
    assert!((fov(&w) - nearer(1.1_f32.powi(4))).abs() < 0.1);
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert!((fov(&w) - nearer(1.1_f32.powi(2))).abs() < 0.1);
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(fov(&w), 100.0);
}

#[test]
fn timeline_click_shows_that_exact_frame() {
    let mut w = open(&long_clip());
    for frame in [20, 7] {
        w.pause_at(frame);
    }
    // Un clic pendant la lecture ne l'arrête pas.
    w.key(Key::Space);
    w.click_at(at_frame(&w, 10));
    assert!(!w.app.player().paused());
}

#[test]
fn touching_a_trim_handle_does_not_move_it() {
    // Assez d'images pour qu'un appui à côté du milieu de la poignée compte.
    let mut w = open(&clip90());
    w.pause_at(10);
    let start = w.rect("Début de la vidéo exportée", "Start of the exported video");
    let end = w.rect("Fin de la vidéo exportée", "End of the exported video");
    for at in [
        start.right_center() - vec2(0.5, 0.0),
        end.left_center() + vec2(0.5, 0.0),
    ] {
        w.click_at(at);
        assert_eq!(w.session().shot.trim, (0, 89), "{at:?}");
    }
}

#[test]
fn trim_is_dragged_shown_and_undone() {
    let mut w = open(&clip30());
    w.pause_at(3);
    let start = w
        .rect("Début de la vidéo exportée", "Start of the exported video")
        .center();
    w.drag(start, start + vec2(band(&w).width() * 10.0 / 29.0, 0.0));
    assert_eq!(w.session().shot.trim, (10, 29));
    w.until("image coupée affichée", |w| w.session().frame == 10);
    let end = w
        .rect("Fin de la vidéo exportée", "End of the exported video")
        .center();
    w.drag(end, end - vec2(band(&w).width() * 9.0 / 29.0, 0.0));
    assert_eq!(w.session().shot.trim, (10, 20));
    w.pause_at(15);
    w.key(Key::Space);
    w.until("arrêt en fin de découpe", |w| w.app.player().paused());
    w.until("dernière image gardée", |w| w.session().frame == 20);
    w.key(Key::Space);
    assert_eq!(w.app.player().target(), 10, "reprise au début");
    assert!(!w.app.player().paused());
    w.key_with(Key::Z, Modifiers::COMMAND);
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.session().shot.trim, (0, 29));
    w.key_with(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert_eq!(w.session().shot.trim, (10, 29));
}

/// Quand l'affichage est lent, mpv passe à l'image suivante avant d'apprendre la pause.
#[test]
fn playback_stops_on_the_last_kept_frame_on_a_slow_screen() {
    let mut w = open(&clip30());
    w.pause_at(3);
    let end = w.rect("Fin de la vidéo exportée", "End of the exported video");
    let shift = at_frame(&w, 20).x - at_frame(&w, 29).x;
    w.drag(end.center(), end.center() + vec2(shift, 0.0));
    assert_eq!(w.session().shot.trim, (0, 20));
    for late in 0..8 {
        w.pause_at(14);
        w.key(Key::Space);
        while !w.app.player().paused() {
            std::thread::sleep(Duration::from_millis(30 + 5 * late));
            w.frame();
        }
        // Une fois sur deux, relancée aussitôt, avant que la dernière image ne soit revenue.
        if late % 2 == 0 {
            w.frames(20);
            w.until("dernière image gardée", |w| w.session().frame == 20);
        }
        w.key(Key::Space);
        assert!(w.app.player().target() < 10, "reprise au début");
        w.key(Key::Space);
    }
}

#[test]
fn slow_computer_is_told_that_exports_stay_complete() {
    let mut w = open(&long_clip());
    let start = Instant::now();
    // Un vrai PC lent s'arrête aussi de temps en temps : ce n'est pas une fenêtre cachée.
    for turn in 1.. {
        if w.app.notice_text().is_some() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(28), "aucun message");
        let long = if turn % 15 == 0 { 600 } else { 120 };
        std::thread::sleep(Duration::from_millis(long));
        w.frame();
    }
    let text = w.app.notice_text().unwrap();
    assert!(
        text.contains("saccadée") || text.contains("choppy"),
        "{text}"
    );
}

/// Réduite, la fenêtre ne dessine rien : les images sautées pendant ce temps ne disent rien du PC.
#[test]
fn coming_back_to_the_window_does_not_announce_a_slow_computer() {
    let mut w = open(&long_clip());
    w.until("lecture", |w| w.session().frame > 5);
    std::thread::sleep(Duration::from_secs(5));
    // Peu d'images : sur un ordinateur vraiment lent, le message finirait par venir à raison.
    w.frames(4);
    assert_eq!(w.app.notice_text(), None);
}

#[test]
fn keyframes_are_placed_visited_and_deleted() {
    let mut w = open(&clip30());
    w.pause_at(5);
    w.key(Key::K);
    w.pause_at(20);
    w.drag(picture(), picture() + vec2(150.0, 0.0));
    assert!(w.session().trial.is_some());
    assert_eq!(w.session().shot.keyframes.len(), 1);
    w.click(
        "Poser un point de cadrage ici (K)",
        "Set a framing point here (K)",
    );
    assert_eq!(w.session().shot.keyframes.len(), 2);
    assert!(w.session().trial.is_none());

    w.pause_at(12);
    w.drag(picture(), picture() + vec2(0.0, 90.0));
    let end = w
        .rect("Fin de la vidéo exportée", "End of the exported video")
        .center();
    w.drag(end, end - vec2(100.0, 0.0));
    assert!(w.session().trial.is_none());
    w.pause_at(12);
    w.drag(picture(), picture() + vec2(0.0, 90.0));
    assert!(w.session().trial.is_some());
    w.key(Key::Space);
    assert!(w.session().trial.is_none());
    w.key(Key::Space);

    let mark = at_frame(&w, 5);
    w.click_at(pos2(mark.x, band(&w).center().y));
    w.until("premier point", |w| w.session().frame == 5);
    w.key(Key::Delete);
    let left: Vec<u32> = w.session().shot.keyframes.iter().map(|k| k.frame).collect();
    assert_eq!(left, [20]);
}

#[test]
fn keyboard_moves_in_time_and_leans() {
    let mut w = open(&clip30());
    w.pause_at(10);
    w.key(Key::Period);
    w.until("image suivante", |w| w.session().frame == 11);
    w.key(Key::Comma);
    w.until("image précédente", |w| w.session().frame == 10);
    w.key(Key::ArrowRight);
    w.until("5 s plus loin, borné à la fin", |w| {
        w.session().frame == 29
    });
    w.key(Key::ArrowLeft);
    w.until("retour au début", |w| w.session().frame == 0);
    let left = Keys::default().press(Shortcut::LeanLeft).key;
    w.key(Key::E);
    w.key(Key::E);
    w.key(left);
    assert_eq!(w.session().framing().roll, 1.0);
    w.key(Key::F);
    assert!(
        w.commands
            .iter()
            .any(|c| format!("{c:?}") == "Fullscreen(true)")
    );
}

/// Le bouton vert d'un Mac et les raccourcis du bureau changent aussi le plein écran.
#[test]
fn full_screen_changed_by_the_desktop_is_followed() {
    let mut w = open(&long_clip());
    let bars = |w: &Window| w.find("Exporter", "Export").is_some();
    w.fullscreen = Some(true);
    w.until("barres cachées", |w| !bars(w));
    w.fullscreen = Some(false);
    w.frame();
    assert!(bars(&w), "sorti du plein écran");
    w.key(Key::F);
    w.frames(3);
    w.fullscreen = Some(true);
    w.until("barres cachées", |w| !bars(w));
}

#[test]
fn unreadable_file_is_explained_and_the_clip_stays() {
    let mut w = open(&clip30());
    let bad = fresh_dir("illisible").join("notes.360");
    std::fs::write(&bad, "pas une vidéo").unwrap();
    w.app.open(&w.ctx.clone(), &bad);
    w.until("message", |w| w.app.notice_text().is_some());
    assert!(w.app.notice_text().unwrap().len() > 20);
    assert!(w.session().clip.path.ends_with("clip30.360"));
    w.frames(2);
    w.click("Fermer", "Close");
    assert_eq!(w.app.notice_text(), None);
}

#[test]
fn neighbours_open_with_the_arrows() {
    let dir = fresh_dir("voisins");
    for name in ["GS010001.360", "GS020001.360"] {
        std::fs::hard_link(clip30(), dir.join(name)).unwrap();
    }
    let mut w = open(&dir.join("GS010001.360"));
    w.frame();
    assert!(
        !w.find("Clip précédent du dossier", "Previous clip in the folder")
            .unwrap()
            .2
    );
    w.click("Clip suivant du dossier", "Next clip in the folder");
    w.until("clip suivant", |w| {
        w.app.is_ready() && w.session().clip.path.ends_with("GS020001.360")
    });
    w.frame();
    assert!(
        !w.find("Clip suivant du dossier", "Next clip in the folder")
            .unwrap()
            .2
    );
}

#[test]
fn picture_shape_changes_at_once() {
    let mut w = open(&clip30());
    w.pause_at(2);
    let wide = w.rect("360", "360");
    assert!((wide.width() / wide.height() - 16.0 / 9.0).abs() < 0.01);
    let menu = w.rect("Forme de l'image", "Picture shape");
    w.click_at(menu.center());
    w.frames(3);
    w.click("9:16", "9:16");
    w.frames(3);
    assert_eq!(w.session().shot.aspect, Aspect::Tall9x16);
    let tall = w.rect("360", "360");
    assert!((tall.width() / tall.height() - 9.0 / 16.0).abs() < 0.01);
}

#[test]
fn the_transition_between_two_points_is_chosen() {
    let mut w = open(&clip30());
    let offered = |w: &mut Window| {
        w.frames(2);
        w.find("Transition", "Transition").is_some()
    };
    w.pause_at(5);
    w.key(Key::K);
    assert!(!offered(&mut w), "un seul point : rien à régler");
    let first = w.session().framing().yaw;
    w.pause_at(25);
    w.drag(picture(), picture() + vec2(150.0, 0.0));
    w.key(Key::K);
    assert!(offered(&mut w), "proposé dès le second point");

    w.click("Transition", "Transition");
    w.frames(3);
    w.click("Coupe nette", "Cut");
    w.frames(3);
    assert!(w.find("Coupe nette", "Cut").is_none(), "le menu se referme");
    assert_eq!(w.session().shot.keyframes[0].curve, Curve::Cut);
    w.key(Key::S);
    w.click("Transition", "Transition");
    w.frames(3);
    assert!(w.find("Coupe nette", "Cut").is_some());
    w.key(Key::Escape);
    w.frames(3);
    assert!(w.find("Coupe nette", "Cut").is_none());
    assert!(w.find("Enregistrer la photo", "Save photo").is_some());
    w.key(Key::Escape);
    w.frames(3);
    assert!(w.find("Enregistrer la photo", "Save photo").is_none());

    w.pause_at(24);
    assert_eq!(w.session().framing().yaw, first);
    w.key(Key::Period);
    w.until("second point", |w| w.session().frame == 25);
    assert_ne!(w.session().framing().yaw, first);

    let line = |w: &Window| {
        let at = pos2(at_frame(w, 10).x, band(w).center().y);
        crop(w, Rect::from_center_size(at, vec2(3.0, 3.0)))
            .get_pixel(1, 1)
            .0
    };
    w.pause_at(2);
    assert!(!offered(&mut w), "avant le premier point");
    let dim = line(&w);
    w.pause_at(15);
    assert!(offered(&mut w));
    assert_eq!(line(&w), [255, 178, 36, 255]);
    assert_ne!(line(&w), dim);
    w.key(Key::Space);
    assert!(!offered(&mut w), "rien ne clignote pendant la lecture");
}

#[test]
fn the_fish_button_rounds_the_picture() {
    let mut w = open(&clip30());
    w.pause_at(9);
    let now = |w: &Window| crop(w, w.rect("360", "360").shrink(1.0));
    let settled = |w: &mut Window| {
        w.frames(80);
        now(w)
    };
    let flat = settled(&mut w);
    w.click("Effet poisson", "Fisheye");
    assert!(w.session().shot.fish);
    let started = now(&w);
    let round = settled(&mut w);
    let (soft, whole) = (difference(&flat, &started).0, difference(&flat, &round).0);
    assert!(whole > 3.0 && soft < 0.7 * whole, "{soft} puis {whole}");
    w.key(Key::P);
    assert!(!w.session().shot.fish);
    let (left, _) = difference(&settled(&mut w), &flat);
    assert!(left < 0.01, "l'image d'avant est revenue : {left}");
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert!(w.session().shot.fish);
}

#[test]
fn help_opens_and_blocks_other_shortcuts() {
    let mut w = open(&clip30());
    w.pause_at(4);
    w.key(Key::H);
    w.frames(3);
    assert!(w.find("Image par image", "Frame by frame").is_some());
    w.key(Key::K);
    assert!(w.session().shot.keyframes.is_empty(), "l'aide est ouverte");
    w.key(Key::Escape);
    w.frames(3);
    assert!(w.find("Image par image", "Frame by frame").is_none());
    w.key(Key::H);
    w.frames(60);
    let close = crop(&w, w.rect("Fermer", "Close"));
    assert_eq!(close.get_pixel(5, 17).0, [255, 178, 36, 255]);
}

#[test]
fn shortcuts_are_changed_in_the_settings() {
    let config = fresh_dir("touches");
    let shown = |w: &mut Window, fr: &str, en: &str| {
        w.frames(2);
        w.find(fr, en).is_some()
    };
    let mut w = open(&clip30());
    w.app.config_dir = config.clone();
    w.pause_at(5);
    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click("Couper le son : M", "Mute : M");
    w.key(Key::ShiftLeft);
    w.key(Key::J);
    assert!(shown(&mut w, "Couper le son : J", "Mute : J"));
    assert!(shown(&mut w, "Couper le son (J)", "Mute (J)"), "bulle");
    w.key(Key::M);
    assert!(
        shown(&mut w, "Couper le son (J)", "Mute (J)"),
        "M ne sert plus"
    );
    w.key(Key::J);
    assert!(shown(&mut w, "Remettre le son (J)", "Unmute (J)"));

    w.click("Couper le son : J", "Mute : J");
    w.key(Key::K);
    assert!(w.session().shot.keyframes.is_empty(), "K n'a pas agi");
    let (fr, en) = ("Poser un point de cadrage : J", "Set a framing point : J");
    assert!(shown(&mut w, fr, en));
    let said = |w: &Window| w.widgets.iter().any(|b| b.0.starts_with("K "));
    assert!(said(&w));
    w.key(Key::J);
    assert_eq!(w.session().shot.keyframes.len(), 1);

    w.click("Couper le son : K", "Mute : K");
    w.click("La lecture", "Playback");
    w.key(Key::P);
    assert!(w.session().shot.fish);
    assert!(shown(&mut w, "Couper le son : K", "Mute : K"));

    w.click("Couper le son : K", "Mute : K");
    w.key(Key::Escape);
    assert!(shown(&mut w, "Couper le son : K", "Mute : K"));
    w.key(Key::Escape);
    assert!(!shown(&mut w, "Couper le son : K", "Mute : K"));

    drop(w);
    let mut w = Window::new(SIZE, 1.0);
    w.app.config_dir = config;
    w.app.restore();
    let ctx = w.ctx.clone();
    w.app.open(&ctx, &clip30());
    w.until("clip ouvert", |w| w.app.is_ready());
    w.key(Key::H);
    assert!(shown(&mut w, "J", "J"));
    w.key(Key::H);
    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click(
        "Remettre les touches d'origine",
        "Restore the original keys",
    );
    assert!(shown(&mut w, "Couper le son : M", "Mute : M"));
    let button = (
        "Remettre les touches d'origine",
        "Restore the original keys",
    );
    assert!(!shown(&mut w, button.0, button.1), "plus rien à remettre");
}

#[test]
fn a_panel_too_tall_shows_that_it_scrolls() {
    let shown = |height| {
        let mut w = Window::open((1280, height), 1.0, &clip30());
        w.pause_at(5);
        w.click("Paramètres", "Settings");
        w.frames(20);
        let beside = Rect::from_min_max(pos2(1264.0, 100.0), pos2(1280.0, height as f32 - 140.0));
        let image = crop(&w, beside);
        image.pixels().any(|p| p.0[0] > 60)
    };
    assert!(shown(700));
    assert!(!shown(1000));
}

/// Les deux versions vivent côte à côte : la seconde part des réglages de la première.
#[test]
fn settings_of_version_1_are_the_starting_point() {
    let home = fresh_dir("deux-versions");
    let dirs = ["reglages", "clips"].map(|name| home.join(name));
    let mut w = Window::new(SIZE, 1.0);
    [w.app.config_dir, w.app.data_dir] = dirs.clone();
    let ctx = w.ctx.clone();
    w.app.open(&ctx, &clip30());
    w.until("clip ouvert", |w| w.app.is_ready());
    w.key(Key::P);
    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click("Couper le son : M", "Mute : M");
    w.key(Key::J);
    w.frames(3);
    drop(w);
    // La version 1 ne connaissait pas le cadre du sujet.
    let choices = dirs[0].join("choix.json");
    let text = std::fs::read(&choices).unwrap();
    let mut old: Vec<serde_json::Value> = serde_json::from_slice(&text).unwrap();
    old.pop();
    std::fs::write(&choices, serde_json::to_vec(&old).unwrap()).unwrap();
    let kept = || {
        let files = dirs.iter().flat_map(|d| std::fs::read_dir(d).unwrap());
        let files = files.map(|f| f.unwrap().path()).filter(|p| p.is_file());
        let mut files: Vec<_> = files.map(|p| (std::fs::read(&p).unwrap(), p)).collect();
        files.sort();
        files
    };
    let before = kept();
    assert_eq!(before.len(), 3);

    let mut w = Window::new(SIZE, 1.0);
    [w.app.config_dir, w.app.data_dir] = dirs.clone().map(|d| d.join("v2"));
    w.app.restore();
    let ctx = w.ctx.clone();
    w.app.open(&ctx, &clip30());
    w.until("clip ouvert", |w| w.app.is_ready());
    assert!(w.session().shot.fish);
    w.frames(3);
    assert!(w.find("Couper le son (J)", "Mute (J)").is_some());
    w.key(Key::P);
    drop(w);
    assert_eq!(kept(), before, "rien n'a changé pour la version 1");
}

#[test]
fn shortcuts_work_after_a_menu_used_with_the_keyboard() {
    let mut w = open(&clip30());
    w.pause_at(5);
    w.click("Forme de l'image", "Picture shape");
    w.frames(3);
    for key in [Key::ArrowDown, Key::ArrowDown, Key::Enter] {
        w.key(key);
        w.frames(3);
    }
    assert_ne!(w.session().shot.aspect, Aspect::Wide16x9);
    w.key(Key::P);
    assert!(w.session().shot.fish);
    w.key(Key::Space);
    w.frames(3);
    assert!(w.app.player().paused());
    assert!(w.find("1:1", "1:1").is_some(), "menu rouvert");
}

#[test]
fn settings_open_without_a_clip() {
    let mut w = Window::new(SIZE, 1.0);
    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click("Couper le son : M", "Mute : M");
    for key in [Key::J, Key::K, Key::S, Key::Space, Key::ArrowLeft] {
        w.key(key);
    }
    w.frames(2);
    assert!(w.find("Couper le son : J", "Mute : J").is_some());
}

#[test]
fn a_held_key_acts_once() {
    let mut w = open(&clip30());
    w.pause_at(5);
    for _ in 0..4 {
        w.events.push(key_down(Key::P));
        w.frame();
    }
    assert!(w.session().shot.fish);
    for _ in 0..4 {
        w.events.push(key_down(Key::Comma));
        w.frame();
    }
    w.until("4 images plus tôt", |w| w.session().frame == 1);
}

#[test]
fn the_help_scrolls_in_the_smallest_window() {
    let [width, height] = SMALLEST.map(|v| v as u32);
    let mut w = Window::open((width, height), 1.0, &clip30());
    w.pause_at(3);
    w.key(Key::H);
    w.frames(3);
    let center = pos2(width as f32 / 2.0, height as f32 / 2.0);
    assert!(w.rect("Tourner la vue", "Rotate the view").top() > 0.0);
    w.wheel(center, -30.0);
    w.click("Fermer", "Close");
    w.frames(3);
    assert!(w.find("Tourner la vue", "Rotate the view").is_none());
}

fn crop(w: &Window, r: Rect) -> image::RgbaImage {
    let bytes = w.image();
    let tall = bytes.len() as u32 / 4 / SIZE.0;
    let all = image::RgbaImage::from_raw(SIZE.0, tall, bytes).unwrap();
    let (x, y) = (r.left().ceil() as u32, r.top().ceil() as u32);
    let (width, height) = (r.right() as u32 - x, r.bottom() as u32 - y);
    image::imageops::crop_imm(&all, x, y, width, height).to_image()
}

#[test]
fn photo_is_what_the_window_shows() {
    let mut w = open(&clip30());
    let dir = fresh_dir("photos");
    w.app.photo_dir = dir.clone();
    w.pause_at(9);
    w.drag(picture(), picture() + vec2(150.0, 60.0));
    w.key(Key::Space);
    w.key(Key::S);
    assert!(w.app.player().paused(), "une photo se prend en pause");
    w.until("image fixe", |w| {
        w.session().frame == w.app.player().target()
    });
    w.frame();
    let screen = crop(&w, w.rect("360", "360").shrink(1.0));
    w.click("Enregistrer la photo", "Save photo");
    w.until("photo enregistrée", |w| w.app.notice_text().is_some());
    let saved = image::open(dir.join("clip30_lec360.png")).unwrap();
    assert_eq!((saved.width(), saved.height()), (2040, 1148));
    let small = saved.resize_exact(
        screen.width(),
        screen.height(),
        image::imageops::FilterType::Triangle,
    );
    let (mean, _) = difference(&small.to_rgba8(), &screen);
    assert!(mean < 3.0, "écart moyen {mean}");
}

#[test]
fn photo_shape_is_previewed_without_changing_the_video() {
    let mut w = open(&clip30());
    w.app.photo_dir = fresh_dir("photos-forme");
    w.pause_at(3);
    w.key(Key::S);
    let shape = |w: &mut Window| {
        w.frames(2);
        let r = w.rect("360", "360");
        r.width() / r.height()
    };
    w.click("9:16", "9:16");
    assert!((shape(&mut w) - 9.0 / 16.0).abs() < 0.01);
    w.click("360 entière", "Full 360");
    assert!((shape(&mut w) - 2.0).abs() < 0.01);
    w.key(Key::Escape);
    assert!((shape(&mut w) - 16.0 / 9.0).abs() < 0.01);
    assert_eq!(w.session().shot.aspect, Aspect::Wide16x9);
}

#[test]
fn the_whole_sphere_preview_only_turns() {
    let mut w = open(&clip30());
    w.app.photo_dir = fresh_dir("sphere-gestes");
    w.pause_at(3);
    w.key(Key::S);
    w.click("360 entière", "Full 360");
    w.frames(3);
    let center = w.rect("360", "360").center();
    w.wheel(center, 5.0);
    w.events.push(Event::Zoom(1.3));
    w.frames(3);
    w.drag(center, center + vec2(60.0, 40.0));
    let base = w.session().shot.base;
    assert_eq!(base.fov, 100.0);
    assert!(base.pitch.abs() < 0.01 && base.yaw.abs() > 5.0, "{base:?}");
}

#[test]
fn photo_failure_is_explained() {
    let mut w = open(&clip30());
    w.app.photo_dir = "/proc".into();
    w.key(Key::S);
    w.click("Enregistrer la photo", "Save photo");
    w.until("message", |w| w.app.notice_text().is_some());
    let text = w.app.notice_text().unwrap();
    assert!(
        text.contains("Photo non enregistrée") || text.contains("Photo not saved"),
        "{text}"
    );
}

fn start_export(w: &mut Window, dir: &std::path::Path, size: &str) {
    w.app.video_dir = dir.to_owned();
    w.key_with(Key::E, Modifiers::COMMAND);
    w.click(size, size);
    w.click("Lancer l'export", "Start export");
}

fn files(dir: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap();
    entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect()
}

#[test]
fn export_is_what_the_window_showed() {
    let mut w = open(&clip90());
    let dir = fresh_dir("export");
    w.pause_at(20);
    w.drag(picture(), picture() + vec2(120.0, -50.0));
    let screen = crop(&w, w.rect("360", "360").shrink(1.0));
    let end = w.rect("Fin de la vidéo exportée", "End of the exported video");
    let shift = at_frame(&w, 40).x - at_frame(&w, 89).x;
    w.drag(end.center(), end.center() + vec2(shift, 0.0));
    let last = w.session().shot.trim.1;
    assert!(last.abs_diff(40) <= 1, "{last}");

    start_export(&mut w, &dir, "1080p");
    w.until("export fini", |w| {
        let text = w.app.notice_text().unwrap_or_default();
        text.contains("clip90_lec360.mp4")
    });
    assert_eq!(files(&dir), ["clip90_lec360.mp4"]);
    let raw = dir.join("image.png");
    ffmpeg(&[
        "-i",
        dir.join("clip90_lec360.mp4").to_str().unwrap(),
        "-vf",
        "select=eq(n\\,20)",
        "-frames:v",
        "1",
        raw.to_str().unwrap(),
    ]);
    let image = image::open(raw).unwrap();
    assert_eq!((image.width(), image.height()), (1920, 1080));
    let (sw, sh) = screen.dimensions();
    let small = image.resize_exact(sw, sh, image::imageops::FilterType::Triangle);
    let (mean, _) = difference(&small.to_rgba8(), &screen);
    assert!(mean < 3.0, "écart moyen {mean}");
}

#[test]
fn a_very_short_click_moves_the_cursor() {
    let mut w = open(&clip90());
    w.pause_at(10);
    w.tap(at_frame(&w, 60));
    w.until("image demandée", |w| w.session().frame.abs_diff(60) <= 1);
    assert!(w.app.player().paused());
}

#[test]
fn main_buttons_are_in_reach_in_the_smallest_window() {
    let [width, height] = SMALLEST.map(|v| v as u32);
    let mut w = Window::open((width, height), 1.0, &clip30());
    let dir = fresh_dir("petite");
    (w.app.photo_dir, w.app.video_dir) = (dir.clone(), dir.clone());
    let click = |w: &mut Window, fr: &str, en: &str| {
        w.frames(3);
        // Dans le panneau, pas par-dessus les commandes de lecture.
        let controls = w.rect("Horizon", "Horizon").top();
        assert!(w.rect(fr, en).bottom() < controls);
        w.click(fr, en);
    };
    w.key(Key::S);
    click(&mut w, "Enregistrer la photo", "Save photo");
    w.until("photo", |_| files(&dir).len() == 1);
    w.key_with(Key::E, Modifiers::COMMAND);
    click(&mut w, "Lancer l'export", "Start export");
    w.until("export", |_| {
        files(&dir).iter().any(|f| f.ends_with(".mp4"))
    });
}

#[test]
fn export_name_is_typed_without_triggering_shortcuts() {
    let mut w = open(&clip30());
    let dir = fresh_dir("export-nom");
    w.app.video_dir = dir.clone();
    w.pause_at(3);
    w.key_with(Key::E, Modifiers::COMMAND);
    w.click("Nom", "Name");
    w.key_with(Key::A, Modifiers::COMMAND);
    for (key, text) in [
        (Key::K, "k"),
        (Key::Space, " "),
        (Key::Slash, "/"),
        (Key::S, "s"),
    ] {
        w.events.push(eframe::egui::Event::Text(text.into()));
        w.key(key);
    }
    assert!(w.app.player().paused() && w.session().shot.keyframes.is_empty());
    w.click("Lancer l'export", "Start export");
    w.until("export fini", |w| w.app.notice_text().is_some());
    assert_eq!(files(&dir), ["k -s.mp4"], "{:?}", w.app.notice_text());
}

#[test]
fn export_can_be_cancelled_while_the_window_stays_usable() {
    let mut w = open(&clip90());
    let dir = fresh_dir("export-annule");
    w.pause_at(3);
    start_export(&mut w, &dir, "4K");
    w.until("export commencé", |w| {
        w.widgets.iter().any(|(name, ..)| name.contains(" %"))
    });
    let before = w.session().framing().yaw;
    w.drag(picture(), picture() + vec2(80.0, 0.0));
    assert!((w.session().framing().yaw - before).abs() > 3.0);
    w.key(Key::Escape);
    w.frames(2);
    assert!(w.find("Annuler l'export", "Cancel export").is_none());
    let button = w.widgets.iter().find(|(name, ..)| name.contains(" %"));
    let at = button.expect("avancement").1.center();
    w.click_at(at);
    w.click("Annuler l'export", "Cancel export");
    w.until("annulé", |w| {
        w.find("Lancer l'export", "Start export").is_some()
    });
    assert!(files(&dir).is_empty());
}

#[test]
fn closing_during_an_export_asks_first() {
    let mut w = open(&clip90());
    let dir = fresh_dir("export-ferme");
    w.pause_at(3);
    start_export(&mut w, &dir, "4K");
    w.until("fichier commencé", |_| !files(&dir).is_empty());
    let asked = |w: &Window, what: &str| w.commands.iter().any(|c| format!("{c:?}") == what);
    w.close = true;
    w.frames(3);
    assert!(asked(&w, "CancelClose"));
    w.click("Continuer l'export", "Keep exporting");
    w.frames(3);
    assert!(w.find("Continuer l'export", "Keep exporting").is_none());
    assert!(!files(&dir).is_empty(), "l'export continue");
    w.close = true;
    w.frames(3);
    w.click("Quitter", "Quit");
    w.frames(2);
    assert!(asked(&w, "Close"));
    assert!(files(&dir).is_empty(), "rien n'est laissé derrière");
}

/// Fermée depuis la barre des tâches : réduite, la fenêtre ne peut pas afficher la question.
#[test]
fn closing_a_minimised_window_does_not_lose_the_export() {
    let mut w = open(&clip90());
    let dir = fresh_dir("export-reduit");
    start_export(&mut w, &dir, "1080p");
    w.until("fichier commencé", |_| !files(&dir).is_empty());
    let refused = |orders: &[ViewportCommand]| orders.contains(&ViewportCommand::CancelClose);
    let calls = |orders: &[ViewportCommand]| {
        let call = ViewportCommand::RequestUserAttention(UserAttentionType::Critical);
        orders.contains(&call)
    };
    w.close = true;
    let orders = w.hidden_frame();
    assert!(refused(&orders) && calls(&orders), "{orders:?}");
    let orders = w.hidden_frame();
    assert!(refused(&orders) && !calls(&orders), "{orders:?}");
    w.frames(2);
    w.click("Continuer l'export", "Keep exporting");

    // Sans réponse, elle se ferme d'elle-même une fois la vidéo terminée.
    w.close = true;
    let start = Instant::now();
    while refused(&w.hidden_frame()) {
        assert!(start.elapsed() < Duration::from_secs(60), "export bloqué");
    }
    assert_eq!(files(&dir), ["clip90_lec360.mp4"]);
}

#[test]
fn closing_without_an_export_does_not_ask() {
    let mut w = open(&clip30());
    w.close = true;
    w.frames(2);
    assert!(!w.commands.iter().any(|c| format!("{c:?}") == "CancelClose"));
}

#[test]
fn export_failure_is_explained() {
    let mut w = open(&clip30());
    start_export(&mut w, "/proc".as_ref(), "1080p");
    w.until("message", |w| w.app.notice_text().is_some());
    let text = w.app.notice_text().unwrap();
    assert!(
        text.contains("dossier") || text.contains("folder"),
        "{text}"
    );
}

#[test]
fn replaced_frames_are_announced() {
    let mut w = open(&damaged(&clip30(), "avis", &[0, 1], 20..21));
    let dir = fresh_dir("repare");
    start_export(&mut w, &dir, "1080p");
    w.until("export fini", |w| w.app.notice_text().is_some());
    let text = w.app.notice_text().unwrap();
    assert!(text.contains("clip_lec360.mp4"), "{text}");
    assert!(
        text.contains("images illisibles") || text.contains("unreadable frames"),
        "{text}"
    );
}

fn shows_best_quality(w: &Window) -> bool {
    let shown = |text: &str| w.widgets.iter().any(|(name, ..)| name.contains(text));
    shown("3840 x 2160") && (shown("appareils récents") || shown("recent devices"))
}

#[test]
fn best_quality_is_one_click_away() {
    let mut w = open(&clip30());
    let dir = fresh_dir("export-max");
    w.app.video_dir = dir.clone();
    w.key_with(Key::E, Modifiers::COMMAND);
    w.frames(2);
    assert!(!shows_best_quality(&w));
    w.click("Qualité maximale", "Best quality");
    w.frames(2);
    assert!(shows_best_quality(&w));
    w.click("Lancer l'export", "Start export");
    w.until("export fini", |w| w.app.notice_text().is_some());
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v", "-of", "csv=p=0"])
        .args(["-show_entries", "stream=codec_name,width,height"])
        .arg(dir.join("clip30_lec360.mp4"))
        .output()
        .unwrap();
    let probe = String::from_utf8(probe.stdout).unwrap();
    assert_eq!(probe.trim(), "hevc,3840,2160");
}

#[test]
fn export_choices_come_back_on_the_next_launch() {
    let config = fresh_dir("choix");
    let dirs = ["photos", "videos"].map(|name| config.join(name));
    dirs.iter().for_each(|d| std::fs::create_dir(d).unwrap());
    let launch = || {
        let mut w = Window::new(SIZE, 1.0);
        w.app.config_dir = config.clone();
        w.app.restore();
        w
    };
    let mut w = launch();
    w.app.open(&w.ctx.clone(), &clip30());
    w.until("clip ouvert", |w| w.app.is_ready());
    (w.app.photo_dir, w.app.video_dir) = (dirs[0].clone(), dirs[1].clone());
    w.key_with(Key::E, Modifiers::COMMAND);
    w.click("Qualité maximale", "Best quality");
    drop(w);

    let mut w = launch();
    assert_eq!([&w.app.photo_dir, &w.app.video_dir], [&dirs[0], &dirs[1]]);
    w.app.open(&w.ctx.clone(), &clip30());
    w.until("clip ouvert", |w| w.app.is_ready());
    w.key_with(Key::E, Modifiers::COMMAND);
    w.frames(2);
    assert!(shows_best_quality(&w));
    drop(w);

    // Une clé USB débranchée laisse la place au dossier habituel, et la retrouve à son retour.
    std::fs::remove_dir(&dirs[1]).unwrap();
    let w = launch();
    assert!(w.app.video_dir != dirs[1] && w.app.photo_dir == dirs[0]);
    drop(w);
    std::fs::create_dir(&dirs[1]).unwrap();
    assert_eq!(launch().app.video_dir, dirs[1]);

    let kept = config.join("choix.json");
    for bad in [
        "",
        "[1]",
        "[{\"short_side\":0,\"codec\":\"H265\",\"quality\":\"Max\"},\"/\",\"/\"]",
    ] {
        std::fs::write(&kept, bad).unwrap();
        assert_ne!(launch().app.photo_dir, std::path::Path::new("/"), "{bad}");
    }
}

fn reopen(clip: &std::path::Path, data: &std::path::Path) -> Window {
    let mut w = Window::new(SIZE, 1.0);
    w.app.data_dir = data.to_owned();
    w.app.open(&w.ctx, clip);
    w.until("clip ouvert", |w| w.app.is_ready());
    w
}

#[test]
fn settings_come_back_on_the_next_opening() {
    let data = fresh_dir("reglages");
    let mut w = reopen(&clip30(), &data);
    assert!(files(&data).is_empty(), "rien à enregistrer pour l'instant");
    w.pause_at(8);
    w.drag(picture(), picture() + vec2(90.0, 0.0));
    w.key(Key::K);
    let start = w.rect("Début de la vidéo exportée", "Start of the exported video");
    let shift = at_frame(&w, 5).x - at_frame(&w, 0).x;
    w.drag(start.center(), start.center() + vec2(shift, 0.0));
    let shot = w.session().shot.clone();
    assert!(shot.trim.0 > 0 && shot.keyframes.len() == 1);
    drop(w);
    let w = reopen(&clip30(), &data);
    assert_eq!(w.session().shot, shot);
    let target = w.app.player().target();
    assert!(target >= shot.trim.0, "la lecture part de {target}");
}

#[test]
fn settings_are_saved_while_working_and_when_changing_clip() {
    let (data, dir) = (fresh_dir("reglages2"), fresh_dir("deux-clips"));
    let clips = ["GS010001.360", "GS010002.360"].map(|name| dir.join(name));
    for clip in &clips {
        std::fs::hard_link(clip30(), clip).unwrap();
    }
    let mut w = reopen(&clips[0], &data);
    w.click("Forme de l'image", "Picture shape");
    w.frames(3);
    w.click("1:1", "1:1");
    w.until("enregistré tout seul", |_| files(&data).len() == 1);
    w.drag(picture(), picture() + vec2(50.0, 0.0));
    let shot = w.session().shot.clone();
    w.click("Clip suivant du dossier", "Next clip in the folder");
    w.until("clip suivant", |w| {
        w.app.is_ready() && w.session().clip.path == clips[1]
    });
    assert_eq!(w.session().shot.aspect, Aspect::Wide16x9);
    w.click("Clip précédent du dossier", "Previous clip in the folder");
    w.until("premier clip", |w| {
        w.app.is_ready() && w.session().clip.path == clips[0]
    });
    assert_eq!(w.session().shot, shot);
}

#[test]
fn thumbnails_appear_in_the_timeline() {
    let mut w = open(&clip30());
    w.pause_at(0);
    let b = band(&w);
    // Au milieu d'une miniature, la face avant, grise : voir FACE_RGB.
    let spot = pos2(b.left() + b.width() * 4.5 / 12.0, b.center().y);
    w.until("miniatures", |w| {
        let i = (spot.y as u32 * SIZE.0 + spot.x as u32) as usize * 4;
        let image = w.image();
        // 90 assombri à 180/255 ; la bande vide est à 36, 39, 44.
        image[i..i + 3].iter().all(|c| c.abs_diff(64) <= 4)
    });
}
