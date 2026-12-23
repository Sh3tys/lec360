//! Le suivi en arrière-plan, sur un clip où quelqu'un marche pendant que la caméra tourne.

mod common;

use common::*;
use glam::Vec3;
use lec360::gpmf;
use lec360::hunt::{Hunt, News, Order};
use lec360::orientation::Track;
use lec360::probe::probe;
use lec360::pursuit::Place;
use lec360::subject::{STEP, Subject};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn truth(frame: u32) -> Vec3 {
    walk_turn(frame).conjugate() * turned(walker(frame).at) * Vec3::Z
}

fn order(frame: u32, trim: (u32, u32)) -> Order {
    let clip = probe(&walk()).unwrap();
    let raw = gpmf::load(&clip).unwrap().unwrap();
    let track = Track::build(&raw, clip.frames, clip.rate()).unwrap();
    Order {
        path: Subject::new(clip.frames),
        track: Some(Arc::new(track)),
        clip,
        frame,
        at: truth(frame),
        size: None,
        trim,
    }
}

fn hear(hunt: &mut Hunt) -> Vec<News> {
    let (start, mut all) = (Instant::now(), Vec::new());
    while hunt.running() {
        all.extend(hunt.news());
        assert!(start.elapsed() < Duration::from_secs(120), "trop long");
        std::thread::sleep(Duration::from_millis(5));
    }
    all
}

fn steps(news: &[News]) -> Vec<(usize, Option<Place>)> {
    let seen = |n: &News| match n {
        News::Seen(step, place) => Some((*step, *place)),
        _ => None,
    };
    news.iter().filter_map(seen).collect()
}

#[test]
fn the_walker_is_followed_both_ways() {
    let mut hunt = Hunt::default();
    hunt.start(order(46, (0, WALK - 1)));
    let news = hear(&mut hunt);
    let News::Found(place) = &news[0] else {
        panic!("{:?}", news[0])
    };
    assert!(place.at.angle_between(truth(45)).to_degrees() < 2.0);
    assert!(
        (20.0..32.0).contains(&place.size.y.to_degrees()),
        "{place:?}"
    );
    let steps = steps(&news);
    for &(step, place) in &steps {
        let place = place.unwrap_or_else(|| panic!("caché au relevé {step}"));
        let gap = place.at.angle_between(truth(step as u32 * STEP));
        assert!(gap.to_degrees() < 2.0, "relevé {step} : {gap}");
        let tall = place.size.y.to_degrees();
        assert!(
            (20.0..32.0).contains(&tall),
            "relevé {step} : {tall}° de haut"
        );
    }
    let order: Vec<_> = steps.iter().map(|s| s.0).collect();
    let expected: Vec<_> = (16..30).chain((0..15).rev()).collect();
    assert_eq!(order, expected);
}

#[test]
fn the_kept_part_comes_first() {
    let mut hunt = Hunt::default();
    hunt.start(order(42, (42, 45)));
    let steps: Vec<_> = steps(&hear(&mut hunt)).iter().map(|s| s.0).collect();
    // Neuf relevés de plus de chaque côté, pour le lissage ; le reste du clip ensuite.
    let kept = (15..25).chain((5..14).rev());
    let expected: Vec<_> = kept.chain(25..30).chain((0..5).rev()).collect();
    assert_eq!(steps, expected);
}

#[test]
fn the_known_part_is_left_alone() {
    let mut order = order(60, (0, WALK - 1));
    let known: Vec<_> = (0..4).map(|i| (i, Some(Place::point(Vec3::Z)))).collect();
    order.path = order.path.with(&known).from_here(20, None);
    let mut hunt = Hunt::default();
    hunt.start(order);
    let steps: Vec<_> = steps(&hear(&mut hunt)).iter().map(|s| s.0).collect();
    // Une seconde, soit dix relevés, pour passer de l'un à l'autre.
    let expected: Vec<_> = (21..30).chain((14..20).rev()).collect();
    assert_eq!(steps, expected);
}

#[test]
fn nothing_there_is_said_and_can_be_followed_anyway() {
    let sky = |size| Order {
        at: turned([150.0, 40.0]) * Vec3::Z,
        size,
        ..order(0, (0, WALK - 1))
    };
    let mut hunt = Hunt::default();
    hunt.start(sky(None));
    let news = hear(&mut hunt);
    assert!(matches!(news[..], [News::Nothing]), "{news:?}");
    hunt.start(sky(Some(12.0)));
    let news = hear(&mut hunt);
    assert!(matches!(news[0], News::Found(_)), "{news:?}");
    assert_eq!(steps(&news).len(), 29);
}

#[test]
fn it_stops_at_once_and_starts_again() {
    let mut hunt = Hunt::default();
    for _ in 0..3 {
        hunt.start(order(0, (0, WALK - 1)));
        std::thread::sleep(Duration::from_millis(300));
    }
    let start = Instant::now();
    assert!(matches!(hear(&mut hunt)[0], News::Found(_)));
    let whole = start.elapsed();
    hunt.start(order(0, (0, WALK - 1)));
    std::thread::sleep(Duration::from_millis(400));
    let start = Instant::now();
    hunt.stop();
    let waited = start.elapsed();
    assert!(!hunt.running() && hunt.news().is_empty());
    // Sans carte graphique, une seule étape peut déjà prendre plusieurs secondes.
    let limit = Duration::from_secs(3).max(whole / 2);
    assert!(waited < limit, "{waited:?} sur {whole:?}");
}

#[test]
fn an_unreadable_clip_is_said() {
    let mut order = order(0, (0, WALK - 1));
    order.clip.path = "/nulle/part.360".into();
    let mut hunt = Hunt::default();
    hunt.start(order);
    let news = hear(&mut hunt);
    assert!(matches!(news[..], [News::Unreadable]), "{news:?}");
}

/// Fin du fichier illisible : le sujet n'y est pas, et on n'y revient pas sans cesse.
#[test]
fn every_step_gets_an_answer_even_unreadable() {
    let whole = fake_360(&shared_dir(), "clip210.360", 210);
    let clip = probe(&damaged(&whole, "fin", &[0, 1], 15..210)).unwrap();
    let mut hunt = Hunt::default();
    hunt.start(Order {
        path: Subject::new(clip.frames),
        track: None,
        clip,
        frame: 0,
        at: Vec3::Z,
        size: Some(12.0),
        trim: (0, 209),
    });
    let answers = steps(&hear(&mut hunt));
    for step in 1..70 {
        let last = answers.iter().rfind(|a| a.0 == step);
        let (_, seen) = last.unwrap_or_else(|| panic!("rien pour le relevé {step}"));
        assert!(step < 69 || seen.is_none(), "vu dans une image illisible");
    }
}

/// Carte retirée pendant le calcul : le sujet n'est pas caché, il faudra reprendre.
#[test]
fn a_clip_that_disappears_is_said() {
    let copy = fresh_dir("disparu").join("clip.360");
    std::fs::copy(walk(), &copy).unwrap();
    let mut order = order(46, (0, WALK - 1));
    order.clip.path = copy.clone();
    let mut hunt = Hunt::default();
    hunt.start(order);
    let mut news = Vec::new();
    while news.is_empty() {
        news.extend(hunt.news());
        std::thread::sleep(Duration::from_millis(5));
    }
    std::fs::File::create(&copy).unwrap();
    news.extend(hear(&mut hunt));
    assert!(matches!(news.last(), Some(News::Unreadable)), "{news:?}");
    let answers = steps(&news);
    assert!(
        answers.iter().all(|(_, seen)| seen.is_some()),
        "{answers:?}"
    );
}
