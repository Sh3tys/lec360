//! Couleurs, icônes et boutons de lec360.

use crate::framing::Curve;
use crate::i18n::{Key as Text, t};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Pos2, Rect, Response, Role, Sense,
    Shape, Stroke, TextStyle, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use std::path::Path;

pub const BACK: Color32 = Color32::from_rgb(11, 12, 14);
pub const PANEL: Color32 = Color32::from_rgb(21, 23, 26);
pub const RAISED: Color32 = Color32::from_rgb(36, 39, 44);
pub const TEXT: Color32 = Color32::from_rgb(232, 234, 237);
pub const WEAK: Color32 = Color32::from_rgb(146, 151, 160);
pub const ACCENT: Color32 = Color32::from_rgb(255, 178, 36);
pub const ON_ACCENT: Color32 = Color32::from_rgb(30, 20, 0);
pub const ERROR: Color32 = Color32::from_rgb(255, 122, 107);

pub fn install_theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    // La police du texte n'a pas les flèches ; celle à chasse fixe, si.
    let mut fonts = egui::FontDefinitions::default();
    if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
        list.push("Hack".into());
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, 12.0, FontFamily::Proportional),
            (TextStyle::Body, 14.5, FontFamily::Proportional),
            (TextStyle::Button, 14.5, FontFamily::Proportional),
            (TextStyle::Heading, 20.0, FontFamily::Proportional),
            (TextStyle::Monospace, 13.5, FontFamily::Monospace),
        ]
        .map(|(style, size, family)| (style, FontId::new(size, family)))
        .into();
        s.spacing.item_spacing = vec2(6.0, 6.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        // Une fine barre dit qu'il y a une suite, sans attendre que la souris passe dessus.
        s.spacing.scroll.dormant_handle_opacity = 0.5;
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXT);
        v.weak_text_color = Some(WEAK);
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BACK;
        v.window_stroke = Stroke::new(1.0, RAISED);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
            &mut v.widgets.noninteractive,
        ] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(50, 54, 61);
        v.widgets.hovered.bg_stroke = Stroke::NONE;
        v.widgets.active.bg_stroke = Stroke::NONE;
    });
}

