//! Cliquer sur quelqu'un pour que la vue le suive, dans la vraie fenêtre.

mod common;

use common::window::Window;
use common::*;
use eframe::egui::{Key, Modifiers, Pos2, Rect, ViewportCommand, pos2, vec2};
use glam::Vec3;
use lec360::framing::{Follow, Shot};
use lec360::probe::probe;
use lec360::project;
use lec360::pursuit::Place;
use lec360::subject::{STEP, Subject};
use lec360::ui::SMALLEST;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const SIZE: (u32, u32) = (1280, 860);

fn truth(frame: u32) -> Vec3 {
    walk_turn(frame).conjugate() * turned(walker(frame).at) * Vec3::Z
}

fn on_screen(w: &Window) -> Pos2 {
    let p = w.session().view().point(truth(w.session().frame));
    let picture = w.rect("360", "360");
    picture.center() + vec2(p.x, p.y) * picture.width() / 2.0
}

fn off_centre(w: &Window) -> f32 {
    let ahead = w.session().view().cam_from_view * Vec3::Z;
    ahead.angle_between(truth(w.session().frame)).to_degrees()
}

fn followed(w: &Window) -> bool {
    let subject = w.session().shot.subject.as_ref();
    subject.is_some_and(|s| s.done((0, WALK - 1)) == 1.0)
}

fn open_at(frame: u32) -> Window {
    let mut w = Window::open(SIZE, 1.0, &walk());
    w.pause_at(frame);
    w
}

fn open_with(data: &Path) -> Window {
    let mut w = Window::new(SIZE, 1.0);
    w.app.data_dir = data.to_owned();
    w.app.open(&w.ctx.clone(), &walk());
    w.until("clip ouvert", |w| w.app.is_ready());
    w
}

fn wait_and_see(w: &mut Window) {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(2) {
        w.frames(5);
    }
}

fn follow_walker(w: &mut Window) {
    w.click_at(on_screen(w));
    w.until("marcheur suivi", followed);
}

#[test]
fn a_click_keeps_the_person_in_the_middle() {
    let mut w = open_at(45);
    w.wheel(on_screen(&w), 3.0);
    let before = w.session().shot.clone();
    follow_walker(&mut w);
    for frame in [2, 30, 60, 87] {
        w.pause_at(frame);
        assert!(off_centre(&w) < 2.0, "image {frame} : {}", off_centre(&w));
    }
    assert_eq!(w.session().framing().fov, before.base.fov, "zoom gardé");
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.session().shot, before, "un clic = une étape à annuler");
}

#[test]
fn the_person_can_be_clicked_while_playing() {
    let mut w = open_at(20);
    w.key(Key::Space);
    w.until("lecture", |w| w.session().frame > 24);
    // On vise ce qu'on voit, et l'image avance avant que le bouton soit relâché.
    let (seen, at) = (w.session().frame, on_screen(&w));
    w.press(at, true);
    w.until("images suivantes", |w| w.session().frame > seen + 5);
    w.press(at, false);
    w.until("marcheur suivi", followed);
    w.pause_at(80);
    assert!(off_centre(&w) < 2.0, "{}", off_centre(&w));
}

fn framed(image: &image::RgbaImage) -> Option<Rect> {
    let orange = image.enumerate_pixels().filter(|(.., p)| {
        let [r, g, b, _] = p.0;
        r > 225 && g.abs_diff(178) < 25 && b < 76
    });
    let points: Vec<_> = orange
        .map(|(x, y, _)| pos2(x as f32 + 0.5, y as f32 + 0.5))
        .collect();
    (points.len() > 20).then(|| Rect::from_points(&points))
}

fn frame_shown(w: &Window) -> Option<Rect> {
    let r = w.rect("360", "360").shrink(1.0);
    let all = image::RgbaImage::from_raw(SIZE.0, SIZE.1, w.image()).unwrap();
    let (x, y) = (r.left().ceil(), r.top().ceil());
    let (width, height) = ((r.right() - x) as u32, (r.bottom() - y) as u32);
    let picture = image::imageops::crop_imm(&all, x as u32, y as u32, width, height);
    Some(framed(&picture.to_image())?.translate(vec2(x, y)))
}

