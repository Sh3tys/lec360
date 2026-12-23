//! Cliquer sur quelqu'un ou quelque chose pour que la vue le suive.

use super::widgets::{self, Icon, Look, button};
use super::{Action, App, Notice, Panel};
use crate::export::Job;
use crate::framing::{Follow, Framing, View};
use crate::hunt::{Hunt, News, Order};
use crate::i18n::{Key as Text, t};
use crate::session::Session;
use crate::subject::{Subject, direction};
use eframe::egui::{self, Painter, Pos2, Rect, Shape, Stroke, Ui, Vec2, vec2};
use glam::Vec3;
use std::time::Duration;

const GLIDE_S: f64 = 0.45;
const FOUND_S: f32 = 1.6;
const MARGIN: f32 = 6.0;
const SMALLEST: f32 = 18.0;
/// « Rien de reconnu » s'efface tout seul : le clic était peut-être involontaire.
const NOTHING_S: f64 = 7.0;
/// Largeur supposée de ce qui n'est pas reconnu, par rapport à celle de l'image. En degrés, elle
/// reste raisonnable même au centre d'une petite planète.
const UNKNOWN_PART: f32 = 0.09;
const UNKNOWN_SIZES: std::ops::RangeInclusive<f32> = 4.0..=40.0;

#[derive(Clone, Copy)]
pub(super) struct Click {
    frame: u32,
    /// Direction dans le repère de la caméra.
    at: Vec3,
    time: f64,
    /// Sinon, un second clic peut encore en faire un double-clic.
    asked: bool,
    /// Taille supposée de ce qui est là, en degrés.
    supposed: f32,
    /// La même, pour le suivre sans chercher à le reconnaître.
    size: Option<f32>,
}

#[derive(Default)]
pub(super) struct Chase {
    pub screen: Option<(u32, View)>,
    /// Ce qu'on visait en appuyant : pendant la lecture, l'image avance avant qu'on relâche.
    /// Avec sa taille supposée, en degrés.
    aim: Option<(u32, Vec3, f32)>,
    click: Option<Click>,
    asking: Hunt,
    hunt: Hunt,
    path: Option<Subject>,
    /// Trajet que le suivi n'a pas pu finir : inutile de recommencer sans fin.
    gave_up: Option<Subject>,
    glide: Option<(Framing, f64)>,
    found: Option<(glam::Vec2, f64)>,
    /// Export demandé avant la fin du suivi, avec les réglages de ce moment-là.
    pub waiting: Option<Job>,
}

impl Chase {
    pub fn reset(&mut self) {
        self.asking.cancel();
        self.hunt.cancel();
        (self.click, self.path, self.glide, self.found) = (None, None, None, None);
        (self.screen, self.aim) = (None, None);
        (self.gave_up, self.waiting) = (None, None);
    }

    /// À appeler avant de quitter : le pilote graphique plante si un fil dessine encore.
    pub fn stop(&mut self) {
        self.asking.stop();
        self.hunt.stop();
    }

    pub fn take_aim(&mut self, at: glam::Vec2) {
        self.aim = self.screen.map(|(frame, view)| {
            let side = |x: f32| view.ray(at + glam::Vec2::new(x, 0.0));
            let size = side(-UNKNOWN_PART).angle_between(side(UNKNOWN_PART));
            let size = size.to_degrees();
            let size = size.clamp(*UNKNOWN_SIZES.start(), *UNKNOWN_SIZES.end());
            (frame, view.ray(at), size)
        });
    }

    pub fn drop_click(&mut self) -> bool {
        self.asking.cancel();
        self.click.take().is_some()
    }

    pub fn end_glide(&mut self) {
        self.glide = None;
    }
}

impl App {
    pub(super) fn glide(&mut self, now: f64, change: impl FnOnce(&mut Session)) {
        if let Some(session) = &mut self.session {
            self.chase.glide = Some((session.still(), now));
            change(session);
        }
    }

