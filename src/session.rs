//! Clip ouvert et réglages en cours : règles de l'interface, sans l'interface.

use crate::framing::{self, Aspect, Curve, Follow, Framing, Shot, View};
use crate::orientation::{Motion, Track};
use crate::probe::ClipInfo;
use crate::pursuit::Place;
use crate::subject::{STEP, Subject, TURN, facing};
use glam::{Quat, Vec2, Vec3};
use std::sync::Arc;

const UNDO_LEVELS: usize = 100;
/// Avec des points de cadrage, la vue rejoint un sujet en autant d'images.
const TURN_FRAMES: u32 = 7 * STEP;

/// Réglage continu : tout le geste ne compte que pour une étape à annuler.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gesture {
    View,
    TrimStart,
    TrimEnd,
}

pub struct Session {
    pub clip: ClipInfo,
    pub track: Option<Arc<Track>>,
    pub shot: Shot,
    /// Vue essayée sans être enregistrée, quand le clip a des points de cadrage.
    pub trial: Option<Framing>,
    pub frame: u32,
    past: Vec<Shot>,
    future: Vec<Shot>,
    gesture: Option<Gesture>,
    picked: Option<(usize, Shot)>,
}

impl Session {
    pub fn new(clip: ClipInfo, track: Option<Arc<Track>>, shot: Shot) -> Session {
        Session {
            clip,
            track,
            shot,
            trial: None,
            frame: 0,
            past: Vec::new(),
            future: Vec::new(),
            gesture: None,
            picked: None,
        }
    }

    pub fn framing(&self) -> Framing {
        self.trial
            .unwrap_or_else(|| self.shot.framing_at(self.track.as_deref(), self.frame))
    }

    pub fn view(&self) -> View {
        self.shot
            .view(self.track.as_deref(), self.frame, self.trial.as_ref())
    }

    /// La vue affichée, fixée dans le monde : elle ne dépend plus du sujet.
    pub fn still(&self) -> Framing {
        self.following(Follow::Nothing)
    }

    pub fn view_from(&self, from: &Framing, s: f32) -> View {
        let (track, to) = (self.track.as_deref(), self.framing());
        let f = self.shot.between(track, self.frame, from, &to, s);
        self.shot.view(track, self.frame, Some(&f))
    }

    /// Même direction, à plat : le centre et l'horizon d'une photo 360 entière.
    pub fn level_view(&self) -> View {
        let shown = match self.framing().follow {
            Follow::Subject => self.following(Follow::Camera),
            _ => self.framing(),
        };
        let level = Framing {
            pitch: 0.0,
            roll: 0.0,
            ..shown
        };
        self.shot
            .view(self.track.as_deref(), self.frame, Some(&level))
    }

    pub fn can_follow(&self) -> bool {
        self.track.is_some() && self.shot.stabilise
    }

    pub fn drag(&mut self, dx: f32, dy: f32) {
        let old = self.framing();
        let mut new = framing::drag(&old, &self.shot, self.track.as_deref(), self.frame, dx, dy);
        if !self.can_follow() {
            new.follow = old.follow;
        }
        self.look(new);
    }

    pub fn zoom(&mut self, times: f32) {
        self.look(framing::zoom(&self.framing(), times));
    }

    pub fn roll(&mut self, degrees: f32) {
        let f = self.framing();
        self.look(Framing {
            roll: framing::wrap(f.roll + degrees),
            ..f
        });
    }

    pub fn recentre(&mut self) {
        let follow = match self.framing().follow {
            Follow::Subject => Follow::Subject,
            _ => Follow::Camera,
        };
        self.look(Framing {
            follow,
            ..Framing::default()
        });
    }

    pub fn set_follow(&mut self, follow: Follow) {
        self.look(self.following(follow));
    }

    fn following(&self, follow: Follow) -> Framing {
        let (f, track) = (self.framing(), self.track.as_deref());
        framing::with_follow(&f, &self.shot, track, self.frame, follow)
    }

