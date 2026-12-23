//! Barre de temps : curseur, découpe et points de cadrage.

use super::App;
use super::widgets::{self, Icon, Look, button, diamond};
use crate::framing::Curve;
use crate::i18n::{Key as Text, t};
use crate::orientation::Track;
use crate::probe::ClipInfo;
use crate::shortcuts::Shortcut;
use crate::subject::STEP;
use crate::thumbs;
use eframe::egui::{
    Align, Color32, ColorImage, Context, CursorIcon, Id, Layout, Popup, Rect, RectAlign, Role,
    Sense, Stroke, TextureHandle, TextureOptions, Ui, WidgetInfo, lerp, pos2, vec2,
};
use image::RgbaImage;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::Duration;

const HANDLE: f32 = 12.0;
/// Curseur immobile depuis ce temps : on demande l'image exacte au lieu de l'image clé.
const STILL_S: f32 = 0.12;

#[derive(Default)]
pub(super) struct Thumbs {
    texture: Option<TextureHandle>,
    job: Option<Receiver<Option<RgbaImage>>>,
    /// La préparation s'arrête quand il n'existe plus.
    alive: Arc<()>,
    worker: Option<JoinHandle<()>>,
}

impl Thumbs {
    pub fn prepare(
        &mut self,
        ctx: &Context,
        cache: PathBuf,
        clip: ClipInfo,
        track: Option<Arc<Track>>,
    ) {
        self.alive = Arc::new(());
        let (watch, previous) = (Arc::downgrade(&self.alive), self.worker.take());
        let ((tx, rx), ctx) = (channel(), ctx.clone());
        let work = move || {
            // Un seul clip à la fois, même si on les parcourt vite.
            previous.map(JoinHandle::join);
            let alive = || watch.strong_count() > 0;
            let _ = tx.send(thumbs::strip(&cache, &clip, track.as_deref(), alive));
            ctx.request_repaint();
        };
        let thread = std::thread::Builder::new().name("miniatures".into());
        (self.texture, self.job, self.worker) = (None, Some(rx), thread.spawn(work).ok());
    }

    /// À appeler avant de quitter : le pilote graphique plante si un fil dessine encore.
    pub fn stop(&mut self) {
        self.alive = Arc::new(());
        self.worker.take().map(JoinHandle::join);
    }

    pub fn tick(&mut self, ctx: &Context) {
        let Some(strip) = self.job.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.job = None;
        self.texture = strip.map(|s| {
            let size = [s.width() as usize, s.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, &s);
            ctx.load_texture("miniatures", image, TextureOptions::LINEAR)
        });
    }
}

fn curve_name(curve: Curve) -> &'static str {
    t(match curve {
        Curve::Smooth => Text::CurveSmooth,
        Curve::Steady => Text::CurveSteady,
        Curve::Faster => Text::CurveFaster,
        Curve::Slower => Text::CurveSlower,
        Curve::Swift => Text::CurveSwift,
        Curve::Cut => Text::CurveCut,
    })
}

impl App {
    /// Point d'où part le mouvement à régler. En pause seulement : pendant la lecture, le bouton
    /// ne ferait que clignoter.
    fn transition(&self) -> Option<usize> {
        let session = self.session.as_ref().filter(|_| self.player.paused())?;
        session.transition()
    }

    pub(super) fn transition_menu(&mut self, ui: &mut Ui) {
        let Some(from) = self.transition() else {
            return;
        };
        let session = self.session.as_mut().unwrap();
        let current = session.shot.keyframes[from].curve;
        let name = t(Text::Transition);
        let text = if ui.available_width() > 130.0 {
            name
        } else {
            ""
        };
        let b = button(ui, Look::Quiet, Icon::Curve(current), text, name);
        let menu = Popup::menu(&b).align(RectAlign::TOP_END).gap(6.0);
        menu.show(|ui| {
            ui.set_min_width(200.0);
            for curve in Curve::ALL {
                let (look, name) = (Look::Toggle(curve == current), curve_name(curve));
                let b = button(ui, look, Icon::Curve(curve), name, name);
                if b.hovered() {
                    let t = ui.input(|i| i.time % 1.5) as f32 / 1.1;
                    let end = b.rect.right() - 14.0;
                    let x = lerp(end - 48.0..=end, curve.at(t.min(1.0)));
                    let at = pos2(x, b.rect.center().y);
                    ui.painter().circle_filled(at, 3.5, widgets::ACCENT);
                    ui.ctx().request_repaint();
                }
                if b.clicked() {
                    session.set_curve(curve);
                }
            }
        });
        b.on_hover_text(t(Text::TransitionHint));
    }