    pub(super) fn gliding_view(&mut self, ui: &Ui) -> View {
        let session = self.session.as_ref().unwrap();
        let now = ui.input(|i| i.time);
        self.chase.glide.take_if(|g| now - g.1 >= GLIDE_S);
        match &self.chase.glide {
            Some((from, start)) => {
                ui.ctx().request_repaint();
                let s = ((now - start) / GLIDE_S) as f32;
                session.view_from(from, s * s * (3.0 - 2.0 * s))
            }
            None => session.view(),
        }
    }

    /// Clic sur l'image : on attend de voir si un second suit.
    pub(super) fn subject_clicked(&mut self, time: f64) {
        self.chase.asking.cancel();
        self.chase.click = self.chase.aim.take().map(|(frame, at, supposed)| Click {
            frame,
            at,
            time,
            asked: false,
            supposed,
            size: None,
        });
    }

    pub(super) fn forget_click(&mut self) {
        self.chase.click.take_if(|c| !c.asked);
    }

    pub(super) fn look_for(&mut self, click: Click) {
        let Some(session) = &self.session else {
            return;
        };
        self.notice = None;
        self.chase.click = Some(Click {
            asked: true,
            ..click
        });
        let path = session.path_from(click.frame, click.size);
        let from = (click.frame, click.at, click.size);
        let order = order(session, path, from, session.shot.trim);
        self.chase.asking.start(order);
    }

    pub(super) fn follow_anyway(&mut self, click: Click) {
        let size = Some(click.supposed);
        self.look_for(Click { size, ..click });
    }

    pub(super) fn chase_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let double = ctx.options(|o| o.input_options.max_double_click_delay);
        match self.chase.click {
            Some(click) if !click.asked && now - click.time > double => self.look_for(click),
            Some(_) => ctx.request_repaint_after(Duration::from_millis(30)),
            None => {}
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let chase = &mut self.chase;
        let mut seen = Vec::new();
        let (mut problem, mut stuck) = (None, false);
        for news in chase.asking.news() {
            match (news, chase.click.take()) {
                (News::Found(place), Some(click)) => {
                    chase.glide = Some((session.still(), now));
                    chase.found = Some((place.size, now));
                    if session.pick(click.frame, place, click.size) {
                        self.notice = Some(Notice {
                            text: t(Text::PointsRemoved).into(),
                            action: Some(Action::UndoPick),
                            until: Some(now + 2.0 * NOTHING_S),
                            ..Notice::default()
                        });
                    }
                    // La suite de cette recherche devient le suivi en cours, sauf si un export
                    // attend l'ancien : elle reprendra quand il sera parti.
                    if chase.waiting.is_none() {
                        std::mem::swap(&mut chase.asking, &mut chase.hunt);
                        chase.path = session.shot.subject.clone();
                    }
                    chase.asking.cancel();
                }
                (News::Nothing, Some(click)) => {
                    self.notice = Some(Notice {
                        text: t(Text::NothingThere).into(),
                        action: Some(Action::FollowAnyway(click)),
                        until: Some(now + NOTHING_S),
                        ..Notice::default()
                    });
                }
                (News::Seen(step, at), _) if chase.waiting.is_none() => seen.push((step, at)),
                (News::Seen(..), _) => {}
                (other, _) => problem = Some(other),
            }
        }
        chase.click.take_if(|c| c.asked && !chase.asking.running());
        for news in chase.hunt.news() {
            match news {
                News::Seen(step, at) => seen.push((step, at)),
                News::Found(_) => {}
                other => (problem, stuck) = (Some(other), true),
            }
        }
        if let Some(path) = chase.path.as_mut().filter(|_| !seen.is_empty()) {
            let new = session.fill(path, &seen);
            let asked = chase.waiting.as_mut().and_then(|j| j.shot.subject.as_mut());
            if let Some(copy) = asked.filter(|s| s.same(path)) {
                *copy = new.clone();
            }
            *path = new;
        }
        if stuck {
            chase.gave_up = chase.path.take();
        }
        chase.path.take_if(|_| !chase.hunt.running());
        // Le suivi sert d'abord l'export qui attend, puis le trajet affiché : il change quand on
        // annule ou rétablit, et reprend là où il en était quand on rouvre le clip.
        let shot = chase.waiting.as_ref().map_or(&session.shot, |j| &j.shot);
        let wanted = shot.subject.as_ref();
        let is_wanted =
            |s: &Option<Subject>| s.as_ref().zip(wanted).is_some_and(|(a, b)| a.same(b));
        if !is_wanted(&chase.path) {
            chase.hunt.cancel();
            let left = wanted.filter(|_| !is_wanted(&chase.gave_up));
            let from = left.and_then(Subject::unfinished);
            chase.path = left.filter(|_| from.is_some()).cloned();
            if let (Some(path), Some(from)) = (&chase.path, from) {
                let order = order(session, path.clone(), from, shot.trim);
                chase.hunt.start(order);
            }
        }
        if chase.path.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let unfinished = |job: &mut Job| job.shot.still_following().is_some();
        let text = match problem {
            Some(News::Unreadable) => Some(t(Text::ErrSource).to_owned()),
            Some(News::Failed(e)) => Some(format!("{} : {e}", t(Text::ErrFollow))),
            Some(News::Nothing) => Some(t(Text::SubjectNotFound).into()),
            _ => None,
        };
        if let Some(mut text) = text {
            // À moitié suivi, l'export serait faux : mieux vaut ne pas le lancer, et le dire.
            if stuck && chase.waiting.take_if(unfinished).is_some() {
                text += &format!("\n\n{}", t(Text::ExportForgotten));
            }
            self.fail(text);
        }
        if let Some(job) = self.chase.waiting.take_if(|job| !unfinished(job)) {
            self.start_export(job);
        }
    }