    /// Sans point de cadrage, la vue vaut pour tout le clip ; avec des points, c'est un essai.
    fn look(&mut self, f: Framing) {
        if self.shot.keyframes.is_empty() {
            self.edit(Some(Gesture::View), |s| s.base = f);
        } else {
            self.trial = Some(f);
        }
    }

    pub fn forget_trial(&mut self) {
        self.trial = None;
    }

    /// Trajet à compléter pour un sujet montré à l'image `frame`. `size` : sa taille en degrés s'il
    /// n'est pas reconnu.
    pub fn path_from(&self, frame: u32, size: Option<f32>) -> Subject {
        let new = Subject::new(self.clip.frames);
        let step = new.nearest(frame);
        // Un clic presque au même moment corrige le précédent.
        let old = match &self.picked {
            Some((last, before)) if last.abs_diff(step) <= TURN => before.subject.as_ref(),
            _ => self.shot.subject.as_ref(),
        };
        old.unwrap_or(&new).from_here(step, size)
    }

    /// Direction du sujet à l'image affichée, dans le repère de la caméra.
    pub fn subject_at(&self) -> Option<Vec3> {
        let track = self.track.as_deref();
        let aim = self.shot.subject.as_ref()?.aim(track, self.frame)?;
        Some(self.world_from_cam(self.frame).conjugate() * aim)
    }

    /// Taille apparente du sujet en radians, s'il est vu à l'image affichée.
    pub fn subject_size(&self) -> Option<Vec2> {
        self.shot.subject.as_ref()?.size(self.frame)
    }

    pub fn upright(&self, at: Vec3) -> Quat {
        let track = self.track.as_ref();
        let level = track.map_or(Quat::IDENTITY, |t| t.reference(self.frame, Motion::UPRIGHT));
        let level = self.world_from_cam(self.frame).conjugate() * level;
        level * facing(level.conjugate() * at)
    }

    /// Où se voit maintenant ce qui était dans la direction `at` de la caméra à l'image `frame`.
    pub fn now_at(&self, frame: u32, at: Vec3) -> Vec3 {
        self.world_from_cam(self.frame).conjugate() * self.world_from_cam(frame) * at
    }

    fn world_from_cam(&self, frame: u32) -> Quat {
        let track = self.track.as_ref();
        track.map_or(Quat::IDENTITY, |t| t.world_from_cam(frame))
    }

    /// Met au centre, pour la suite du clip, le sujet reconnu à l'image `frame`, à cette place dans
    /// le repère de la caméra. Vrai s'il a fallu retirer des points de cadrage placés après.
    pub fn pick(&mut self, frame: u32, place: Place, size: Option<f32>) -> bool {
        let now = std::mem::replace(&mut self.frame, frame);
        let shown = self.framing();
        self.frame = now;
        let path = self.path_from(frame, size);
        let step = path.nearest(frame);
        let path = path.with(&[(step, Some(place))]);
        match &self.picked {
            Some((last, _)) if last.abs_diff(step) <= TURN => {}
            _ => self.picked = Some((step, self.shot.clone())),
        }
        let centred = Framing {
            follow: Follow::Subject,
            fov: shown.fov,
            ..Framing::default()
        };
        let there = (frame + TURN_FRAMES).min(self.clip.frames - 1);
        self.edit(None, |s| {
            s.subject = Some(path);
            if s.keyframes.is_empty() {
                s.base = centred;
            } else {
                s.keyframes.retain(|k| k.frame < frame);
                s.set_keyframe(frame, shown);
                s.set_keyframe(there, centred);
            }
        });
        self.trial = None;
        let (_, before) = self.picked.as_ref().unwrap();
        before.keyframes.iter().any(|k| k.frame > frame)
    }

    pub fn just_picked(&self) -> bool {
        self.picked.is_some()
    }