    pub(super) fn timeline(&mut self, ui: &mut Ui, rect: Rect) {
        let transition = self.transition();
        let [here, update] =
            [Text::Keyframe, Text::KeyframeUpdate].map(|t| self.hint(t, Shortcut::Point));
        let mark = self.hint(Text::KeyframeMark, Shortcut::Erase);
        let session = self.session.as_mut().unwrap();
        let mut add = rect;
        add.min.x = rect.right() - 48.0;
        let on_point = session.keyframe_here().is_some();
        Self::row(ui, add, Layout::right_to_left(Align::Center), |ui| {
            let (icon, hint) = match on_point {
                true => (Icon::Point, &update),
                false => (Icon::AddPoint, &here),
            };
            let look = Look::Toggle(on_point || session.trial.is_some());
            if button(ui, look, icon, "", hint)
                .on_hover_text(hint)
                .clicked()
            {
                session.put_keyframe();
            }
        });

        let outer = Rect::from_min_max(rect.min, pos2(add.left() - 6.0, rect.bottom()));
        let film = outer.shrink2(vec2(HANDLE, 4.0));
        let last = (session.clip.frames - 1).max(1) as f32;
        let x_of = |frame: u32| film.left() + film.width() * frame as f32 / last;
        let frame_at =
            |x: f32| (((x - film.left()) / film.width()).clamp(0.0, 1.0) * last).round() as u32;
        let p = ui.painter().clone();
        p.rect_filled(film, 4.0, widgets::RAISED);
        if let Some(texture) = &self.thumbs.texture {
            let count = thumbs::COUNT as f32;
            let cell = vec2(film.width() / count, film.height());
            let wider = cell.x / cell.y * thumbs::SIZE.1 as f32 / thumbs::SIZE.0 as f32;
            let part = vec2(wider.min(1.0) / count, (1.0 / wider).min(1.0));
            for i in 0..thumbs::COUNT {
                let i = i as f32;
                let place = Rect::from_min_size(film.min + vec2(i * cell.x, 0.0), cell);
                let uv = Rect::from_center_size(pos2((i + 0.5) / count, 0.5), part);
                p.image(texture.id(), place, uv, Color32::from_gray(180));
            }
        }

        for run in session.shot.subject.iter().flat_map(|s| s.seen()) {
            let (first, last) = (run.start as u32 * STEP, run.end as u32 * STEP);
            let shown = x_of(first)..=x_of(last).min(film.right());
            p.hline(shown, film.bottom() - 4.0, Stroke::new(3.0, widgets::TEXT));
        }

        let response = ui.interact(film, Id::unique("bande"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t(Text::Timeline)));
        // Sur un ordinateur chargé, un clic court arrive d'un bloc : on ne voit jamais le bouton enfoncé.
        let short = response.clicked() && self.scrub.is_none();
        let pointer = response
            .interact_pointer_pos()
            .filter(|_| response.is_pointer_button_down_on() || short);
        let mut resume = false;
        if let Some(at) = pointer {
            let target = frame_at(at.x);
            if self.scrub.is_none() {
                self.resume_after_scrub = !self.player.paused();
                self.player.set_paused(true);
                session.forget_trial();
            }
            let still = ui.input(|i| i.pointer.time_since_last_movement()) > STILL_S;
            if self
                .scrub
                .is_none_or(|(f, exact)| f != target || still && !exact)
            {
                self.player.seek(target, still);
                self.scrub = Some((target, still));
            }
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f32(STILL_S * 1.1));
        } else if let Some((target, exact)) = self.scrub.take() {
            if !exact {
                self.player.seek(target, true);
            }
            resume = self.resume_after_scrub;
        }