#[test]
fn a_frame_stays_around_the_subject_until_told_otherwise() {
    let config = fresh_dir("cadre");
    let mut w = open_at(45);
    w.app.config_dir = config.clone();
    assert_eq!(frame_shown(&w), None);
    follow_walker(&mut w);
    std::thread::sleep(Duration::from_millis(1700));
    for (frame, aside) in [(45, 0.0), (80, 0.0), (80, 180.0)] {
        w.pause_at(frame);
        // Sans déplacement, ce serait un nouveau clic sur lui.
        if aside > 0.0 {
            w.drag(on_screen(&w), on_screen(&w) + vec2(aside, 0.0));
        }
        w.frames(3);
        let shown = frame_shown(&w).expect("cadre");
        let gap = shown.center().distance(on_screen(&w));
        assert!(gap < 14.0, "image {frame} : à {gap} pixels du marcheur");
        // Environ 26° de haut et trois fois moins de large, plus la marge.
        let size = shown.size();
        assert!((230.0..340.0).contains(&size.y), "image {frame} : {size}");
        assert!(size.x < 0.75 * size.y, "image {frame} : {size}");
    }
    // La photo qu'on prépare est montrée telle qu'elle sera.
    w.key(Key::S);
    w.frames(3);
    assert_eq!(frame_shown(&w), None, "aperçu de la photo");
    w.key(Key::Escape);
    w.frames(3);
    assert!(frame_shown(&w).is_some());
    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click("Un instant", "Briefly");
    w.frames(3);
    assert_eq!(frame_shown(&w), None);
    drop(w);
    let mut w = Window::new(SIZE, 1.0);
    w.app.config_dir = config;
    w.app.restore();
    w.click("Paramètres", "Settings");
    w.frames(3);
    let on = |w: &Window, fr: &str, en: &str| w.is_on(fr, en);
    assert!(on(&w, "Un instant", "Briefly") && !on(&w, "Toujours", "Always"));
}

/// Vu de très loin et du dessus, chacun est debout sur la petite planète : le cadre penche avec lui.
#[test]
fn the_frame_leans_with_the_subject() {
    let mut w = open_at(45);
    follow_walker(&mut w);
    std::thread::sleep(Duration::from_millis(1700));
    w.wheel(on_screen(&w), -14.0);
    // Une fois la vue inclinée vers le sol, le marcheur est couché sur le côté de l'image.
    w.click("Sujet", "Subject");
    let picture = w.rect("360", "360");
    w.drag(picture.center(), picture.center() - vec2(0.0, 340.0));
    w.drag(picture.center(), picture.center() + vec2(330.0, 0.0));
    w.frames(3);
    let (there, shown) = (
        on_screen(&w) - picture.center(),
        frame_shown(&w).expect("cadre"),
    );
    assert!(there.x.abs() > 2.0 * there.y.abs(), "marcheur en {there}");
    assert!(shown.width() > 1.3 * shown.height(), "{shown}");
}

#[test]
fn a_double_click_only_recentres() {
    let mut w = open_at(45);
    w.drag(on_screen(&w), on_screen(&w) + vec2(80.0, 0.0));
    let at = on_screen(&w);
    for _ in 0..2 {
        w.press(at, true);
        w.press(at, false);
    }
    w.frames(80);
    std::thread::sleep(Duration::from_millis(800));
    w.frames(5);
    assert_eq!(w.session().shot.subject, None);
    assert_eq!(w.session().framing(), Default::default());
}

#[test]
fn a_click_that_only_closes_something_follows_nobody() {
    let mut w = open_at(20);
    w.key(Key::K);
    w.pause_at(70);
    w.drag(on_screen(&w), on_screen(&w) + vec2(80.0, 0.0));
    w.key(Key::K);
    w.pause_at(45);
    let before = w.session().shot.clone();
    let ignored = |w: &mut Window| {
        wait_and_see(w);
        assert_eq!(w.session().shot, before);
        assert_eq!(w.app.notice_text(), None);
    };

    w.click("Transition", "Transition");
    w.frames(3);
    assert!(w.find("Coupe nette", "Cut").is_some());
    w.click_at(on_screen(&w));
    ignored(&mut w);
    assert!(w.find("Coupe nette", "Cut").is_none());

    w.key_with(Key::E, Modifiers::COMMAND);
    w.frames(3);
    w.click("Nom", "Name");
    w.frames(3);
    assert!(w.ctx.text_edit_focused());
    w.click_at(on_screen(&w));
    ignored(&mut w);
    assert!(!w.ctx.text_edit_focused());

    w.click("Paramètres", "Settings");
    w.frames(3);
    w.click("Couper le son : M", "Mute : M");
    w.frames(3);
    w.click_at(on_screen(&w));
    ignored(&mut w);
}