    pub(super) fn still_following(&self) -> Option<f32> {
        let shot = &self.session.as_ref()?.shot;
        let busy = self.chase.path.as_ref()?.same(shot.subject.as_ref()?);
        shot.still_following().filter(|_| busy)
    }

    pub(super) fn subject_is_lost(&self) -> bool {
        let session = self.session.as_ref().unwrap();
        let (frame, subject) = (session.frame, session.shot.subject.as_ref());
        let searched = |s: &Subject| s.is_known(frame) || self.chase.path.is_none();
        session.framing().follow == Follow::Subject
            && subject.is_some_and(|s| s.is_lost(frame) && searched(s))
    }

    pub(super) fn subject_marks(&mut self, ui: &mut Ui, picture: Rect, view: &View) {
        let session = self.session.as_ref().unwrap();
        let now = ui.input(|i| i.time);
        let half = picture.width().max(picture.height()) / 2.0;
        let on_screen = |d: Vec3| {
            let p = view.point(d);
            picture.center() + vec2(p.x, p.y) * half
        };
        if let Some(click) = &self.chase.click {
            let at = on_screen(session.now_at(click.frame, click.at));
            if picture.contains(at) {
                let spinner = egui::Spinner::new().size(34.0).color(widgets::ACCENT);
                ui.put(Rect::from_center_size(at, Vec2::splat(34.0)), spinner);
            }
        }
        self.chase.found.take_if(|f| now - f.1 > f64::from(FOUND_S));
        let fresh = self.chase.found;
        let fresh = fresh.map(|(size, start)| (size, (now - start) as f32));
        // La photo qu'on prépare est montrée telle qu'elle sera.
        let keep = self.keep_frame && self.panel != Some(Panel::Photo);
        let kept = session.subject_size().filter(|_| keep);
        let shown = fresh.or(kept.map(|size| (size, FOUND_S)));
        if let (Some((size, age)), Some(at)) = (shown, session.subject_at()) {
            if fresh.is_some() {
                ui.ctx().request_repaint();
            }
            let (turn, half) = (session.upright(at), size / 2.0);
            let corners = [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(x, y)| {
                on_screen(turn * direction([x * half.x, y * half.y].map(f32::to_degrees)))
            });
            let loose = 24.0 * (1.0 - age / 0.25).max(0.0) + MARGIN;
            let bright = ((FOUND_S - age) / 0.5).clamp(0.0, 1.0);
            let color = match kept {
                Some(_) => widgets::ACCENT,
                None => widgets::ACCENT.gamma_multiply(bright),
            };
            let painter = ui.painter().with_clip_rect(picture);
            frame(&painter, corners, loose, Stroke::new(1.5 + bright, color));
        }
    }