        let (start, end) = session.shot.trim;
        let (x0, x1) = (x_of(start), x_of(end));
        let dark = Color32::from_black_alpha(170);
        p.rect_filled(
            Rect::from_min_max(film.min, pos2(x0, film.bottom())),
            4.0,
            dark,
        );
        p.rect_filled(
            Rect::from_min_max(pos2(x1, film.top()), film.max),
            4.0,
            dark,
        );
        let kept = Rect::from_min_max(pos2(x0, outer.top() + 2.0), pos2(x1, outer.bottom() - 2.0));
        let edge = Stroke::new(2.0, widgets::ACCENT);
        p.hline(kept.x_range(), kept.top() + 1.0, edge);
        p.hline(kept.x_range(), kept.bottom() - 1.0, edge);
        for (name, hint, x) in [
            ("début", Text::TrimStart, x0 - HANDLE),
            ("fin", Text::TrimEnd, x1),
        ] {
            let handle = Rect::from_min_size(pos2(x, kept.top()), vec2(HANDLE, kept.height()));
            let r = ui.interact(
                handle.expand2(vec2(3.0, 0.0)),
                Id::unique(name),
                Sense::drag(),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::Slider, true, t(hint)));
            p.rect_filled(handle, 3.0, widgets::ACCENT);
            p.vline(
                handle.center().x,
                handle.center().y - 7.0..=handle.center().y + 7.0,
                Stroke::new(2.0, widgets::ON_ACCENT),
            );
            if let Some(at) = r.interact_pointer_pos().filter(|_| r.dragged()) {
                let is_end = name == "fin";
                let edge = if is_end { x1 } else { x0 };
                if r.drag_started() {
                    self.grab = at.x - edge;
                }
                self.player.set_paused(true);
                session.forget_trial();
                let wanted = frame_at(at.x - self.grab);
                let frame = if is_end {
                    session.set_trim_end(wanted);
                    session.shot.trim.1
                } else {
                    session.set_trim_start(wanted);
                    session.shot.trim.0
                };
                if self.player.target() != frame {
                    self.player.seek(frame, true);
                }
            }
            r.on_hover_text(t(hint))
                .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
        }

        let y = film.center().y;
        for (i, w) in session.shot.keyframes.windows(2).enumerate() {
            let (width, shade) = match transition == Some(i) {
                true => (3.0, 1.0),
                false => (1.5, 0.6),
            };
            let line = Stroke::new(width, widgets::ACCENT.gamma_multiply(shade));
            p.hline(x_of(w[0].frame)..=x_of(w[1].frame), y, line);
        }
        let mut go = None;
        for k in &session.shot.keyframes {
            let c = pos2(x_of(k.frame), y);
            let r = ui.interact(
                Rect::from_center_size(c, vec2(18.0, 18.0)),
                Id::unique(("point", k.frame)),
                Sense::click(),
            );
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &mark));
            let here = k.frame == session.frame;
            let size = if here || r.hovered() { 8.5 } else { 6.5 };
            let fill = if here {
                Color32::WHITE
            } else {
                widgets::ACCENT
            };
            diamond(&p, c, size, fill, Stroke::new(1.5, widgets::ON_ACCENT));
            if r.on_hover_text(&mark)
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                go = Some(k.frame);
            }
        }

        let shown = self.scrub.map_or(self.player.target(), |s| s.0);
        let x = x_of(shown);
        p.vline(
            x,
            outer.y_range(),
            Stroke::new(4.0, Color32::from_black_alpha(120)),
        );
        p.vline(x, outer.y_range(), Stroke::new(2.0, Color32::WHITE));
        p.circle_filled(pos2(x, outer.top() + 2.0), 5.0, Color32::WHITE);
        if resume {
            self.play();
        }
        if let Some(frame) = go {
            self.player.set_paused(true);
            self.jump(frame);
        }
    }
}