#[test]
fn undo_right_after_a_click_cancels_the_click() {
    let mut w = open_at(45);
    w.key(Key::P);
    let before = w.session().shot.clone();
    assert!(before.fish);
    w.click_at(on_screen(&w));
    w.key_with(Key::Z, Modifiers::COMMAND);
    wait_and_see(&mut w);
    assert_eq!(w.session().shot, before);
}

#[test]
fn a_click_says_that_it_removes_points() {
    let mut w = open_at(70);
    w.key(Key::K);
    w.pause_at(12);
    let before = w.session().shot.clone();
    w.click_at(on_screen(&w));
    w.until("reconnu", |w| w.session().shot.subject.is_some());
    let text = w.app.notice_text().unwrap_or_default();
    assert!(
        text.contains("retirés") || text.contains("removed"),
        "{text}"
    );
    w.frames(2);
    w.click("Annuler", "Undo");
    assert_eq!(w.session().shot, before);
    w.frames(2);
    assert_eq!(w.app.notice_text(), None);
}

#[test]
fn dragging_keeps_the_person_and_the_button_centres_again() {
    let mut w = open_at(45);
    follow_walker(&mut w);
    w.drag(on_screen(&w), on_screen(&w) + vec2(150.0, 0.0));
    let shift = off_centre(&w);
    assert!(shift > 8.0, "{shift}");
    w.pause_at(80);
    assert!((off_centre(&w) - shift).abs() < 2.0, "le décalage reste");
    w.click("Sujet", "Subject");
    assert_eq!(w.session().framing().follow, Follow::Nothing);
    w.click("Sujet", "Subject");
    assert!(off_centre(&w) < 2.0);
    let shown = w.session().view().cam_from_view;
    w.click("Ne plus suivre ce sujet", "Stop following this subject");
    let moved = w.session().view().cam_from_view.angle_between(shown);
    assert!(moved.to_degrees() < 0.2);
    assert_eq!(w.session().shot.subject, None);
    w.frames(2);
    assert!(w.find("Sujet", "Subject").is_none());
}

#[test]
fn every_button_fits_in_the_smallest_window() {
    let [width, height] = SMALLEST.map(|v| v as u32);
    // « Sujet 99 % », pendant le calcul, prend 40 points de plus que « Sujet ».
    let mut w = Window::open((width - 40, height), 1.0, &walk());
    w.pause_at(45);
    follow_walker(&mut w);
    w.key(Key::K);
    w.pause_at(80);
    w.key(Key::K);
    w.frames(3);
    let row = w.rect("Transition", "Transition").center().y;
    let in_row = |b: &&(String, Rect, bool)| (b.1.center().y - row).abs() < 10.0;
    let mut buttons: Vec<_> = w.widgets.iter().filter(in_row).collect();
    buttons.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    // L'heure est annoncée deux fois, au même endroit.
    buttons.dedup_by(|a, b| a.0 == b.0);
    assert!(buttons.len() >= 11, "{buttons:?}");
    for pair in buttons.windows(2) {
        let [(left, a, _), (right, b, _)] = [pair[0], pair[1]];
        assert!(a.right() <= b.left(), "« {left} » touche « {right} »");
    }
}

#[test]
fn a_spot_that_is_not_recognised_can_be_followed_anyway() {
    let data = fresh_dir("quand-meme");
    let mut w = open_with(&data);
    w.pause_at(45);
    let sky = w.rect("360", "360").center_top() + vec2(-300.0, 40.0);
    w.click_at(sky);
    w.until("message", |w| w.app.notice_text().is_some());
    assert_eq!(w.session().shot.subject, None);
    w.frames(2);
    w.click("Suivre cet endroit quand même", "Follow this spot anyway");
    w.until("endroit suivi", |w| w.session().shot.subject.is_some());
    assert_eq!(w.app.notice_text(), None);
    // Interrompu, le suivi reprend sans chercher ce qu'il y a là.
    assert!(!followed(&w));
    drop(w);
    let mut w = open_with(&data);
    w.until("suivi repris", followed);
    assert_eq!(w.app.notice_text(), None);
}