    pub fn undo_pick(&mut self) {
        let before = self.picked.take().map(|(_, shot)| shot);
        let was = self.past.iter().rposition(|s| Some(s) == before.as_ref());
        while was.is_some_and(|i| self.past.len() > i) {
            self.undo();
        }
    }

    /// Complète le trajet `path` partout, même dans ce qui peut être annulé ou rétabli.
    pub fn fill(&mut self, path: &Subject, changes: &[(usize, Option<Place>)]) -> Subject {
        let new = path.with(changes);
        let shots = self.past.iter_mut().chain(&mut self.future);
        let picked = self.picked.iter_mut().map(|(_, shot)| shot);
        let paths = shots
            .chain(picked)
            .chain([&mut self.shot])
            .filter_map(|s| s.subject.as_mut());
        for old in paths.filter(|s| s.same(path)) {
            *old = new.clone();
        }
        new
    }

    pub fn centre_subject(&mut self) {
        self.look(Framing {
            follow: Follow::Subject,
            fov: self.framing().fov,
            ..Framing::default()
        });
    }

    pub fn forget_subject(&mut self) {
        let (track, frame) = (self.track.clone(), self.frame);
        let (shown, view) = (self.still(), self.view().cam_from_view);
        let trial = self.trial.take().is_some();
        self.edit(None, |s| {
            let old = s.clone();
            let fix = |f: &mut Framing, frame| {
                if f.follow == Follow::Subject {
                    *f = framing::with_follow(f, &old, track.as_deref(), frame, Follow::Nothing);
                }
            };
            fix(&mut s.base, frame);
            for k in &mut s.keyframes {
                fix(&mut k.framing, k.frame);
            }
            s.subject = None;
        });
        // Loin d'un point, la vue enregistrée n'est plus la même : celle-ci reste à l'essai.
        let moved = self.view().cam_from_view.angle_between(view) > 0.003;
        self.trial = (trial || moved).then_some(shown);
        self.picked = None;
    }

    pub fn set_horizon(&mut self, on: bool) {
        self.edit(None, |s| s.horizon = on);
    }

    pub fn set_stabilise(&mut self, on: bool) {
        self.edit(None, |s| s.stabilise = on);
    }

    pub fn set_fish(&mut self, on: bool) {
        self.edit(None, |s| s.fish = on);
    }

    pub fn set_aspect(&mut self, aspect: Aspect) {
        self.edit(None, |s| s.aspect = aspect);
    }

    pub fn keyframe_here(&self) -> Option<u32> {
        let mut frames = self.shot.keyframes.iter().map(|k| k.frame);
        frames.find(|f| *f == self.frame)
    }

    pub fn put_keyframe(&mut self) {
        let (frame, f) = (self.frame, self.framing());
        self.edit(None, |s| s.set_keyframe(frame, f));
        self.trial = None;
    }

    /// Rang du point d'où part le mouvement en cours à l'image affichée. Sur un point : de celui
    /// qui y mène.
    pub fn transition(&self) -> Option<usize> {
        let mut moves = self.shot.keyframes.windows(2);
        moves.position(|w| (w[0].frame..=w[1].frame).contains(&self.frame))
    }

    pub fn set_curve(&mut self, curve: Curve) {
        if let Some(i) = self.transition() {
            self.edit(None, |s| s.keyframes[i].curve = curve);
        }
    }

    pub fn remove_keyframe(&mut self, frame: u32) {
        self.edit(None, |s| {
            // Le dernier point retiré laisse sa vue à tout le clip : l'image ne saute pas.
            if let [last] = s.keyframes[..]
                && last.frame == frame
            {
                s.base = last.framing;
            }
            s.remove_keyframe(frame);
        });
        self.trial = None;
    }

    pub fn set_trim_start(&mut self, frame: u32) {
        self.edit(Some(Gesture::TrimStart), |s| s.trim.0 = frame.min(s.trim.1));
    }

