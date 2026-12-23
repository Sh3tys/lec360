//! Reconnaître et suivre quelqu'un, sur des personnages dessinés.

mod common;

use common::{BLUE, Clothes, RED, Someone, YELLOW, scene, turned};
use glam::{Quat, Vec3};
use lec360::layout::Mode;
use lec360::nets::{Nets, PERSON};
use lec360::pursuit::{Eye, Place, Seen, Tracker, pick};

fn eye() -> Eye {
    Eye::new(Mode::Max5k6.layout()).unwrap()
}
fn someone(at: [f32; 2], tall: f32, clothes: Clothes) -> Someone {
    Someone {
        at,
        tall,
        clothes,
        stride: 0.3,
    }
}
fn show(eye: &mut Eye, people: &[Someone]) {
    eye.show(&scene(Quat::IDENTITY, people, |_| None), Quat::IDENTITY);
}
fn towards(at: [f32; 2]) -> Vec3 {
    turned(at) * Vec3::Z
}
fn off(place: Place, who: &Someone) -> f32 {
    place.at.angle_between(towards(who.at)).to_degrees()
}

#[test]
fn a_click_finds_the_person_under_it() {
    let (nets, mut eye) = (Nets::load().unwrap(), eye());
    let people = [
        someone([20.0, -5.0], 60.0, RED),
        someone([70.0, -2.0], 9.0, YELLOW),
        someone([180.0, -8.0], 30.0, BLUE),
        someone([-90.0, -6.0], 25.0, YELLOW),
    ];
    show(&mut eye, &people);
    for who in &people {
        for shift in [0.0, 0.25] {
            let at = [who.at[0], who.at[1] + who.tall * shift];
            let (kind, place) = pick(&nets, &mut eye, towards(at)).expect("quelqu'un");
            assert_eq!(kind, PERSON);
            assert!(off(place, who) < who.tall * 0.08, "{at:?} : {place:?}");
            let tall = place.size.y.to_degrees() / who.tall;
            assert!((0.85..1.15).contains(&tall), "{at:?} : {tall}");
        }
    }
    for empty in [[-30.0, 40.0], [-30.0, -60.0], [120.0, 0.0]] {
        assert_eq!(pick(&nets, &mut eye, towards(empty)), None, "{empty:?}");
    }
}

/// Suit `who(i)` pendant `steps` pas ; `level_from_cam` : comment la caméra tourne.
fn follow(
    steps: usize,
    level_from_cam: impl Fn(usize) -> Quat,
    people: impl Fn(usize) -> Vec<Someone>,
    things: impl Fn(usize, Vec3) -> Option<Vec3> + Sync,
    start: impl Fn(&Nets, &mut Eye) -> (Option<usize>, Place),
) -> Vec<Seen> {
    let (nets, mut eye) = (Nets::load().unwrap(), eye());
    let show = |eye: &mut Eye, i: usize| {
        let turn = level_from_cam(i);
        let image = scene(turn, &people(i), |d| things(i, d));
        eye.show(&image, turn.conjugate());
    };
    show(&mut eye, 0);
    let (kind, place) = start(&nets, &mut eye);
    let mut tracker = Tracker::new(&nets, &mut eye, kind, place);
    (1..steps)
        .map(|i| {
            show(&mut eye, i);
            tracker.step(&mut eye)
        })
        .collect()
}

#[test]
fn the_person_is_followed_all_around_the_camera() {
    let who = |i: usize| Someone {
        stride: (i as f32 * 0.8).sin().abs(),
        ..someone([i as f32 * 6.0, -4.0], 26.0, RED)
    };
    let seen = follow(
        31,
        |i| turned([i as f32 * -9.0, 6.0]),
        |i| vec![who(i), someone([88.0, -3.0], 20.0, BLUE)],
        |_, _| None,
        |nets, eye| {
            let (kind, place) = pick(nets, eye, towards([0.0, 0.0])).unwrap();
            (Some(kind), place)
        },
    );
    for (i, seen) in seen.iter().enumerate() {
        let Seen::At(place) = seen else {
            panic!("perdu au pas {i} : {seen:?}")
        };
        assert!(off(*place, &who(i + 1)) < 2.0, "pas {i} : {place:?}");
    }
}