/// Réglages gardés au milieu d'un suivi qui ne pourra pas reprendre : là où le sujet a été vu, il
/// n'y a que le ciel.
fn cut_short_for_good(name: &str) -> PathBuf {
    let data = fresh_dir(name);
    let clip = probe(&walk()).unwrap();
    let sky = turned([150.0, 40.0]) * Vec3::Z;
    let mut shot = Shot::new(clip.frames);
    shot.subject = Some(Subject::new(clip.frames).with(&[(10, Some(Place::point(sky)))]));
    shot.base.follow = Follow::Subject;
    project::save(&data, &clip, &shot).unwrap();
    data
}

#[test]
fn a_follow_that_cannot_resume_is_said_once() {
    let mut w = open_with(&cut_short_for_good("sans-reprise"));
    w.until("message", |w| w.app.notice_text().is_some());
    let text = w.app.notice_text().unwrap();
    assert!(
        text.contains("Cliquez de nouveau") || text.contains("Click it again"),
        "{text}"
    );
    w.frames(2);
    w.click("Fermer", "Close");
    wait_and_see(&mut w);
    assert_eq!(w.app.notice_text(), None);
}

#[test]
fn a_waiting_export_is_dropped_when_following_fails() {
    let data = cut_short_for_good("export-sans-reprise");
    let asked = |i: usize| {
        let mut w = open_with(&data);
        w.app.video_dir = fresh_dir(&format!("export-abandonne{i}"));
        w.key_with(Key::E, Modifiers::COMMAND);
        w.click("Lancer l'export", "Start export");
        w.frame();
        let waits = ["Suivi du sujet :", "Following the subject :"];
        let shown = |name: &String| waits.iter().any(|text| name.starts_with(text));
        w.widgets.iter().any(|(name, ..)| shown(name)).then_some(w)
    };
    // L'échec vient vite : sur un ordinateur chargé, il précède parfois le clic.
    let mut w = (0..20).find_map(asked).expect("export en attente");
    w.until("message", |w| w.app.notice_text().is_some());
    let text = w.app.notice_text().unwrap();
    assert!(
        text.contains("pas été lancé") || text.contains("not started"),
        "{text}"
    );
    w.frames(20);
    assert!(is_empty(&w.app.video_dir));
}

#[test]
fn a_subject_gone_for_good_is_said() {
    let data = fresh_dir("perdu");
    let clip = probe(&walk()).unwrap();
    let seen = |step: usize| (step < 5).then(|| Place::point(truth(step as u32 * STEP)));
    let path: Vec<_> = (0..30).map(|step| (step, seen(step))).collect();
    let mut shot = Shot::new(clip.frames);
    shot.subject = Some(Subject::new(clip.frames).with(&path));
    shot.base.follow = Follow::Subject;
    project::save(&data, &clip, &shot).unwrap();
    let mut w = open_with(&data);
    let mut said = |frame| {
        w.pause_at(frame);
        w.frame();
        let text = "Perdu de vue. Cliquez dessus s'il réapparaît.";
        w.find(text, "Out of sight. Click it again if it comes back.")
            .is_some()
    };
    assert!(!said(9) && said(80));
}

#[test]
fn a_search_cut_short_resumes_by_itself() {
    let data = fresh_dir("reprise");
    let mut w = open_with(&data);
    w.pause_at(45);
    w.click_at(on_screen(&w));
    w.until("reconnu", |w| w.session().shot.subject.is_some());
    w.key_with(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.session().shot.subject, None);
    w.frames(30);
    w.key_with(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT);
    assert!(w.session().shot.subject.is_some() && !followed(&w));
    drop(w);
    let mut w = open_with(&data);
    assert!(!followed(&w));
    w.until("suivi repris", followed);
    for frame in [3, 85] {
        w.pause_at(frame);
        assert!(off_centre(&w) < 2.0, "image {frame} : {}", off_centre(&w));
    }
}

fn waiting_export(dir: &Path) -> Window {
    let mut w = open_at(45);
    w.app.video_dir = dir.to_owned();
    w.click_at(on_screen(&w));
    w.until("reconnu", |w| w.session().shot.subject.is_some());
    assert!(!followed(&w));
    w.key_with(Key::E, Modifiers::COMMAND);
    w.click("Lancer l'export", "Start export");
    w.frames(2);
    assert!(w.find("Annuler l'export", "Cancel export").is_some());
    w
}

fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).unwrap().next().is_none()
}

#[test]
fn a_waiting_export_is_not_lost_by_closing_a_minimised_window() {
    let dir = fresh_dir("export-attend-ferme");
    let mut w = waiting_export(&dir);
    assert!(is_empty(&dir));
    w.close = true;
    let start = Instant::now();
    while w.hidden_frame().contains(&ViewportCommand::CancelClose) {
        assert!(start.elapsed() < Duration::from_secs(60), "export bloqué");
    }
    assert!(dir.join("marche_lec360.mp4").exists());
}

#[test]
fn opening_another_clip_says_the_waiting_export_is_dropped() {
    let dir = fresh_dir("export-attend-autre");
    let mut w = waiting_export(&dir);
    w.app.open(&w.ctx.clone(), &clip30());
    w.until("autre clip", |w| {
        w.session().clip.path == clip30() && w.app.is_ready()
    });
    let text = w.app.notice_text().unwrap_or_default();
    assert!(
        text.contains("pas été lancé") || text.contains("not started"),
        "{text}"
    );
    assert!(w.find("Annuler l'export", "Cancel export").is_none());
    assert!(is_empty(&dir));
}

/// Attend la fin de l'export. Au début comme à la fin, la veste rouge est au milieu.
fn red_is_exported(w: &mut Window, dir: &Path) {
    w.until("export fini", |w| {
        let text = w.app.notice_text().unwrap_or_default();
        text.contains("marche_lec360.mp4")
    });
    let video = dir.join("marche_lec360.mp4");
    for frame in [3, 85] {
        let png = dir.join(format!("{frame}.png"));
        let select = format!("select=eq(n\\,{frame})");
        ffmpeg(&[
            "-i",
            video.to_str().unwrap(),
            "-vf",
            &select,
            "-frames:v",
            "1",
            png.to_str().unwrap(),
        ]);
        let image = image::open(png).unwrap();
        assert_eq!(framed(&image.to_rgba8()), None, "cadre exporté");
        let image = image.to_rgb8();
        let red = image.enumerate_pixels().filter(|(.., p)| {
            let [r, g, b] = p.0.map(i32::from);
            r > 90 && r > 2 * g && r > 2 * b
        });
        let (sum, n) = red.fold((0, 0), |(sum, n), (x, ..)| (sum + x, n + 1));
        assert!(n > 500, "image {frame} : personne");
        let x = sum as f32 / n as f32 / image.width() as f32;
        assert!((x - 0.5).abs() < 0.02, "image {frame} : à {x}");
    }
}

/// L'export demandé juste après le clic attend la fin du suivi, puis part tout seul. Ce qu'on fait
/// en attendant n'y change rien.
#[test]
fn an_export_waits_for_the_whole_path() {
    let dir = fresh_dir("export-sujet");
    let mut w = waiting_export(&dir);
    w.drag(on_screen(&w), on_screen(&w) + vec2(250.0, 0.0));
    for _ in 0..2 {
        w.key_with(Key::Z, Modifiers::COMMAND);
    }
    assert_eq!(w.session().shot.subject, None);
    red_is_exported(&mut w, &dir);
}

#[test]
fn a_waiting_export_goes_before_someone_else() {
    let dir = fresh_dir("export-puis-autre");
    let mut w = open_at(45);
    w.app.video_dir = dir.clone();
    let other = walk_turn(45).conjugate() * turned(STANDING) * Vec3::Z;
    // Déjà au milieu : la vue ne glissera pas pendant le second clic.
    let picture = w.rect("360", "360");
    w.drag(on_screen(&w), picture.center());
    w.click_at(on_screen(&w));
    w.until("reconnu", |w| w.session().shot.subject.is_some());
    let p = w.session().view().point(other);
    w.click_at(picture.center() + vec2(p.x, p.y) * picture.width() / 2.0);
    w.key_with(Key::E, Modifiers::COMMAND);
    w.click("Lancer l'export", "Start export");
    red_is_exported(&mut w, &dir);
    w.until("l'autre est suivi", followed);
    let ahead = w.session().view().cam_from_view * Vec3::Z;
    let gap = ahead.angle_between(other).to_degrees();
    assert!(gap < 3.0, "à {gap}° du second");
}