    pub fn set_trim_end(&mut self, frame: u32) {
        let last = self.clip.frames - 1;
        self.edit(Some(Gesture::TrimEnd), |s| {
            s.trim.1 = frame.clamp(s.trim.0, last)
        });
    }

    fn edit(&mut self, gesture: Option<Gesture>, change: impl FnOnce(&mut Shot)) {
        let before = self.shot.clone();
        change(&mut self.shot);
        if self.shot == before {
            return;
        }
        if gesture.is_none() || gesture != self.gesture {
            if self.past.len() == UNDO_LEVELS {
                self.past.remove(0);
            }
            self.past.push(before);
            self.future.clear();
        }
        self.gesture = gesture;
    }

    /// À appeler quand la souris est relâchée : le geste suivant sera une nouvelle étape.
    pub fn end_gesture(&mut self) {
        self.gesture = None;
    }

    pub fn undo(&mut self) -> bool {
        self.travel(|s| (&mut s.past, &mut s.future))
    }

    pub fn redo(&mut self) -> bool {
        self.travel(|s| (&mut s.future, &mut s.past))
    }

    fn travel(&mut self, ways: fn(&mut Session) -> (&mut Vec<Shot>, &mut Vec<Shot>)) -> bool {
        let Some(shot) = ways(self).0.pop() else {
            return false;
        };
        let now = std::mem::replace(&mut self.shot, shot);
        ways(self).1.push(now);
        self.picked = None;
        self.trial = None;
        self.gesture = None;
        true
    }