#[test]
fn the_right_person_is_found_again() {
    let red = |i: usize| match i {
        0..16 => Some(someone([i as f32, -4.0], 26.0, RED)),
        24.. => Some(someone([40.0, -4.0], 26.0, RED)),
        _ => None,
    };
    let blue = someone([-12.0, -4.0], 25.0, BLUE);
    let seen = follow(
        36,
        |_| Quat::IDENTITY,
        |i| red(i).into_iter().chain([blue]).collect(),
        |_, _| None,
        |nets, eye| {
            let (kind, place) = pick(nets, eye, towards([0.0, 0.0])).unwrap();
            (Some(kind), place)
        },
    );
    for (i, seen) in seen.iter().enumerate() {
        match (seen, red(i + 1)) {
            (Seen::At(place), Some(who)) => assert!(off(*place, &who) < 2.0, "pas {i}"),
            (Seen::At(place), None) => panic!("quelqu'un d'autre au pas {i} : {place:?}"),
            _ => {}
        }
    }
    assert!(seen[..14].iter().all(|s| matches!(s, Seen::At(_))));
    assert!(matches!(seen.last(), Some(Seen::At(_))), "{seen:?}");
}

/// Quelqu'un d'autre arrive là où le sujet vient de disparaître : seule son allure le trahit.
#[test]
fn a_newcomer_is_not_mistaken_for_the_person() {
    let yellow = |i: usize| match i {
        0..16 => Some(someone([i as f32, -4.0], 26.0, YELLOW)),
        30.. => Some(someone([50.0, -4.0], 26.0, YELLOW)),
        _ => None,
    };
    let black = |i: usize| (i >= 18).then(|| someone([17.0, -4.0], 26.0, [[0.05; 3]; 2]));
    let seen = follow(
        42,
        |_| Quat::IDENTITY,
        |i| yellow(i).into_iter().chain(black(i)).collect(),
        |_, _| None,
        |nets, eye| {
            let (kind, place) = pick(nets, eye, towards([0.0, 0.0])).unwrap();
            (Some(kind), place)
        },
    );
    for (i, seen) in seen.iter().enumerate() {
        if let Seen::At(place) = seen {
            let gap = yellow(i + 1).map(|who| off(*place, &who));
            assert!(gap.is_some_and(|gap| gap < 2.0), "pas {i} : {place:?}");
        }
    }
    assert!(matches!(seen.last(), Some(Seen::At(_))), "{seen:?}");
}

#[test]
fn an_unknown_thing_is_followed_by_its_look() {
    // Une borne rayée, que le repérage ne connaît pas.
    let at = |i: usize| [30.0 + i as f32 * 1.5, 4.0];
    let post = move |i: usize, d: Vec3| {
        let p = turned(at(i)).conjugate() * d;
        let p = p.truncate() / p.z.max(1e-3) / 0.07;
        let inside = p.x.abs() < 0.5 && p.y.abs() < 1.0;
        let stripe = (p.y * 6.0 + p.x * 3.0).rem_euclid(2.0) < 1.0;
        let colour = if stripe { [0.9, 0.3, 0.1] } else { [0.95; 3] };
        inside.then(|| Vec3::from(colour))
    };
    let seen = follow(
        20,
        |_| Quat::IDENTITY,
        |_| vec![],
        post,
        |nets, eye| {
            assert_eq!(pick(nets, eye, towards(at(0))), None);
            let size = glam::Vec2::splat(8f32.to_radians());
            (
                None,
                Place {
                    at: towards(at(0)),
                    size,
                },
            )
        },
    );
    for (i, seen) in seen.iter().enumerate() {
        let Seen::At(place) = seen else {
            panic!("perdu au pas {i}")
        };
        let gap = place.at.angle_between(towards(at(i + 1))).to_degrees();
        assert!(gap < 1.5, "pas {i} : {gap}");
    }
}