pub fn modal<R>(
    ctx: &egui::Context,
    name: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::ModalResponse<R> {
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(22.0);
    let room = ctx.content_rect().height() - 80.0;
    let content = egui::ScrollArea::vertical().min_scrolled_height(room);
    egui::Modal::new(egui::Id::unique(name))
        .frame(frame)
        .show(ctx, |ui| content.show(ui, add).inner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    None,
    Folder,
    Play,
    Pause,
    Sound,
    Muted,
    Camera,
    Export,
    Left,
    Right,
    Fullscreen,
    Help,
    AddPoint,
    Point,
    Star,
    Fish,
    Curve(Curve),
    Gear,
    Close,
}

impl Icon {
    pub fn paint(self, p: &egui::Painter, c: Pos2, color: Color32) {
        let at = |x: f32, y: f32| c + vec2(x, y);
        let line = Stroke::new(1.6, color);
        let path = |points: &[(f32, f32)]| {
            p.add(Shape::line(
                points.iter().map(|&(x, y)| at(x, y)).collect(),
                line,
            ));
        };
        let fill = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| at(x, y)).collect();
            p.add(Shape::convex_polygon(points, color, Stroke::NONE));
        };
        let bar = |x: f32, y: f32, w: f32, h: f32| {
            p.rect_filled(Rect::from_min_size(at(x, y), vec2(w, h)), 1.0, color);
        };
        match self {
            Icon::None => {}
            Icon::Folder => path(&[
                (-8.0, 6.0),
                (-8.0, -6.0),
                (-3.0, -6.0),
                (-1.0, -3.5),
                (8.0, -3.5),
                (8.0, 6.0),
                (-8.0, 6.0),
            ]),
            Icon::Play => fill(&[(-5.0, -7.5), (8.0, 0.0), (-5.0, 7.5)]),
            Icon::Pause => {
                bar(-6.0, -7.0, 4.0, 14.0);
                bar(2.0, -7.0, 4.0, 14.0);
            }
            Icon::Sound | Icon::Muted => {
                bar(-8.0, -3.0, 4.0, 6.0);
                fill(&[(-5.0, -3.0), (0.0, -7.0), (0.0, 7.0), (-5.0, 3.0)]);
                if self == Icon::Muted {
                    path(&[(3.5, -3.0), (9.0, 3.0)]);
                    path(&[(9.0, -3.0), (3.5, 3.0)]);
                } else {
                    for (r, half) in [(4.5, 0.7_f32), (8.5, 0.8)] {
                        let arc = (-4..=4).map(|i| {
                            let (s, c) = (half * i as f32 / 4.0).sin_cos();
                            (r * c - 0.5, r * s)
                        });
                        path(&arc.collect::<Vec<_>>());
                    }
                }
            }
            Icon::Camera => {
                path(&[
                    (-8.5, 6.5),
                    (-8.5, -4.0),
                    (-4.5, -4.0),
                    (-3.0, -7.0),
                    (3.0, -7.0),
                    (4.5, -4.0),
                    (8.5, -4.0),
                    (8.5, 6.5),
                    (-8.5, 6.5),
                ]);
                p.circle_stroke(at(0.0, 1.0), 3.4, line);
            }
            Icon::Export => {
                path(&[(0.0, -8.0), (0.0, 3.0)]);
                path(&[(-4.0, -4.0), (0.0, -8.0), (4.0, -4.0)]);
                path(&[(-7.0, 1.0), (-7.0, 7.0), (7.0, 7.0), (7.0, 1.0)]);
            }
            Icon::Left => path(&[(2.5, -6.0), (-3.0, 0.0), (2.5, 6.0)]),
            Icon::Right => path(&[(-2.5, -6.0), (3.0, 0.0), (-2.5, 6.0)]),
            Icon::Fullscreen => {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    path(&[(7.0 * x, 2.5 * y), (7.0 * x, 7.0 * y), (2.5 * x, 7.0 * y)]);
                }
            }
            Icon::Help => {
                p.text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    "?",
                    FontId::proportional(18.0),
                    color,
                );
            }
            Icon::AddPoint => {
                diamond(p, at(4.0, 0.0), 6.5, Color32::TRANSPARENT, line);
                path(&[(-8.5, 0.0), (-4.5, 0.0)]);
                path(&[(-6.5, -2.0), (-6.5, 2.0)]);
            }
            Icon::Point => diamond(p, c, 7.0, color, Stroke::NONE),
            Icon::Star => {
                let tip = |i: i32| {
                    let r = if i % 2 == 0 { 8.5 } else { 3.6 };
                    let (s, c) = (i as f32 * std::f32::consts::PI / 5.0).sin_cos();
                    (r * s, 0.8 - r * c)
                };
                path(&(0..=10).map(tip).collect::<Vec<_>>());
            }
            Icon::Fish => {
                let side = |up: f32| {
                    let point = |i: i32| {
                        let t = i as f32 / 14.0 * 1.28;
                        (t * 13.6 - 8.8, up * (t * std::f32::consts::PI).sin())
                    };
                    (0..=14).map(point).collect::<Vec<_>>()
                };
                let mut outline = side(5.6);
                outline.extend(side(-5.6).into_iter().rev());
                path(&outline);
                p.circle_filled(at(-4.6, -1.2), 1.1, color);
            }
            Icon::Curve(curve) => {
                let point = |i: u8| {
                    let t = f32::from(i) / 64.0;
                    (17.0 * t - 8.5, 5.5 - 11.0 * curve.at(t))
                };
                path(&(0..=64).map(point).collect::<Vec<_>>());
            }
            Icon::Gear => {
                p.circle_stroke(c, 5.4, line);
                p.circle_stroke(c, 1.9, line);
                for i in 0..8 {
                    let tooth = egui::Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                    p.line_segment([c + tooth * 5.8, c + tooth * 8.6], Stroke::new(2.6, color));
                }
            }
            Icon::Close => {
                path(&[(-4.5, -4.5), (4.5, 4.5)]);
                path(&[(4.5, -4.5), (-4.5, 4.5)]);
            }
        }
    }
}