    /// Où sauter avant de lancer la lecture depuis l'image `frame`, si c'est la dernière.
    pub fn play_from(&self, frame: u32) -> Option<u32> {
        let (start, end) = self.shot.trim;
        (frame == end || frame + 1 >= self.clip.frames).then_some(start)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::layout::Mode;
    use crate::orientation::tests::{track, turn};

    pub fn clip(frames: u32) -> ClipInfo {
        ClipInfo {
            path: "a.360".into(),
            mode: Mode::Max5k6,
            fps: (30000, 1001),
            frames,
            video_streams: [0, 5],
            audio_stream: Some(1),
            gpmf_stream: Some(3),
            size: 1,
            mtime: 1,
        }
    }
    fn session() -> Session {
        let (t, n) = track(8.0, turn);
        Session::new(clip(n), Some(Arc::new(t)), Shot::new(n))
    }
    fn gap(a: View, b: View) -> f32 {
        a.cam_from_view.angle_between(b.cam_from_view).to_degrees()
    }

    #[test]
    fn rotating_the_view_turns_follow_off() {
        let mut s = session();
        s.zoom(1.2);
        assert_eq!(s.framing().follow, Follow::Camera, "zoomer garde le suivi");
        s.drag(5.0, 0.0);
        assert_eq!(s.framing().follow, Follow::Nothing);
        s.recentre();
        assert_eq!(s.framing(), Framing::default());
    }

    #[test]
    fn a_frame_stays_upright_when_the_camera_leans() {
        let lean = |_| glam::DQuat::from_rotation_z(0.7) * glam::DQuat::from_rotation_x(0.3);
        let (t, n) = track(4.0, lean);
        let s = Session::new(clip(n), Some(Arc::new(t)), Shot::new(n));
        let world = s.world_from_cam(s.frame);
        for place in [Vec3::Z, Vec3::new(1.0, 0.3, -0.5).normalize()] {
            let at = world.conjugate() * place;
            let turn = s.upright(at);
            assert!((turn * Vec3::Z).angle_between(at) < 0.01);
            let (right, down) = (world * turn * Vec3::X, world * turn * Vec3::Y);
            assert!(right.y.abs() < 0.02 && down.y > 0.5, "{right} {down}");
        }
    }

    #[test]
    fn the_transition_is_the_one_around_the_cursor() {
        let mut s = session();
        for frame in [50, 100, 150] {
            s.frame = frame;
            s.put_keyframe();
        }
        for (frame, expected) in [
            (49, None),
            (50, Some(0)),
            (75, Some(0)),
            (100, Some(0)),
            (101, Some(1)),
            (150, Some(1)),
            (151, None),
        ] {
            s.frame = frame;
            assert_eq!(s.transition(), expected, "image {frame}");
        }
    }

    #[test]
    fn a_transition_is_chosen_and_undone() {
        let mut s = session();
        for frame in [50, 100] {
            s.frame = frame;
            s.put_keyframe();
        }
        s.frame = 75;
        s.drag(5.0, 0.0);
        s.set_curve(Curve::Swift);
        assert_eq!(s.shot.keyframes[0].curve, Curve::Swift);
        assert!(s.trial.is_some(), "la vue à l'essai reste");
        s.undo();
        assert_eq!(s.shot.keyframes[0].curve, Curve::Smooth);
        s.frame = 10;
        s.set_curve(Curve::Cut);
        assert!(s.redo(), "hors d'une transition, rien n'a changé");
    }

    #[test]
    fn the_view_always_glides_towards_a_subject() {
        let mut s = session();
        for frame in [50, 150] {
            s.frame = frame;
            s.put_keyframe();
        }
        s.set_curve(Curve::Cut);
        s.pick(100, AHEAD, None);
        let curves: Vec<Curve> = s.shot.keyframes.iter().map(|k| k.curve).collect();
        assert_eq!(curves, [Curve::Cut, Curve::Smooth, Curve::Smooth]);
    }

    #[test]
    fn follow_is_untouched_when_it_has_no_effect() {
        let mut s = session();
        s.set_stabilise(false);
        assert!(!s.can_follow());
        s.drag(5.0, 0.0);
        assert_eq!(s.framing().follow, Follow::Camera);
        let mut blind = Session::new(clip(10), None, Shot::new(10));
        assert!(!blind.can_follow());
        blind.drag(5.0, 0.0);
        assert_eq!(blind.framing().follow, Follow::Camera);
        assert!((blind.framing().yaw + 5.0).abs() < 1e-3);
    }

    #[test]
    fn follow_button_does_not_move_the_image() {
        let mut s = session();
        s.frame = 100;
        s.drag(40.0, 10.0);
        let before = s.view();
        s.set_follow(Follow::Camera);
        assert_eq!(s.framing().follow, Follow::Camera);
        assert!(gap(before, s.view()) < 0.1);
    }

    #[test]
    fn one_gesture_is_one_undo_step() {
        let mut s = session();
        for _ in 0..10 {
            s.drag(3.0, 1.0);
        }
        s.end_gesture();
        s.drag(1.0, 0.0);
        s.end_gesture();
        s.undo();
        assert!((s.framing().yaw + 30.0).abs() < 1.0);
        s.undo();
        assert_eq!(s.shot, Shot::new(s.clip.frames));
        s.undo(); // plus rien à annuler
        s.redo();
        s.redo();
        assert!((s.framing().yaw + 31.0).abs() < 1.0);
    }

    #[test]
    fn a_gesture_may_start_without_effect() {
        let mut s = session();
        s.set_trim_start(0);
        s.set_trim_start(40);
        assert!(s.undo());
        assert_eq!(s.shot.trim.0, 0);
    }

    #[test]
    fn a_change_without_effect_is_not_a_step() {
        let mut s = session();
        s.set_aspect(Aspect::Square);
        s.set_aspect(Aspect::Square);
        s.undo();
        assert_eq!(s.shot.aspect, Aspect::Wide16x9);
    }

    #[test]
    fn the_fish_is_a_setting_like_any_other() {
        let mut s = session();
        assert_eq!(s.view().fish, 0.0);
        s.set_fish(true);
        assert_eq!((s.view().fish, s.level_view().fish), (1.0, 1.0));
        assert_eq!(s.view_from(&Framing::default(), 0.5).fish, 1.0);
        s.undo();
        assert_eq!(s.view().fish, 0.0);
    }

    #[test]
    fn new_edit_clears_redo() {
        let mut s = session();
        s.set_horizon(false);
        s.undo();
        assert!(s.shot.horizon);
        s.set_stabilise(false);
        s.redo();
        assert!(s.shot.horizon && !s.shot.stabilise);
    }

    #[test]
    fn history_is_bounded() {
        let mut s = session();
        for i in 0..250 {
            s.set_trim_start(i % 7);
            s.end_gesture();
        }
        let mut n = 0;
        while s.undo() {
            n += 1;
        }
        assert_eq!(n, 100);
    }

    #[test]
    fn without_keyframe_the_view_applies_to_the_whole_clip() {
        let mut s = session();
        s.drag(10.0, 0.0);
        assert_eq!(s.trial, None);
        s.frame = 200;
        assert!((s.framing().yaw + 10.0).abs() < 1.0);
    }

    #[test]
    fn with_keyframes_a_moved_view_is_a_trial() {
        let mut s = session();
        s.frame = 50;
        s.put_keyframe();
        let saved = s.shot.clone();
        s.drag(20.0, 0.0);
        s.end_gesture();
        assert!(s.trial.is_some());
        assert_eq!(s.shot, saved, "rien n'est enregistré");
        s.forget_trial();
        assert_eq!(s.framing(), saved.keyframes[0].framing);
    }

    #[test]
    fn placing_a_keyframe_keeps_the_view_shown() {
        let mut s = session();
        s.frame = 50;
        s.put_keyframe();
        s.frame = 150;
        s.drag(35.0, -8.0);
        let shown = s.view();
        s.put_keyframe();
        assert_eq!(s.trial, None);
        assert!(gap(shown, s.view()) < 0.1);
        assert_eq!(s.shot.keyframes.len(), 2);
        s.drag(5.0, 0.0);
        s.put_keyframe();
        assert_eq!(s.shot.keyframes.len(), 2);
        assert_eq!(s.keyframe_here(), Some(150));
    }

    #[test]
    fn removing_the_last_keyframe_keeps_its_view() {
        let mut s = session();
        s.frame = 50;
        s.put_keyframe();
        s.drag(35.0, -8.0);
        s.put_keyframe();
        let shown = s.framing();
        s.remove_keyframe(50);
        assert!(s.shot.keyframes.is_empty());
        assert_eq!(s.framing(), shown);
        s.undo();
        assert_eq!(s.shot.keyframes.len(), 1);
    }

    #[test]
    fn trim_handles_cannot_cross() {
        let mut s = session();
        let last = s.clip.frames - 1;
        s.set_trim_end(20);
        s.set_trim_start(90);
        assert_eq!(s.shot.trim, (20, 20));
        s.set_trim_end(5);
        assert_eq!(s.shot.trim, (20, 20));
        s.set_trim_end(u32::MAX);
        assert_eq!(s.shot.trim, (20, last));
    }

    #[test]
    fn playback_restarts_at_the_start_of_the_trim() {
        let mut s = session();
        s.set_trim_start(30);
        s.set_trim_end(60);
        assert_eq!(s.play_from(45), None);
        assert_eq!(s.play_from(60), Some(30));
        assert_eq!(s.play_from(100), None);
        assert_eq!(s.play_from(s.clip.frames - 1), Some(30));
    }

    #[test]
    fn roll_leans_and_wraps() {
        let mut s = session();
        s.roll(-10.0);
        assert_eq!(s.framing().roll, -10.0);
        assert_eq!(s.framing().follow, Follow::Camera, "pencher garde le suivi");
        for _ in 0..18 {
            s.roll(-10.0);
        }
        assert!((s.framing().roll - 170.0).abs() < 1e-3);
    }

    const SOMEONE: Place = Place::point(Vec3::new(0.6, 0.0, 0.8));
    const AHEAD: Place = Place::point(Vec3::Z);

    fn off_centre(s: &Session, there: Place) -> f32 {
        (s.view().cam_from_view * Vec3::Z)
            .angle_between(there.at)
            .to_degrees()
    }
    fn seen(s: &Session) -> Vec<bool> {
        let subject = s.shot.subject.as_ref().unwrap();
        (0..subject.steps())
            .map(|i| subject.is_seen(i as u32 * STEP))
            .collect()
    }
    fn found(s: &mut Session, steps: std::ops::Range<usize>) {
        let path = s.shot.subject.clone().unwrap();
        let changes: Vec<_> = steps.map(|i| (i, Some(SOMEONE))).collect();
        s.fill(&path, &changes);
    }

    #[test]
    fn a_click_centres_the_subject_and_undoes_at_once() {
        let mut s = session();
        s.zoom(1.5);
        s.end_gesture();
        let before = s.shot.clone();
        s.frame = 90;
        s.pick(90, SOMEONE, None);
        assert!(off_centre(&s, SOMEONE) < 0.1);
        assert_eq!(s.framing().follow, Follow::Subject);
        assert_eq!(s.framing().fov, before.base.fov, "le zoom est gardé");
        assert!(s.undo());
        assert_eq!(s.shot, before);
    }

    #[test]
    fn a_click_keeps_the_points_placed_before_it() {
        let mut s = session();
        for frame in [20, 60, 150, 200] {
            s.frame = frame;
            s.drag(15.0, 0.0);
            s.put_keyframe();
        }
        s.frame = 100;
        s.drag(3.0, 0.0);
        let (before, shown) = (s.shot.clone(), s.view());
        s.pick(100, SOMEONE, None);
        assert_eq!(s.trial, None);
        let frames: Vec<_> = s.shot.keyframes.iter().map(|k| k.frame).collect();
        assert_eq!(frames, [20, 60, 100, 121]);
        assert_eq!(s.shot.keyframes[..2], before.keyframes[..2]);
        assert!(
            gap(shown, s.view()) < 0.1,
            "la vue part de là où elle était"
        );
        found(&mut s, 34..80);
        for frame in [121, 200] {
            s.frame = frame;
            assert!(off_centre(&s, SOMEONE) < 0.1, "{frame}");
        }
    }

    #[test]
    fn progress_survives_undo_and_redo() {
        let mut s = session();
        s.pick(90, SOMEONE, None);
        s.set_aspect(Aspect::Square);
        found(&mut s, 31..50);
        s.undo();
        assert_eq!(s.shot.aspect, Aspect::Wide16x9);
        assert!(seen(&s)[30..50].iter().all(|&s| s));
        let path = s.shot.subject.clone().unwrap();
        s.undo();
        assert_eq!(s.shot.subject, None);
        let path = s.fill(&path, &[(50, Some(SOMEONE))]);
        s.redo();
        assert!(seen(&s)[50] && s.shot.subject.as_ref().unwrap().same(&path));
    }

    #[test]
    fn another_click_changes_the_subject_from_there() {
        let mut s = session();
        s.pick(30, SOMEONE, None);
        found(&mut s, 0..79);
        s.frame = 150;
        s.pick(150, AHEAD, None);
        let seen = seen(&s);
        assert!(seen[..40].iter().all(|&s| s), "le début est gardé");
        assert!(!seen[40..50].iter().any(|&s| s));
        assert!(seen[50] && !seen[51..].iter().any(|&s| s));
        assert!(off_centre(&s, AHEAD) < 2.0);
    }

    #[test]
    fn another_click_right_away_corrects_the_first() {
        let mut s = session();
        s.pick(90, SOMEONE, None);
        found(&mut s, 0..79);
        s.pick(96, AHEAD, None);
        let seen = seen(&s);
        assert_eq!(seen.iter().filter(|&&s| s).count(), 1);
        assert!(seen[32]);
    }

    #[test]
    fn stopping_does_not_move_the_image() {
        let mut s = session();
        s.pick(90, SOMEONE, None);
        found(&mut s, 0..79);
        s.frame = 120;
        s.drag(10.0, 5.0);
        let shown = s.view();
        s.forget_subject();
        assert_eq!(s.shot.subject, None);
        assert_eq!(s.framing().follow, Follow::Nothing);
        assert!(gap(shown, s.view()) < 0.1);
        s.undo();
        s.put_keyframe();
        let shown = s.view();
        s.forget_subject();
        assert_eq!(s.shot.keyframes[0].framing.follow, Follow::Nothing);
        assert!(gap(shown, s.view()) < 0.1);
    }

    #[test]
    fn stopping_between_two_points_keeps_the_view_shown() {
        let mut s = session();
        s.frame = 20;
        s.put_keyframe();
        s.pick(60, SOMEONE, None);
        let path = s.shot.subject.clone().unwrap();
        let around = |i: usize| Place::point(Quat::from_rotation_y(i as f32 * 0.03) * SOMEONE.at);
        let changes: Vec<_> = (0..79).map(|i| (i, Some(around(i)))).collect();
        s.fill(&path, &changes);
        for (frame, trial) in [(200, true), (81, false)] {
            s.frame = frame;
            let shown = s.view();
            s.forget_subject();
            let moved = gap(shown, s.view());
            assert!(moved < 0.2, "saut de {moved}° à l'image {frame}");
            assert_eq!(s.trial.is_some(), trial, "image {frame}");
            s.undo();
        }
    }

    #[test]
    fn a_removed_subject_does_not_come_back() {
        let removals: [fn(&mut Session); 2] =
            [|s| s.forget_subject(), |s| assert!(s.undo() && s.undo())];
        for remove in removals {
            let mut s = session();
            s.pick(30, SOMEONE, None);
            found(&mut s, 0..79);
            s.pick(150, AHEAD, None);
            remove(&mut s);
            assert_eq!(s.shot.subject, None);
            s.pick(156, Place::point(Vec3::X), None);
            assert_eq!(seen(&s).iter().filter(|&&s| s).count(), 1);
        }
    }

    #[test]
    fn points_removed_by_a_click_can_come_back() {
        let mut s = session();
        for frame in [20, 150] {
            s.frame = frame;
            s.put_keyframe();
        }
        let before = s.shot.clone();
        assert!(!s.pick(160, SOMEONE, None), "aucun point après");
        s.undo();
        assert!(s.pick(100, SOMEONE, None));
        assert!(s.pick(103, AHEAD, None));
        s.set_fish(true);
        s.undo_pick();
        assert_eq!(s.shot, before);
        s.undo_pick();
        assert_eq!(s.shot, before, "déjà fait");
    }

    #[test]
    fn double_click_comes_back_to_the_subject() {
        let mut s = session();
        s.frame = 90;
        s.pick(90, SOMEONE, None);
        s.drag(20.0, 0.0);
        s.recentre();
        assert!(off_centre(&s, SOMEONE) < 0.1);
        s.set_follow(Follow::Nothing);
        s.recentre();
        assert_eq!(s.framing(), Framing::default());
    }

    #[test]
    fn a_whole_photo_is_level_even_on_a_subject() {
        let mut s = session();
        let below = Vec3::new(0.3, 0.7, 0.6).normalize();
        s.pick(0, Place::point(below), None);
        let level = s.level_view().cam_from_view;
        let world = s.track.as_ref().unwrap().world_from_cam(0);
        assert!((world * level * Vec3::Z).y.abs() < 0.01);
        assert!((world * level * Vec3::X).y.abs() < 0.01);
    }
}
