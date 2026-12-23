//! Cadrage choisi par l'utilisateur, points de cadrage et découpe.

use crate::orientation::{Motion, Track};
use crate::subject::{self, angles};
use glam::{EulerRot, Quat};
use serde::{Deserialize, Serialize};

pub const FOV_RANGE: std::ops::RangeInclusive<f32> = 40.0..=320.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub enum Follow {
    Nothing,
    Camera,
    Subject,
}

/// `false`, `true` ou un mot : les réglages d'avant le suivi d'un sujet se relisent.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Stored {
    Camera(bool),
    Other(String),
}

impl From<Stored> for Follow {
    fn from(s: Stored) -> Follow {
        match s {
            Stored::Camera(false) => Follow::Nothing,
            Stored::Camera(true) => Follow::Camera,
            Stored::Other(_) => Follow::Subject,
        }
    }
}

impl From<Follow> for Stored {
    fn from(f: Follow) -> Stored {
        match f {
            Follow::Nothing => Stored::Camera(false),
            Follow::Camera => Stored::Camera(true),
            Follow::Subject => Stored::Other("subject".into()),
        }
    }
}

/// Direction regardée, en degrés, à partir de ce que la vue accompagne : 0, 0 = le sujet au
/// centre ou, sans sujet, devant et à l'horizon.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Framing {
    /// Positif vers la droite.
    pub yaw: f32,
    /// Positif vers le haut.
    pub pitch: f32,
    pub roll: f32,
    /// Champ de vision sur le grand côté de l'image.
    pub fov: f32,
    pub follow: Follow,
}

