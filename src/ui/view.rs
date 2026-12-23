//! La vidéo : glisser pour tourner, molette pour zoomer, double-clic pour recentrer, clic pour
//! suivre quelqu'un.

use super::widgets::{self, fit};
use super::{App, Pick};
use crate::framing::View;
use crate::i18n::{Key as Text, t};
use crate::render::projection;
use crate::session::Session;
use crate::shortcuts::Shortcut;
use eframe::egui::{
    self, Align2, CursorIcon, FontId, Id, PointerButton, Rect, Sense, Ui, pos2, vec2,
};
use eframe::egui_glow::CallbackFn;
use glam::Vec2;
use std::sync::Arc;

/// Hauteur défilée par un cran de molette, en points, et ce qu'il agrandit.
const NOTCH: f32 = 40.0;
const NOTCH_ZOOM: f32 = 1.1;
const FISH_S: f32 = 0.3;

impl App {
    pub(super) fn view(&mut self, ui: &mut Ui, area: Rect) {
        ui.painter().rect_filled(area, 0.0, widgets::BACK);
        let (ratio, sphere) = (self.shown_ratio(), self.shows_sphere());
        if self.session.is_none() {
            self.welcome(ui, area);
            return;
        }
        let rect = fit(ratio, area);
        let response = ui.interact(rect, Id::unique("vue"), Sense::click_and_drag());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "360"));
        let (now, pressed) = ui.input(|i| (i.time, i.pointer.primary_pressed()));
        if pressed && let Some(at) = response.interact_pointer_pos() {
            let p = (at - rect.center()) / (rect.width().max(rect.height()) / 2.0);
            self.chase.take_aim(Vec2::new(p.x, p.y));
        }
        // Juste après un clic ailleurs, egui prend un double-clic pour un triple.
        if response.double_clicked() || response.triple_clicked() {
            self.forget_click();
            self.glide(now, Session::recentre);
        } else if response.clicked_by(PointerButton::Primary) {
            self.subject_clicked(now);
        }
        let session = self.session.as_mut().unwrap();

        // Au centre de l'image, la scène reste collée à la souris. Vue de très loin, le bord filerait
        // alors bien trop vite.
        let fov = session.framing().fov;
        let across = projection(fov, 0.0).1.to_degrees().min(fov * 0.625);
        let degrees_per_point = match sphere {
            true => 360.0 / rect.width(),
            false => across / (rect.width().max(rect.height()) / 2.0),
        };
        // La sphère entière se tourne seulement : le reste changerait sans qu'on le voie.
        if response.dragged_by(PointerButton::Primary) {
            let mut d = response.drag_delta() * degrees_per_point;
            if sphere {
                d.y = 0.0;
            }
            if d != egui::Vec2::ZERO {
                self.chase.end_glide();
                session.drag(d.x, d.y);
            }
        }
        if !sphere && response.contains_pointer() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
            let times = pinch * NOTCH_ZOOM.powf(scroll / NOTCH);
            if times != 1.0 {
                session.zoom(times);
            }
        }
        response.on_hover_and_drag_cursor(CursorIcon::Grab);

        if !self.ready {
            ui.painter().rect_filled(rect, 0.0, egui::Color32::BLACK);
            self.wait(ui, area);
            return;
        }
        let view = match sphere {
            true => session.level_view(),
            false => self.shown_view(ui),
        };
        let renderer = self.renderer.clone();
        let paint = CallbackFn::new(move |info, _| {
            let v = info.viewport_in_pixels();
            let size = (v.width_px as u32, v.height_px as u32);
            match &*renderer.lock().unwrap() {
                Some(r) if sphere => r.draw_equirect(&view, size, true),
                Some(r) => r.draw(&view, size, true),
                None => {}
            }
        });
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(paint),
        });
        // Un clic qui ferme un menu, quitte un champ ou renonce à une touche ne désigne personne.
        let ctx = ui.ctx();
        let closes = egui::Popup::is_any_open(ctx) || ctx.text_edit_focused() || self.learning();
        let frame = self.session.as_ref().map(|s| s.frame);
        self.chase.screen = frame.filter(|_| !sphere && !closes).map(|f| (f, view));
        if !sphere {
            self.subject_marks(ui, rect, &view);
        }
        let pill = match self.session.as_ref().is_some_and(|s| s.trial.is_some()) {
            true => Some(self.hint(Text::TrialView, Shortcut::Point)),
            false => self.subject_is_lost().then(|| t(Text::SubjectLost).into()),
        };
        if let Some(text) = pill {
            let font = FontId::proportional(14.0);
            let text = ui.painter().layout_no_wrap(text, font, widgets::TEXT);
            let back = Rect::from_center_size(
                pos2(rect.center().x, rect.bottom() - 28.0),
                text.size() + vec2(24.0, 12.0),
            );
            let fill = widgets::PANEL.gamma_multiply(0.85);
            ui.painter().rect_filled(back, 8.0, fill);
            ui.put(back, egui::Label::new(text).selectable(false));
        }
        if self.opening.is_some() {
            self.wait(ui, area);
        }
    }

    fn shown_view(&mut self, ui: &Ui) -> View {
        let view = self.gliding_view(ui);
        let (id, ease) = (Id::unique("poisson"), egui::emath::easing::cubic_in_out);
        let ctx = ui.ctx();
        let fish = ctx.animate_bool_with_time_and_easing(id, view.fish > 0.0, FISH_S, ease);
        View { fish, ..view }
    }

    fn wait(&self, ui: &mut Ui, area: Rect) {
        let c = area.center();
        ui.put(
            Rect::from_center_size(c, vec2(32.0, 32.0)),
            egui::Spinner::new().size(32.0).color(widgets::ACCENT),
        );
    }

    fn welcome(&mut self, ui: &mut Ui, area: Rect) {
        if self.opening.is_some() {
            self.wait(ui, area);
            return;
        }
        let c = area.center();
        let p = ui.painter();
        p.text(
            c - vec2(0.0, 34.0),
            Align2::CENTER_CENTER,
            t(Text::Welcome),
            FontId::proportional(20.0),
            widgets::TEXT,
        );
        // winit ne reçoit pas les fichiers déposés sous Wayland.
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            p.text(
                c + vec2(0.0, 58.0),
                Align2::CENTER_CENTER,
                t(Text::DropHere),
                FontId::proportional(14.0),
                widgets::WEAK,
            );
        }
        let button_rect = Rect::from_center_size(c + vec2(0.0, 14.0), vec2(120.0, 34.0));
        let mut clicked = false;
        Self::row(
            ui,
            button_rect,
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                clicked = widgets::button(
                    ui,
                    widgets::Look::Primary,
                    widgets::Icon::Folder,
                    t(Text::Open),
                    &self.hint(Text::OpenHint, Shortcut::Open),
                )
                .clicked();
            },
        );
        if clicked {
            let ctx = ui.ctx().clone();
            self.pick(&ctx, Pick::Clip);
        }
    }
}