    pub(super) fn subject_controls(&mut self, ui: &mut Ui) {
        let session = self.session.as_ref().unwrap();
        if session.shot.subject.is_none() {
            return;
        }
        let on = session.framing().follow == Follow::Subject;
        let name = t(Text::Subject);
        let text = match self.still_following() {
            Some(done) => format!("{name} {:.0} %", (done * 100.0).floor()),
            None => name.into(),
        };
        let toggle = button(ui, Look::Toggle(on), Icon::None, &text, name);
        if toggle.on_hover_text(t(Text::SubjectHint)).clicked() {
            match on {
                true => self.session.as_mut().unwrap().set_follow(Follow::Nothing),
                false => self.glide(ui.input(|i| i.time), Session::centre_subject),
            }
        }
        let stop = t(Text::SubjectStop);
        let stop = button(ui, Look::Quiet, Icon::Close, "", stop).on_hover_text(stop);
        if stop.clicked() {
            self.session.as_mut().unwrap().forget_subject();
        }
    }
}

fn order(
    session: &Session,
    path: Subject,
    (frame, at, size): (u32, Vec3, Option<f32>),
    trim: (u32, u32),
) -> Order {
    Order {
        clip: session.clip.clone(),
        track: session.track.clone(),
        path,
        frame,
        at,
        size,
        trim,
    }
}

fn frame(painter: &Painter, corners: [Pos2; 4], margin: f32, stroke: Stroke) {
    let [top_left, top_right, _, bottom_left] = corners;
    let centre = top_right + (bottom_left - top_right) / 2.0;
    let (across, down) = (top_right - top_left, bottom_left - top_left);
    let half = |side: Vec2| side.normalized() * (side.length() / 2.0 + margin).max(SMALLEST);
    // Un point n'a pas de côtés : son cadre est droit.
    let straight = |side: Vec2, or: Vec2| if side.length() > 0.1 { side } else { or };
    let across = half(straight(across, vec2(0.01, 0.0)));
    let down = half(straight(down, vec2(0.0, 0.01)));
    let long = (across.length().min(down.length()) * 0.5).clamp(6.0, 26.0);
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        let corner = centre + across * x + down * y;
        painter.add(Shape::line(
            vec![
                corner - across.normalized() * x * long,
                corner,
                corner - down.normalized() * y * long,
            ],
            stroke,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec2};

    /// Ce qu'on ne reconnaît pas est supposé couvrir autant d'image partout, donc pas le même angle.
    #[test]
    fn the_supposed_size_depends_on_where_one_clicks() {
        let guess = |fov: f32, at: Vec2| {
            let view = View {
                cam_from_view: Quat::IDENTITY,
                fov,
                fish: 0.0,
            };
            let mut chase = Chase {
                screen: Some((3, view)),
                ..Chase::default()
            };
            chase.take_aim(at);
            chase.aim.unwrap().2
        };
        let (middle, edge) = (Vec2::ZERO, Vec2::new(0.95, 0.0));
        assert!((guess(100.0, middle) - 12.0).abs() < 0.5);
        assert!((3.0..9.0).contains(&guess(300.0, edge)));
        assert_eq!(guess(300.0, middle), 40.0, "pas plus grand que ça");
    }
}