pub fn diamond(p: &egui::Painter, c: Pos2, r: f32, fill: Color32, stroke: Stroke) {
    let points = vec![
        c - vec2(0.0, r),
        c + vec2(r, 0.0),
        c + vec2(0.0, r),
        c - vec2(r, 0.0),
    ];
    p.add(Shape::convex_polygon(points, fill, stroke));
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Quiet,
    Toggle(bool),
    Primary,
}

/// Bouton à icône, avec ou sans texte. `label` est lu par les lecteurs d'écran.
pub fn button(ui: &mut Ui, look: Look, icon: Icon, text: &str, label: &str) -> Response {
    let font = TextStyle::Button.resolve(ui.style());
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let icon_width = if icon == Icon::None { 0.0 } else { 20.0 };
    let gap = if icon != Icon::None && !text.is_empty() {
        7.0
    } else {
        0.0
    };
    let pad = if text.is_empty() { 7.0 } else { 12.0 };
    let mut size = vec2(icon_width + gap + galley.size().x + 2.0 * pad, 34.0);
    if ui.layout().cross_justify {
        size.x = size.x.max(ui.available_width());
    }
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| match look {
        Look::Toggle(on) => WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), on, label),
        _ => WidgetInfo::labeled(Role::Button, ui.is_enabled(), label),
    });
    let hot = response.hovered() || response.has_focus();
    let (fill, color) = match look {
        Look::Primary if hot => (Color32::from_rgb(255, 197, 92), ON_ACCENT),
        Look::Primary => (ACCENT, ON_ACCENT),
        Look::Toggle(true) => (ACCENT.gamma_multiply(if hot { 0.3 } else { 0.2 }), ACCENT),
        _ if hot => (RAISED, TEXT),
        Look::Toggle(false) => (Color32::TRANSPARENT, WEAK),
        Look::Quiet => (Color32::TRANSPARENT, TEXT),
    };
    let p = ui.painter();
    p.rect_filled(rect, 8.0, fill);
    if response.has_focus() {
        p.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.5, ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    icon.paint(p, pos2(rect.left() + pad + 10.0, rect.center().y), color);
    let text_at = pos2(
        rect.left() + pad + icon_width + gap,
        rect.center().y - galley.size().y / 2.0,
    );
    p.galley(text_at, galley, color);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn choice<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, impl AsRef<str>)]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (option, name) in options {
            let (look, name) = (Look::Toggle(value == option), name.as_ref());
            if button(ui, look, Icon::None, name, name).clicked() {
                *value = *option;
            }
        }
    });
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    ui.strong(text);
}

pub fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).small().weak()).wrap());
}

pub fn folder(ui: &mut Ui, dir: &Path) -> bool {
    title(ui, t(Text::SaveIn));
    #[cfg(target_os = "macos")]
    let name = crate::mac::folder_name(dir);
    #[cfg(not(target_os = "macos"))]
    let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
    let name = match name.char_indices().nth(24) {
        Some((cut, _)) => format!("{}…", &name[..cut]),
        None => name.to_string(),
    };
    let label = format!("{} : {name}", t(Text::ChangeFolder));
    button(ui, Look::Quiet, Icon::Folder, &name, &label)
        .on_hover_text(format!("{}\n{}", dir.display(), t(Text::ChangeFolder)))
        .clicked()
}

pub fn fit((w, h): (u32, u32), area: Rect) -> Rect {
    let scale = (area.width() / w as f32).min(area.height() / h as f32);
    Rect::from_center_size(area.center(), Vec2::new(w as f32, h as f32) * scale)
}
