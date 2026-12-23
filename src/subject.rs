//! Où se trouve la personne ou l'objet suivi, tout au long du clip.

use crate::framing::wrap;
use crate::orientation::{Motion, Track};
use crate::pursuit::Place;
use glam::{EulerRot, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

pub const STEP: u32 = 3;
/// Lissage, en pas : enlève le tremblement, garde les déplacements.
const SMOOTH: f32 = 3.0;
/// Relevés de chaque côté qui comptent dans le lissage.
const REACH: u32 = 9;
/// Durée du glissement vers l'endroit où un sujet caché réapparaît, en pas.
const GLIDE: usize = 30;
/// Durée du passage d'un sujet à un autre, en pas.
pub const TURN: usize = 10;

/// Trajet du sujet, un relevé tous les `STEP` images. Se copie sans coût.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(into = "String", from = "String")]
pub struct Subject {
    spots: Arc<Vec<Spot>>,
    /// À partir de quel relevé on suit une chose sans l'avoir reconnue, et sa taille supposée en
    /// degrés. `None` : à partir de là, c'est de nouveau quelqu'un ou quelque chose de reconnu.
    sizes: Vec<(usize, Option<f32>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Unknown,
    Hidden,
    /// Cap et hauteur dans le repère de la caméra, en centièmes de degré, puis largeur et hauteur
    /// apparentes en dixièmes.
    At([i16; 2], [u16; 2]),
}

impl Spot {
    fn is_seen(&self) -> bool {
        matches!(self, Spot::At(..))
    }
}

impl Subject {
    pub fn new(frames: u32) -> Subject {
        let (spots, sizes) = (Arc::default(), Vec::new());
        Subject { spots, sizes }.fit(frames)
    }

    pub fn fit(&self, frames: u32) -> Subject {
        let mut spots = self.spots.to_vec();
        spots.resize(frames.div_ceil(STEP).max(1) as usize, Spot::Unknown);
        self.replaced(spots)
    }

    fn replaced(&self, spots: Vec<Spot>) -> Subject {
        let (spots, sizes) = (Arc::new(spots), self.sizes.clone());
        Subject { spots, sizes }
    }

    pub fn steps(&self) -> usize {
        self.spots.len()
    }

    pub fn nearest(&self, frame: u32) -> usize {
        (((frame + STEP / 2) / STEP) as usize).min(self.steps() - 1)
    }

    pub fn with(&self, changes: &[(usize, Option<Place>)]) -> Subject {
        let mut spots = self.spots.to_vec();
        for &(step, seen) in changes {
            spots[step] = seen.map_or(Spot::Hidden, |p| {
                let size = p.size.to_array().map(f32::to_degrees);
                Spot::At(
                    angles(p.at).map(|a| (a * 100.0).round() as i16),
                    size.map(|a| (a * 10.0).round() as u16),
                )
            });
        }
        self.replaced(spots)
    }

    /// Le trajet avant de chercher quelqu'un vu au relevé `step` : la suite est à refaire, ce qui
    /// précède est gardé, et le trou jusqu'à la dernière fois où le sujet était vu est à combler.
    /// `size` : la taille en degrés de ce qu'on suit sans l'avoir reconnu.
    pub fn from_here(&self, step: usize, size: Option<f32>) -> Subject {
        let mut spots = self.spots.to_vec();
        let hole = self.after_seen(step);
        spots[hole..].fill(Spot::Unknown);
        // On passe de l'un à l'autre le temps d'un mouvement de caméra.
        if hole > 0 {
            let turn = hole.min(step.saturating_sub(TURN));
            spots[turn..step.min(turn + TURN)].fill(Spot::Hidden);
        }
        let mut new = self.replaced(spots);
        new.sizes.retain(|(start, _)| *start < hole);
        if new.size_at(hole) != size {
            new.sizes.push((hole, size));
        }
        new
    }

    fn size_at(&self, step: usize) -> Option<f32> {
        let mut sizes = self.sizes.iter().rev();
        sizes.find(|(start, _)| *start <= step)?.1
    }

    pub fn missing(&self, step: usize) -> Range<usize> {
        let unknown = |s: &Spot| *s == Spot::Unknown;
        let (before, after) = (self.after_seen(step), &self.spots[step + 1..]);
        let after = &after[..after.iter().position(Spot::is_seen).unwrap_or(after.len())];
        let first = self.spots[before..step].iter().position(unknown);
        let last = after.iter().rposition(unknown);
        first.map_or(step, |i| before + i)..last.map_or(step, |i| step + 1 + i) + 1
    }

    fn after_seen(&self, step: usize) -> usize {
        let last = self.spots[..step].iter().rposition(Spot::is_seen);
        last.map_or(0, |i| i + 1)
    }

    /// Image et direction d'où reprendre une recherche arrêtée avant la fin, et taille de ce qui
    /// n'avait pas été reconnu.
    pub fn unfinished(&self) -> Option<(u32, Vec3, Option<f32>)> {
        let hole = self.spots.iter().rposition(|s| *s == Spot::Unknown)?;
        let after = self.spots[hole..].iter().position(Spot::is_seen);
        let before = || self.spots[..hole].iter().rposition(Spot::is_seen);
        let step = after.map(|i| hole + i).or_else(before)?;
        Some((step as u32 * STEP, self.at(step)?, self.size_at(step)))
    }

    fn at(&self, step: usize) -> Option<Vec3> {
        match self.spots[step] {
            Spot::At(p, _) => Some(direction(p.map(|a| f32::from(a) / 100.0))),
            _ => None,
        }
    }

    /// Largeur et hauteur apparentes en radians, si le sujet est vu à cette image. Nulles si on ne
    /// les connaît pas.
    pub fn size(&self, frame: u32) -> Option<Vec2> {
        let here = self.nearest(frame);
        let near = here.saturating_sub(2)..(here + 3).min(self.steps());
        let sizes = self.spots[near].iter().filter_map(|s| match s {
            Spot::At(_, size) => Some(Vec2::from(size.map(|a| (f32::from(a) / 10.0).to_radians()))),
            _ => None,
        });
        let (sum, n) = sizes.fold((Vec2::ZERO, 0.0), |(sum, n), size| (sum + size, n + 1.0));
        self.spots[here].is_seen().then(|| sum / n)
    }

    pub fn around(&self, (start, end): (u32, u32)) -> RangeInclusive<usize> {
        let (first, last) = (start / STEP, end.div_ceil(STEP));
        first.saturating_sub(REACH) as usize..=((last + REACH) as usize).min(self.steps() - 1)
    }

    pub fn done(&self, frames: (u32, u32)) -> f32 {
        let part = &self.spots[self.around(frames)];
        part.iter().filter(|s| **s != Spot::Unknown).count() as f32 / part.len() as f32
    }

    pub fn is_known(&self, frame: u32) -> bool {
        self.spots[self.nearest(frame)] != Spot::Unknown
    }

    pub fn is_seen(&self, frame: u32) -> bool {
        self.spots[self.nearest(frame)].is_seen()
    }

    pub fn is_lost(&self, frame: u32) -> bool {
        let here = self.nearest(frame);
        let near = here.saturating_sub(TURN)..(here + GLIDE).min(self.steps());
        !self.spots[near].iter().any(Spot::is_seen)
    }

    pub fn seen(&self) -> impl Iterator<Item = Range<usize>> {
        let mut end = 0;
        let runs = self.spots.chunk_by(|a, b| a.is_seen() == b.is_seen());
        runs.filter_map(move |run| {
            end += run.len();
            run[0].is_seen().then(|| end - run.len()..end)
        })
    }

    /// Vrai pour une copie, faux pour un trajet complété depuis.
    pub fn same(&self, other: &Subject) -> bool {
        Arc::ptr_eq(&self.spots, &other.spots)
    }

    /// Direction du sujet dans le monde, lissée et sans trou. `None` s'il n'a encore été vu nulle part.
    pub fn aim(&self, track: Option<&Track>, frame: u32) -> Option<Vec3> {
        let last = self.steps() as i32 - 1;
        let reach = REACH as i32;
        let near = self.nearest(frame) as i32;
        let now = (frame as f32 / STEP as f32).min(last as f32 + 1.0);
        // Au bout du clip, le chemin est prolongé tout droit : il faut donc aussi son autre côté.
        let (from, to) = ((near - reach).max(0), (near + reach).min(last));
        let path = self.path(track, from as usize..=to as usize)?;
        let at = |i: i32| path[(i.clamp(from, to) - from) as usize];
        let sum: Vec3 = (near - reach..=near + reach)
            .map(|i| {
                let end = i.clamp(0, last);
                let d = match end == i {
                    true => at(i),
                    false => 2.0 * at(end) * at(end).dot(at(2 * end - i)) - at(2 * end - i),
                };
                let gap = (i as f32 - now) / SMOOTH;
                d * (-0.5 * gap * gap).exp()
            })
            .sum();
        sum.try_normalize()
    }

    fn path(&self, track: Option<&Track>, steps: RangeInclusive<usize>) -> Option<Vec<Vec3>> {
        let seen = |i: usize| {
            let at = self.at(i)?;
            let world = track.map_or(Quat::IDENTITY, |t| t.world_from_cam(i as u32 * STEP));
            Some((i, world * at))
        };
        let next = |i: usize| (i..self.steps()).find_map(seen);
        let mut before = (0..*steps.start()).rev().find_map(seen);
        let mut after = next(*steps.start());
        steps
            .map(|i| {
                if after.is_some_and(|(a, _)| a == i) {
                    before = after;
                    after = next(i + 1);
                }
                match (before, after) {
                    (Some((a, from)), Some((b, to))) if a != i => {
                        let length = (b - a).min(GLIDE);
                        let t = (i + length).saturating_sub(b) as f32 / length as f32;
                        let s = t * t * (3.0 - 2.0 * t);
                        // Angle par angle et horizon droit : le chemin le plus court passerait
                        // parfois par le sol.
                        let level = track.map_or(Quat::IDENTITY, |t| {
                            t.reference(b as u32 * STEP, Motion::UPRIGHT)
                        });
                        let [[yaw, pitch], [yaw_to, pitch_to]] =
                            [from, to].map(|d| angles(level.conjugate() * d));
                        let on_the_way =
                            [yaw + wrap(yaw_to - yaw) * s, pitch + (pitch_to - pitch) * s];
                        Some(level * direction(on_the_way))
                    }
                    (Some((_, d)), _) | (None, Some((_, d))) => Some(d),
                    (None, None) => None,
                }
            })
            .collect()
    }
}

impl PartialEq for Subject {
    fn eq(&self, other: &Subject) -> bool {
        self.same(other) || (&self.spots, &self.sizes) == (&other.spots, &other.sizes)
    }
}

/// Forme enregistrée, un mot par relevé : `cap,hauteur,largeur,hauteur`, `-` caché, `?` pas cherché.
/// `-*40` : 40 fois. En tête, `120~12.5` : à partir du relevé 120, une chose de 12,5° qui n'est pas reconnue.
impl From<Subject> for String {
    fn from(s: Subject) -> String {
        let mut text = String::new();
        for (start, size) in &s.sizes {
            let _ = write!(text, "{start}~{} ", size.unwrap_or(0.0));
        }
        for run in s.spots.chunk_by(|a, b| a == b) {
            let _ = match run[0] {
                Spot::Unknown => write!(text, "?"),
                Spot::Hidden => write!(text, "-"),
                Spot::At([x, y], [w, h]) => write!(text, "{x},{y},{w},{h}"),
            };
            if run.len() > 1 {
                let _ = write!(text, "*{}", run.len());
            }
            text.push(' ');
        }
        text
    }
}

impl From<String> for Subject {
    /// Un mot illisible vaut « pas cherché » : un fichier abîmé ne fait perdre que ce relevé.
    fn from(text: String) -> Subject {
        const MOST: usize = 1 << 20;
        let (mut spots, mut sizes) = (Vec::new(), Vec::new());
        for word in text.split_whitespace() {
            if let Some((start, size)) = word.split_once('~') {
                if let (Ok(start), Ok(size)) = (start.parse(), size.parse::<f32>()) {
                    sizes.push((start, (size > 0.0).then_some(size.min(45.0))));
                }
                continue;
            }
            let (spot, times) = word.split_once('*').unwrap_or((word, "1"));
            let mut numbers = spot.split(',');
            let mut at = || {
                let mut next = || numbers.next()?.parse().ok();
                let at = [next()?, next()?];
                // Les premières versions ne gardaient pas la taille.
                let mut next = || numbers.next().map_or(Some(0), |n| n.parse().ok());
                Some(Spot::At(at, [next()?, next()?]))
            };
            let spot = match spot {
                "-" => Spot::Hidden,
                _ => at().unwrap_or(Spot::Unknown),
            };
            let times = times.parse().unwrap_or(1).min(MOST - spots.len());
            spots.extend(std::iter::repeat_n(spot, times));
        }
        spots.resize(spots.len().max(1), Spot::Unknown);
        let spots = Arc::new(spots);
        Subject { spots, sizes }
    }
}

/// Cap et hauteur d'une direction, en degrés : 0, 0 = devant, positif vers la droite et le haut.
pub(crate) fn angles(d: Vec3) -> [f32; 2] {
    let up = (-d.y / d.length()).clamp(-1.0, 1.0);
    [d.x.atan2(d.z), up.asin()].map(f32::to_degrees)
}

pub(crate) fn facing(d: Vec3) -> Quat {
    let [yaw, pitch] = angles(d).map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0)
}

pub(crate) fn direction(angles: [f32; 2]) -> Vec3 {
    let [(yaw_sin, yaw_cos), (up, flat)] = angles.map(|a| a.to_radians().sin_cos());
    Vec3::new(yaw_sin * flat, -up, yaw_cos * flat)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::orientation::tests::{track, track_from_first, turn};

    pub fn walk(t: Option<&Track>, frames: u32, at: impl Fn(usize) -> Option<Vec3>) -> Subject {
        let seen = |i: usize| {
            let cam = t.map_or(Quat::IDENTITY, |t| t.world_from_cam(i as u32 * STEP));
            at(i).map(|d| Place::point(cam.conjugate() * d))
        };
        let new = Subject::new(frames);
        let changes: Vec<_> = (0..new.steps()).map(|i| (i, seen(i))).collect();
        new.with(&changes)
    }
    pub fn towards(yaw: f32, pitch: f32) -> Vec3 {
        let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
        Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0) * Vec3::Z
    }
    fn gap(a: Vec3, b: Vec3) -> f32 {
        a.angle_between(b).to_degrees()
    }

    #[test]
    fn a_still_subject_stays_still_while_the_camera_turns() {
        let (t, n) = track(8.0, turn);
        let there = towards(70.0, -12.0);
        let s = walk(Some(&t), n, |_| Some(there));
        for frame in 0..n {
            assert!(gap(s.aim(Some(&t), frame).unwrap(), there) < 0.05);
        }
    }

    #[test]
    fn trembling_is_removed_and_moves_are_kept() {
        let shaky = |i: usize| if i.is_multiple_of(2) { 1.0 } else { -1.0 };
        let s = walk(None, 300, |i| Some(towards(shaky(i), 0.0)));
        let fast = walk(None, 300, |i| Some(towards(i as f32 * 6.0 - 170.0, 0.0)));
        for frame in 30..270 {
            assert!(gap(s.aim(None, frame).unwrap(), Vec3::Z) < 0.1);
        }
        for frame in 0..298 {
            let want = towards(frame as f32 * 2.0 - 170.0, 0.0);
            assert!(gap(fast.aim(None, frame).unwrap(), want) < 0.2, "{frame}");
        }
    }

    #[test]
    fn the_view_glides_to_where_the_subject_comes_back() {
        let (from, to) = (towards(0.0, 0.0), towards(40.0, 0.0));
        let hidden = |first: usize, last: usize| {
            walk(None, 900, move |i| match i {
                _ if i < first => Some(from),
                _ if i > last => Some(to),
                _ => None,
            })
        };
        let short = hidden(100, 119);
        let yaw = |s: &Subject, step: u32| gap(s.aim(None, step * STEP).unwrap(), from);
        assert!((yaw(&short, 110) - 20.0).abs() < 1.5, "à mi-chemin");
        let long = hidden(50, 249);
        assert!(yaw(&long, 200) < 0.1);
        assert!(yaw(&long, 253) > 39.9);
        for s in [short, long] {
            for frame in 1..900 {
                let step = gap(s.aim(None, frame - 1).unwrap(), s.aim(None, frame).unwrap());
                assert!(step < 1.5, "saut de {step}° à l'image {frame}");
            }
        }
    }

    #[test]
    fn the_view_glides_along_the_horizon() {
        let s = walk(None, 300, |i| match i {
            0..40 => Some(towards(100.0, -10.0)),
            60.. => Some(towards(-85.0, -10.0)),
            _ => None,
        });
        for frame in 0..300 {
            let aim = s.aim(None, frame).unwrap();
            assert!(
                (aim.y - 10f32.to_radians().sin()).abs() < 0.05,
                "{frame} : {aim}"
            );
        }
    }

    /// La GoPro compte à partir de la première image : penchée à ce moment-là, son sol l'est aussi.
    #[test]
    fn the_glide_is_level_even_if_the_recording_started_tilted() {
        let tilted = glam::DQuat::from_rotation_x(-30f64.to_radians());
        let (t, n) = track_from_first(20.0, |_| tilted);
        let level = |i: usize| t.reference(i as u32 * STEP, Motion::UPRIGHT);
        let s = walk(Some(&t), n, |i| match i {
            0..40 => Some(level(i) * towards(100.0, -10.0)),
            100.. => Some(level(i) * towards(-85.0, -10.0)),
            _ => None,
        });
        for frame in 0..n {
            let aim = level(0).conjugate() * s.aim(Some(&t), frame).unwrap();
            let [_, pitch] = angles(aim);
            assert!((pitch + 10.0).abs() < 1.5, "{pitch}° à l'image {frame}");
        }
    }

    #[test]
    fn the_direction_holds_before_and_after() {
        let there = towards(30.0, 10.0);
        let s = walk(None, 300, |i| (40..60).contains(&i).then_some(there));
        for frame in [0, 119, 181, 299, 5000] {
            assert!(gap(s.aim(None, frame).unwrap(), there) < 0.02, "{frame}");
        }
        assert!(s.is_seen(150) && !s.is_seen(90) && !s.is_seen(210));
        assert_eq!(Subject::new(300).aim(None, 10), None);
    }

    #[test]
    fn progress_does_not_change_the_copies_already_made() {
        let old = Subject::new(30);
        let [ahead, right] = [Vec3::Z, Vec3::X].map(Place::point);
        let new = old.with(&[(3, Some(ahead)), (4, Some(right)), (4, None)]);
        assert!(!old.is_seen(9) && new.is_seen(9) && !new.is_seen(12));
        assert!(old.same(&old.clone()) && !old.same(&new));
        assert_ne!(old, new);
    }

    #[test]
    fn half_an_hour_fits_in_a_small_file() {
        let path = |i: usize| (i % 1000 < 700).then(|| towards(i as f32 * 0.37 % 180.0, -42.0));
        let s = walk(None, 54_000, path);
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.len() < 300_000, "{}", text.len());
        assert_eq!(serde_json::from_str::<Subject>(&text).unwrap(), s);
        for bad in [
            "",
            "?",
            "12",
            "-",
            "1,2,3 , -x 99999,1",
            "?*99999999999",
            "-*x",
            "~ 5~ ~9 3~nan 7~-4 1~1e99",
        ] {
            let odd = serde_json::to_string(bad).unwrap();
            let odd: Subject = serde_json::from_str(&odd).unwrap();
            assert_eq!(odd.fit(300).steps(), 100, "{bad}");
        }
    }

    #[test]
    fn progress_counts_what_the_kept_part_needs() {
        let s = Subject::new(300);
        assert_eq!(s.around((90, 150)), 21..=59);
        assert_eq!(s.around((0, 299)), 0..=99);
        assert_eq!(s.done((90, 150)), 0.0);
        let half: Vec<_> = (21..60).step_by(2).map(|i| (i, None)).collect();
        assert!((s.with(&half).done((90, 150)) - 0.5).abs() < 0.02);
        let all: Vec<_> = (21..60).map(|i| (i, Some(Place::point(Vec3::Z)))).collect();
        assert_eq!(s.with(&all).done((90, 150)), 1.0);
    }

    #[test]
    fn the_size_of_the_subject_is_kept_where_it_is_seen() {
        let tall = |degrees: f32| Place {
            at: Vec3::Z,
            size: Vec2::new(degrees / 3.0, degrees).map(f32::to_radians),
        };
        let steps: Vec<_> = (0..100)
            .map(|i| (i, (i < 50).then(|| tall(10.0 + i as f32))))
            .collect();
        let s = Subject::new(300).with(&steps);
        let text = serde_json::to_string(&s).unwrap();
        let read: Subject = serde_json::from_str(&text).unwrap();
        assert_eq!(read, s);
        for step in [2, 25, 47] {
            let size = read.size(step * STEP).unwrap().map(f32::to_degrees);
            let want = 10.0 + step as f32;
            assert!((size.y - want).abs() < 0.2, "{step} : {size}");
            assert!((size.x - want / 3.0).abs() < 0.2, "{step} : {size}");
        }
        assert_eq!(read.size(80 * STEP), None, "caché");
        let old: Subject = serde_json::from_str(r#""1200,-340*5 -""#).unwrap();
        assert_eq!(old.size(6), Some(Vec2::ZERO));
        assert_eq!(old.size(15), None);
    }

    #[test]
    fn someone_gone_for_good_is_lost() {
        let s = walk(None, 900, |i| match i {
            0..100 | 110..150 => Some(Vec3::Z),
            _ => None,
        });
        let lost = |step: u32| s.is_lost(step * STEP);
        assert!(
            !lost(50) && !lost(105),
            "un court passage caché ne compte pas"
        );
        assert!(!lost(155) && lost(170) && lost(299));
        assert_eq!(s.seen().collect::<Vec<_>>(), [0..100, 110..150]);
    }

    #[test]
    fn a_search_cut_short_says_where_to_resume() {
        let right = Place::point(Vec3::X);
        let seen = |steps: Range<usize>| steps.map(|i| (i, Some(right))).collect::<Vec<_>>();
        let hidden = |steps: Range<usize>| steps.map(|i| (i, None)).collect::<Vec<_>>();
        let resumes = |s: &Subject, step: usize, missing: Range<usize>| {
            let (frame, at, _) = s.unfinished().unwrap();
            assert_eq!((frame, s.missing(step)), (step as u32 * STEP, missing));
            assert!(gap(at, Vec3::X) < 0.1);
        };
        let new = Subject::new(300);
        assert_eq!(new.unfinished(), None, "personne à suivre");
        let s = new
            .with(&seen(0..21))
            .from_here(60, None)
            .with(&seen(60..61));
        resumes(&s, 60, 31..100);
        let s = s.with(&seen(61..70)).with(&hidden(70..72));
        resumes(&s, 69, 69..100);
        let s = s.with(&hidden(72..100));
        resumes(&s, 60, 31..61);
        let s = s.with(&seen(59..60)).with(&hidden(50..59));
        resumes(&s, 59, 31..60);
        assert_eq!(s.with(&hidden(31..50)).unfinished(), None, "tout est fait");
    }

    #[test]
    fn an_unknown_thing_resumes_with_its_size() {
        let size = |s: &Subject| s.unfinished().unwrap().2;
        let all = |steps: Range<usize>, at| steps.map(|i| (i, at)).collect::<Vec<_>>();
        let thing = Subject::new(300).from_here(60, Some(12.5));
        let [ahead, right] = [Vec3::Z, Vec3::X].map(Place::point);
        let thing = thing.with(&[(60, Some(right))]);
        assert_eq!(size(&thing), Some(12.5));
        let both = thing.from_here(80, None).with(&all(80..100, Some(ahead)));
        assert_eq!(size(&both), None);
        let both = both.with(&all(71..80, None));
        assert_eq!(size(&both), Some(12.5));
        let text = serde_json::to_string(&both).unwrap();
        let read: Subject = serde_json::from_str(&text).unwrap();
        assert_eq!((size(&read), read), (Some(12.5), both));
    }

    #[test]
    fn the_nearest_step_is_never_out_of_the_clip() {
        let s = Subject::new(300);
        let near = [0, 1, 2, 3, 298, 299].map(|frame| s.nearest(frame));
        assert_eq!(near, [0, 0, 1, 1, 99, 99]);
        assert_eq!(Subject::new(1).steps(), 1);
    }
}