impl Default for Framing {
    fn default() -> Self {
        Framing {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            fov: 100.0,
            follow: Follow::Camera,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Curve {
    #[default]
    Smooth,
    Steady,
    Faster,
    Slower,
    Swift,
    Cut,
}

impl Curve {
    pub const ALL: [Curve; 6] = [
        Curve::Smooth,
        Curve::Steady,
        Curve::Faster,
        Curve::Slower,
        Curve::Swift,
        Curve::Cut,
    ];

    pub fn at(self, t: f32) -> f32 {
        let left = 1.0 - t;
        match self {
            Curve::Smooth => t * t * (3.0 - 2.0 * t),
            Curve::Steady => t,
            Curve::Faster => t * t,
            Curve::Slower => 1.0 - left * left,
            Curve::Swift if t < 0.5 => 16.0 * t.powi(5),
            Curve::Swift => 1.0 - 16.0 * left.powi(5),
            Curve::Cut => t.floor(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyframe {
    pub frame: u32,
    pub framing: Framing,
    #[serde(default)]
    pub curve: Curve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Aspect {
    Wide16x9,
    Tall9x16,
    Square,
    Portrait4x5,
}

impl Aspect {
    pub const ALL: [Aspect; 4] = [
        Aspect::Wide16x9,
        Aspect::Tall9x16,
        Aspect::Square,
        Aspect::Portrait4x5,
    ];

    /// Dimensions paires dont le petit côté vaut `short`.
    pub fn size(self, short: f32) -> (u32, u32) {
        let (w, h) = self.ratio();
        let unit = short / w.min(h) as f32;
        let even = |n: u32| (n as f32 * unit / 2.0).round() as u32 * 2;
        (even(w), even(h))
    }

    pub fn ratio(self) -> (u32, u32) {
        match self {
            Aspect::Wide16x9 => (16, 9),
            Aspect::Tall9x16 => (9, 16),
            Aspect::Square => (1, 1),
            Aspect::Portrait4x5 => (4, 5),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    /// Cadrage de tout le clip tant qu'il n'y a pas de point.
    pub base: Framing,
    /// Triés par image, une seule entrée par image.
    pub keyframes: Vec<Keyframe>,
    pub horizon: bool,
    pub stabilise: bool,
    /// Première et dernière image gardées, incluses.
    pub trim: (u32, u32),
    pub aspect: Aspect,
    #[serde(default)]
    pub fish: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<subject::Subject>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub cam_from_view: Quat,
    pub fov: f32,
    pub fish: f32,
}

impl Shot {
    pub fn new(frames: u32) -> Shot {
        Shot {
            base: Framing::default(),
            keyframes: Vec::new(),
            horizon: true,
            stabilise: true,
            trim: (0, frames.saturating_sub(1)),
            aspect: Aspect::Wide16x9,
            fish: false,
            subject: None,
        }
    }

    pub fn framing_at(&self, track: Option<&Track>, frame: u32) -> Framing {
        let next = self.keyframes.partition_point(|k| k.frame <= frame);
        let before = next.checked_sub(1).map(|i| self.keyframes[i]);
        match (before, self.keyframes.get(next)) {
            (None, None) => self.base,
            (Some(a), _) if a.frame == frame => a.framing,
            (Some(k), None) => k.framing,
            (None, Some(k)) => k.framing,
            (Some(a), Some(b)) => {
                let long = b.frame - a.frame;
                let s = a.curve.at((frame - a.frame) as f32 / long as f32);
                // Chemin de l'un à l'autre, en degrés. Il change si un seul des deux suit le sujet.
                let way = |frame| {
                    let from = with_follow(&a.framing, self, track, frame, b.framing.follow);
                    wrap(b.framing.yaw - from.yaw)
                };
                // Le côté le plus court à mi-chemin sert pour tout le mouvement, même si le sujet
                // passe derrière ou si on en fait le tour.
                let stride = (long / 64).max(15);
                let mut at = a.frame + long / 2;
                let mut turn = way(at);
                while at != frame {
                    at = frame.clamp(at.saturating_sub(stride), at + stride);
                    turn += wrap(way(at) - turn);
                }
                Framing {
                    yaw: wrap(b.framing.yaw - turn * (1.0 - s)),
                    ..self.between(track, frame, &a.framing, &b.framing, s)
                }
            }
        }
    }

    pub fn between(
        &self,
        track: Option<&Track>,
        frame: u32,
        from: &Framing,
        to: &Framing,
        s: f32,
    ) -> Framing {
        // Un cadrage suivi et un cadrage fixe se comparent dans le même repère, à cette image.
        let from = with_follow(from, self, track, frame, to.follow);
        // Angle par angle plutôt qu'en quaternions : l'horizon reste droit en chemin.
        Framing {
            yaw: wrap(from.yaw + wrap(to.yaw - from.yaw) * s),
            pitch: from.pitch + (to.pitch - from.pitch) * s,
            roll: wrap(from.roll + wrap(to.roll - from.roll) * s),
            fov: fov(reach(from.fov).powf(1.0 - s) * reach(to.fov).powf(s)),
            follow: to.follow,
        }
    }

    pub fn follows_subject(&self) -> bool {
        let mut framings = self.keyframes.iter().map(|k| k.framing.follow);
        let base = self.keyframes.is_empty() && self.base.follow == Follow::Subject;
        base || framings.any(|f| f == Follow::Subject)
    }

    /// Part du trajet déjà connue dans la partie gardée, si la vue s'en sert et qu'il en manque.
    pub fn still_following(&self) -> Option<f32> {
        let done = self.subject.as_ref()?.done(self.trim);
        (self.follows_subject() && done < 1.0).then_some(done)
    }

    /// `trial` remplace le cadrage enregistré, pour essayer une vue sans rien poser.
    pub fn view(&self, track: Option<&Track>, frame: u32, trial: Option<&Framing>) -> View {
        let f = trial
            .copied()
            .unwrap_or_else(|| self.framing_at(track, frame));
        let cam_from_world = track.map_or(Quat::IDENTITY, |t| t.world_from_cam(frame).conjugate());
        let (world_from_ref, origin) = self.reference(track, frame, f.follow);
        View {
            cam_from_view: (cam_from_world * world_from_ref * rotation(&f, origin)).normalize(),
            fov: f.fov,
            fish: self.fish.into(),
        }
    }

    pub fn set_keyframe(&mut self, frame: u32, framing: Framing) {
        match self.keyframes.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => self.keyframes[i].framing = framing,
            Err(i) => {
                let inside = i > 0 && i < self.keyframes.len();
                let curve = match inside {
                    true => self.keyframes[i - 1].curve,
                    false => Curve::Smooth,
                };
                let new = Keyframe {
                    frame,
                    framing,
                    curve,
                };
                self.keyframes.insert(i, new);
            }
        }
    }

    pub fn remove_keyframe(&mut self, frame: u32) {
        self.keyframes.retain(|k| k.frame != frame);
    }

    /// Monde <- repère du cadrage, et direction qui y vaut 0, 0.
    fn reference(&self, track: Option<&Track>, frame: u32, follow: Follow) -> (Quat, [f32; 2]) {
        let motion = Motion {
            horizon: self.horizon,
            stabilise: self.stabilise,
            follow: follow != Follow::Nothing,
        };
        let world_from_ref = track.map_or(Quat::IDENTITY, |t| t.reference(frame, motion));
        let subject = self.subject.as_ref();
        let aim = subject.filter(|_| follow == Follow::Subject);
        let origin = aim
            .and_then(|s| s.aim(track, frame))
            .map_or([0.0; 2], |aim| angles(world_from_ref.conjugate() * aim));
        (world_from_ref, origin)
    }
}

/// Repère du cadrage <- vue. L'origine s'ajoute angle par angle : l'horizon reste droit même à
/// côté du sujet.
fn rotation(f: &Framing, origin: [f32; 2]) -> Quat {
    let pitch = (f.pitch + origin[1]).clamp(-90.0, 90.0);
    let [yaw, pitch, roll] = [f.yaw + origin[0], pitch, f.roll].map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
}

pub(crate) fn wrap(deg: f32) -> f32 {
    (deg + 180.0).rem_euclid(360.0) - 180.0
}

/// Change ce que la vue accompagne, sans changer l'image affichée.
pub fn with_follow(
    f: &Framing,
    shot: &Shot,
    track: Option<&Track>,
    frame: u32,
    follow: Follow,
) -> Framing {
    if f.follow == follow {
        return *f;
    }
    let (old, from) = shot.reference(track, frame, f.follow);
    let (new, to) = shot.reference(track, frame, follow);
    let turned = new.conjugate() * old * rotation(f, from);
    let (yaw, pitch, roll) = turned.to_euler(EulerRot::YXZ);
    Framing {
        yaw: wrap(yaw.to_degrees() - to[0]),
        pitch: pitch.to_degrees() - to[1],
        roll: roll.to_degrees(),
        follow,
        ..*f
    }
}

/// Glisser la scène de `dx`, `dy` degrés à l'écran. La vue lâche la caméra, mais pas le sujet.
pub fn drag(
    f: &Framing,
    shot: &Shot,
    track: Option<&Track>,
    frame: u32,
    dx: f32,
    dy: f32,
) -> Framing {
    let f = match f.follow {
        Follow::Camera => with_follow(f, shot, track, frame, Follow::Nothing),
        _ => *f,
    };
    let (_, [_, origin]) = shot.reference(track, frame, f.follow);
    let (s, c) = f.roll.to_radians().sin_cos();
    Framing {
        yaw: wrap(f.yaw - (c * dx - s * dy)),
        pitch: (f.pitch + origin + s * dx + c * dy).clamp(-90.0, 90.0) - origin,
        ..f
    }
}

/// Mesure du zoom : la multiplier change l'image à peu près autant à tous les champs de vision.
fn reach(fov: f32) -> f32 {
    (fov.to_radians() / 4.0).tan()
}

fn fov(reach: f32) -> f32 {
    4.0 * reach.atan().to_degrees()
}

pub fn zoom(f: &Framing, times: f32) -> Framing {
    Framing {
        fov: fov(reach(f.fov) / times).clamp(*FOV_RANGE.start(), *FOV_RANGE.end()),
        ..*f
    }
}

#[cfg(test)]
mod tests {
    use super::Follow::*;
    use super::*;
    use crate::orientation::tests::{FPS, track, turn};
    use crate::render::projection;
    use crate::subject::STEP;
    use crate::subject::tests::{towards, walk};
    use glam::Vec3;

    fn world_aim(shot: &Shot, t: &Track, frame: u32, f: Option<&Framing>) -> Vec3 {
        t.world_from_cam(frame) * shot.view(Some(t), frame, f).cam_from_view * Vec3::Z
    }
    fn gap(a: &View, b: &View) -> f32 {
        a.cam_from_view.angle_between(b.cam_from_view).to_degrees()
    }
    fn at(s: f64) -> u32 {
        (s * FPS) as u32
    }
    fn framing(yaw: f32, pitch: f32, follow: Follow) -> Framing {
        Framing {
            yaw,
            pitch,
            follow,
            ..Framing::default()
        }
    }

    #[test]
    fn vertical_size() {
        assert_eq!(Aspect::Wide16x9.size(1080.0), (1920, 1080));
        assert_eq!(Aspect::Tall9x16.size(1080.0), (1080, 1920));
        assert_eq!(Aspect::Square.size(1440.0), (1440, 1440));
        assert_eq!(Aspect::Portrait4x5.size(2160.0), (2160, 2700));
        assert_eq!(Aspect::Wide16x9.size(1147.2), (2040, 1148));
    }

    #[test]
    fn a_new_shot_keeps_the_whole_clip_and_follows() {
        let s = Shot::new(300);
        assert_eq!(s.trim, (0, 299));
        assert!(s.horizon && s.stabilise && s.base.follow == Camera);
        assert_eq!((s.base.fov, s.aspect), (100.0, Aspect::Wide16x9));
    }

    #[test]
    fn drag_disables_follow_without_jump() {
        let (t, n) = track(8.0, turn);
        let shot = Shot::new(n);
        let start = framing(25.0, -10.0, Camera);
        let f = at(3.5);
        let after = drag(&start, &shot, Some(&t), f, 0.0, 0.0);
        assert_eq!(after.follow, Nothing);
        let d = gap(
            &shot.view(Some(&t), f, Some(&start)),
            &shot.view(Some(&t), f, Some(&after)),
        );
        assert!(d < 0.1, "saut de {d}°");
    }

    #[test]
    fn after_drag_view_stays_on_world_point() {
        let (t, n) = track(8.0, turn);
        let mut shot = Shot::new(n);
        shot.base = drag(&shot.base, &shot, Some(&t), at(2.5), 30.0, 5.0);
        let aim = world_aim(&shot, &t, at(2.5), None);
        for i in at(2.5)..n {
            assert!(
                aim.angle_between(world_aim(&shot, &t, i, None))
                    .to_degrees()
                    < 0.5
            );
        }
    }

    #[test]
    fn dragging_right_shows_what_is_on_the_left() {
        let shot = Shot::new(10);
        let f = drag(&Framing::default(), &shot, None, 0, 10.0, 4.0);
        assert!((f.yaw + 10.0).abs() < 1e-3 && (f.pitch - 4.0).abs() < 1e-3);
        // Vue penchée d'un quart de tour : glisser à droite doit suivre l'écran, pas l'horizon.
        let rolled = Framing {
            roll: 90.0,
            ..Framing::default()
        };
        let f = drag(&rolled, &shot, None, 0, 10.0, 0.0);
        assert!(f.yaw.abs() < 1e-3 && (f.pitch - 10.0).abs() < 1e-3, "{f:?}");
    }

    #[test]
    fn reenabling_follow_does_not_jump() {
        let (t, n) = track(8.0, turn);
        let shot = Shot::new(n);
        let fixed = framing(-40.0, 12.0, Nothing);
        let f = at(4.0);
        let back = with_follow(&fixed, &shot, Some(&t), f, Camera);
        assert_eq!(back.follow, Camera);
        let d = gap(
            &shot.view(Some(&t), f, Some(&fixed)),
            &shot.view(Some(&t), f, Some(&back)),
        );
        assert!(d < 0.1, "saut de {d}°");
    }

    #[test]
    fn zoom_keeps_follow_and_stays_in_range() {
        let f = Framing::default();
        assert_eq!(zoom(&f, 1.1).follow, Camera);
        assert!(zoom(&f, 1.1).fov < f.fov && zoom(&f, 0.9).fov > f.fov);
        assert_eq!(zoom(&f, 1000.0).fov, 40.0);
        assert_eq!(zoom(&f, 0.001).fov, 320.0);
    }

    fn centre_size(fov: f32) -> f32 {
        1.0 / projection(fov, 0.0).1
    }

    #[test]
    fn each_zoom_step_changes_the_picture_about_as_much() {
        let mut f = Framing {
            fov: 40.0,
            ..Framing::default()
        };
        while f.fov < 290.0 {
            let next = zoom(&f, 1.0 / 1.1);
            let shrunk = centre_size(f.fov) / centre_size(next.fov);
            let (from, to) = (f.fov, next.fov);
            // Entre l'image plate et la petite planète, ce sont surtout les bords qui changent.
            let least = if (95.0..155.0).contains(&from) {
                1.0
            } else {
                1.07
            };
            assert!((least..1.16).contains(&shrunk), "{from} -> {to} : {shrunk}");
            assert!(to - from < 14.0, "{from} -> {to}");
            f = next;
        }
        assert!(
            (centre_size(200.0) / centre_size(zoom(&framing_of(200.0), 0.5).fov) - 2.0).abs()
                < 1e-3
        );
    }

    fn framing_of(fov: f32) -> Framing {
        Framing {
            fov,
            ..Framing::default()
        }
    }

    #[test]
    fn a_long_zoom_goes_at_a_steady_pace() {
        let mut s = Shot::new(101);
        s.set_keyframe(0, framing_of(320.0));
        s.set_keyframe(100, framing_of(160.0));
        s.keyframes[0].curve = Curve::Steady;
        let size = |i| centre_size(s.framing_at(None, i).fov);
        let step = size(10) / size(0);
        for i in (10..=90).step_by(10) {
            let now = size(i + 10) / size(i);
            assert!(
                (now / step - 1.0).abs() < 0.01,
                "image {i} : {now} / {step}"
            );
        }
    }

    #[test]
    fn pitch_is_clamped() {
        let shot = Shot::new(10);
        assert_eq!(
            drag(&Framing::default(), &shot, None, 0, 0.0, 500.0).pitch,
            90.0
        );
        assert_eq!(
            drag(&Framing::default(), &shot, None, 0, 0.0, -500.0).pitch,
            -90.0
        );
    }

    #[test]
    fn keyframes_are_sorted_and_replaced() {
        let mut s = Shot::new(100);
        s.set_keyframe(50, framing(1.0, 0.0, Camera));
        s.set_keyframe(10, framing(2.0, 0.0, Camera));
        s.set_keyframe(50, framing(3.0, 0.0, Camera));
        let seen: Vec<_> = s
            .keyframes
            .iter()
            .map(|k| (k.frame, k.framing.yaw))
            .collect();
        assert_eq!(seen, [(10, 2.0), (50, 3.0)]);
        s.remove_keyframe(10);
        s.remove_keyframe(11);
        assert_eq!(s.keyframes.len(), 1);
    }

    /// Juste derrière, le plus court chemin change sans cesse de côté : la vue garde le sien.
    #[test]
    fn a_move_to_someone_behind_never_changes_side() {
        let sways = |frame: u32| 180.0 + 4.0 * (frame as f32 * 0.12).sin();
        let around = |frame: u32| frame as f32 * 1.5;
        for (name, place) in [
            ("oscille", &sways as &dyn Fn(u32) -> f32),
            ("tourne", &around),
        ] {
            let mut s = Shot::new(300);
            let there = |i: usize| Some(towards(place(i as u32 * STEP), -20.0));
            s.subject = Some(walk(None, 300, there));
            s.set_keyframe(10, framing(0.0, 0.0, Nothing));
            s.set_keyframe(290, framing(0.0, 0.0, Subject));
            for curve in Curve::ALL.into_iter().filter(|c| *c != Curve::Cut) {
                s.keyframes[0].curve = curve;
                let aim = |i: u32| s.view(None, i, None).cam_from_view * Vec3::Z;
                for i in 1..300 {
                    let step = aim(i - 1).angle_between(aim(i)).to_degrees();
                    assert!(
                        step < 5.0,
                        "{name}, {curve:?} : saut de {step}° à l'image {i}"
                    );
                }
            }
        }
    }

    #[test]
    fn keyframes_take_short_path() {
        let mut s = Shot::new(101);
        s.set_keyframe(0, framing(170.0, 0.0, Camera));
        s.set_keyframe(100, framing(-170.0, 0.0, Camera));
        assert!((s.framing_at(None, 50).yaw.abs() - 180.0).abs() < 1e-3);
        assert_eq!(s.framing_at(None, 0).yaw, 170.0);
        assert_eq!(s.framing_at(None, 100).yaw, -170.0);
    }

    #[test]
    fn outside_the_keyframes_the_nearest_one_holds() {
        let mut s = Shot::new(100);
        s.set_keyframe(20, framing(10.0, 0.0, Camera));
        s.set_keyframe(40, framing(50.0, 0.0, Nothing));
        assert_eq!(s.framing_at(None, 0), framing(10.0, 0.0, Camera));
        assert_eq!(s.framing_at(None, 99), framing(50.0, 0.0, Nothing));
    }

    #[test]
    fn moves_start_and_stop_gently() {
        let mut s = Shot::new(101);
        s.set_keyframe(0, framing(0.0, 0.0, Camera));
        s.set_keyframe(100, framing(100.0, 0.0, Camera));
        let yaw = |i| s.framing_at(None, i).yaw;
        assert!(yaw(1) < 0.1 && 100.0 - yaw(99) < 0.1);
        assert!((yaw(50) - 50.0).abs() < 1e-3);
    }

    #[test]
    fn every_transition_leaves_and_reaches_its_points() {
        for curve in Curve::ALL {
            assert_eq!([0.0, 1.0].map(|t| curve.at(t)), [0.0, 1.0], "{curve:?}");
            let way: Vec<f32> = (0..=100).map(|i| curve.at(i as f32 / 100.0)).collect();
            assert!(way.windows(2).all(|w| w[0] <= w[1]), "{curve:?} recule");
        }
    }

    #[test]
    fn transitions_do_what_they_are_called() {
        let mut s = Shot::new(101);
        s.set_keyframe(0, framing(0.0, 0.0, Camera));
        s.set_keyframe(100, framing(100.0, 0.0, Camera));
        assert_eq!(s.keyframes[0].curve, Curve::Smooth);
        let mut fifths = |curve| {
            s.keyframes[0].curve = curve;
            [0, 20, 40, 60, 80].map(|i| s.framing_at(None, i + 20).yaw - s.framing_at(None, i).yaw)
        };
        assert!(
            fifths(Curve::Steady)
                .iter()
                .all(|v| (v - 20.0).abs() < 0.01)
        );
        assert!(fifths(Curve::Faster).windows(2).all(|v| v[0] + 5.0 < v[1]));
        assert!(fifths(Curve::Slower).windows(2).all(|v| v[0] > v[1] + 5.0));
        let [first, _, middle, _, last] = fifths(Curve::Swift);
        assert!(first < 2.0 && middle > 60.0 && last < 2.0);
        assert_eq!(fifths(Curve::Cut), [0.0, 0.0, 0.0, 0.0, 100.0]);
    }

    #[test]
    fn a_transition_outlives_changes_to_its_points() {
        let mut s = Shot::new(200);
        for frame in [0, 100] {
            s.set_keyframe(frame, Framing::default());
        }
        s.keyframes[0].curve = Curve::Steady;
        let curves = |s: &Shot| s.keyframes.iter().map(|k| k.curve).collect::<Vec<_>>();
        s.set_keyframe(0, framing(5.0, 0.0, Camera));
        assert_eq!(
            curves(&s),
            [Curve::Steady, Curve::Smooth],
            "point mis à jour"
        );
        s.set_keyframe(50, framing(9.0, 0.0, Camera));
        let split = [Curve::Steady, Curve::Steady, Curve::Smooth];
        assert_eq!(curves(&s), split, "point ajouté au milieu");
        s.remove_keyframe(100);
        s.set_keyframe(120, framing(9.0, 0.0, Camera));
        assert_eq!(curves(&s), split, "point ajouté au bout");
    }

    #[test]
    fn horizon_stays_level_between_keyframes() {
        let (t, n) = track(8.0, turn);
        let mut s = Shot::new(n);
        s.set_keyframe(10, framing(0.0, 20.0, Camera));
        s.set_keyframe(n - 10, framing(120.0, -50.0, Nothing));
        for i in (0..n).step_by(5) {
            let right = t.world_from_cam(i) * s.view(Some(&t), i, None).cam_from_view * Vec3::X;
            assert!(
                right.y.abs() < 0.01,
                "horizon penché à l'image {i} : {}",
                right.y
            );
        }
    }

    #[test]
    fn mixed_follow_and_fixed_is_continuous() {
        let (t, n) = track(8.0, turn);
        let mut s = Shot::new(n);
        s.set_keyframe(at(1.0), framing(0.0, 0.0, Camera));
        s.set_keyframe(at(4.0), framing(-30.0, 10.0, Nothing));
        s.set_keyframe(at(7.0), framing(20.0, 0.0, Camera));
        for i in 1..n {
            let d = world_aim(&s, &t, i - 1, None).angle_between(world_aim(&s, &t, i, None));
            assert!(
                d.to_degrees() < 4.0,
                "saut de {}° à l'image {i}",
                d.to_degrees()
            );
        }
    }

    #[test]
    fn works_without_track() {
        let s = Shot::new(10);
        let v = s.view(None, 3, Some(&framing(90.0, 0.0, Camera)));
        assert!(
            (v.cam_from_view * Vec3::Z - Vec3::X).length() < 1e-5,
            "90° = droite"
        );
        let v = s.view(None, 3, Some(&framing(0.0, 90.0, Camera)));
        assert!(
            (v.cam_from_view * Vec3::Z + Vec3::Y).length() < 1e-5,
            "+90° = vers le haut"
        );
    }

    fn with_someone(t: Option<&Track>, frames: u32) -> (Shot, impl Fn(u32) -> Vec3 + use<>) {
        let place = |frame: u32| towards(130.0 - frame as f32 * 0.4, -25.0);
        let mut shot = Shot::new(frames);
        shot.subject = Some(walk(t, frames, |i| Some(place(i as u32 * STEP))));
        shot.base = framing(0.0, 0.0, Subject);
        (shot, place)
    }

    #[test]
    fn the_subject_stays_centred_whatever_the_camera_does() {
        let (t, n) = track(8.0, turn);
        let (mut shot, place) = with_someone(Some(&t), n);
        for (horizon, stabilise) in [(true, true), (true, false), (false, true), (false, false)] {
            (shot.horizon, shot.stabilise) = (horizon, stabilise);
            for i in 0..n {
                let d = world_aim(&shot, &t, i, None).angle_between(place(i));
                assert!(d.to_degrees() < 0.3, "{horizon} {stabilise} {i} : {d}");
            }
        }
        let (shot, place) = with_someone(None, 200);
        for i in 0..200 {
            let aim = shot.view(None, i, None).cam_from_view * Vec3::Z;
            assert!(aim.angle_between(place(i)).to_degrees() < 0.3, "{i}");
        }
    }

    #[test]
    fn horizon_stays_level_beside_the_subject() {
        let (t, n) = track(8.0, turn);
        let (mut shot, _) = with_someone(Some(&t), n);
        shot.base = framing(30.0, 15.0, Subject);
        for i in 0..n {
            let right = t.world_from_cam(i) * shot.view(Some(&t), i, None).cam_from_view * Vec3::X;
            assert!(right.y.abs() < 0.01, "{i} : {right}");
        }
    }

    #[test]
    fn dragging_shifts_the_subject_without_losing_it() {
        let (t, n) = track(8.0, turn);
        let (mut shot, place) = with_someone(Some(&t), n);
        shot.base = drag(&shot.base, &shot, Some(&t), 60, 12.0, -5.0);
        assert_eq!(shot.base, framing(-12.0, -5.0, Subject));
        for i in 0..n {
            let d = world_aim(&shot, &t, i, None).angle_between(place(i));
            assert!((9.0..14.0).contains(&d.to_degrees()), "{i} : {d}");
        }
        let up = drag(&shot.base, &shot, Some(&t), 60, 0.0, 500.0);
        let aim = world_aim(&shot, &t, 60, Some(&up));
        assert!(aim.angle_between(Vec3::NEG_Y).to_degrees() < 0.5, "{aim}");
        assert!((up.pitch - 115.0).abs() < 0.1, "{up:?}");
    }

    #[test]
    fn what_is_followed_changes_without_a_jump() {
        let (t, n) = track(8.0, turn);
        let (mut shot, _) = with_someone(Some(&t), n);
        for horizon in [true, false] {
            shot.horizon = horizon;
            for from in [Nothing, Camera, Subject] {
                for to in [Nothing, Camera, Subject] {
                    let old = Framing {
                        roll: 8.0,
                        ..framing(25.0, -10.0, from)
                    };
                    let new = with_follow(&old, &shot, Some(&t), 100, to);
                    assert_eq!(new.follow, to);
                    let [a, b] = [old, new].map(|f| shot.view(Some(&t), 100, Some(&f)));
                    assert!(gap(&a, &b) < 0.1, "{from:?} -> {to:?}");
                }
            }
        }
    }

    #[test]
    fn the_view_glides_from_and_to_the_subject() {
        let (t, n) = track(8.0, turn);
        let (mut s, _) = with_someone(Some(&t), n);
        s.set_keyframe(at(1.0), framing(0.0, 0.0, Camera));
        s.set_keyframe(at(3.0), framing(0.0, 0.0, Subject));
        s.set_keyframe(at(5.0), framing(10.0, 5.0, Subject));
        s.set_keyframe(at(7.0), framing(-60.0, 0.0, Nothing));
        for i in 1..n {
            let d = world_aim(&s, &t, i - 1, None).angle_between(world_aim(&s, &t, i, None));
            assert!(d.to_degrees() < 5.0, "saut de {d} à l'image {i}");
        }
    }

    #[test]
    fn older_settings_are_still_read() {
        let read = |follow: &str| -> Framing {
            let text = format!(r#"{{"yaw":1,"pitch":2,"roll":3,"fov":80,"follow":{follow}}}"#);
            serde_json::from_str(&text).unwrap()
        };
        assert_eq!(read("true").follow, Camera);
        assert_eq!(read("false").follow, Nothing);
        for follow in [Nothing, Camera, Subject] {
            let text = serde_json::to_string(&follow).unwrap();
            assert_eq!(read(&text).follow, follow);
        }
        let old = serde_json::to_string(&Shot::new(10)).unwrap();
        assert!(!old.contains("subject"), "{old}");
        assert_eq!(serde_json::from_str::<Shot>(&old).unwrap(), Shot::new(10));
    }
}
