//! Paramètres : le cadre autour du sujet et les raccourcis du clavier.

use super::widgets::{self, Icon, Look, button};
use super::{App, Panel};
use crate::folder;
use crate::i18n::{Key as Text, lang, t};
use crate::shortcuts::{Changes, GROUPS, Keys, Press, Shortcut};
use eframe::egui::{self, Align, FontId, Key, Layout, RichText, Stroke, Ui, vec2};
use std::path::PathBuf;

pub(super) const KEYS: &str = "touches.json";
const KEY_SIZE: f32 = 13.5;

#[derive(Default)]
pub(super) struct Learning {
    shortcut: Option<Shortcut>,
    swapped: Option<String>,
}

impl App {
    fn keys_file(&self) -> PathBuf {
        self.config_dir.join(KEYS)
    }

    pub(super) fn restore_keys(&mut self) {
        let text = std::fs::read(self.keys_file()).unwrap_or_default();
        if let Ok(changes) = serde_json::from_slice::<Changes>(&text) {
            self.keys = Keys::default().with(&changes);
        }
    }

    fn set_keys(&mut self, keys: Keys) {
        self.keys = keys;
        let text = serde_json::to_vec(&self.keys.changes(lang())).unwrap_or_default();
        if let Err(e) = folder::write_atomic(&self.keys_file(), &text) {
            self.fail(format!("{} : {e}", t(Text::ErrSave)));
        }
    }

    pub(super) fn learning(&self) -> bool {
        self.learning.shortcut.is_some()
    }

    /// Vrai si une touche était attendue : ces appuis n'ont alors pas d'autre effet.
    pub(super) fn learn(&mut self, presses: &[(Press, bool)]) -> bool {
        self.learning
            .shortcut
            .take_if(|_| self.panel != Some(Panel::Settings));
        let Some(shortcut) = self.learning.shortcut else {
            return false;
        };
        for (press, _) in presses.iter().filter(|(_, repeat)| !repeat) {
            if press.key == Key::Escape {
                self.learning.shortcut = None;
            } else if press.usable() {
                let mut keys = self.keys.clone();
                let other = keys.set(shortcut, *press);
                self.learning = Learning {
                    shortcut: None,
                    swapped: other.map(|other| {
                        let text = t(Text::KeysSwapped).replace("{key}", &press.name());
                        text.replace("{what}", other.label())
                    }),
                };
                self.set_keys(keys);
            } else {
                continue;
            }
            break;
        }
        true
    }

    pub(super) fn open_settings(&mut self) {
        self.learning = Learning::default();
        self.panel = Some(Panel::Settings);
    }

    pub(super) fn settings_panel(&mut self, ui: &mut Ui) {
        if ui.input(|i| i.pointer.any_pressed()) {
            self.learning.shortcut = None;
        }
        ui.horizontal(|ui| {
            ui.label(t(Text::SubjectFrame));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ways = [(false, t(Text::FrameBriefly)), (true, t(Text::FrameAlways))];
                widgets::choice(ui, &mut self.keep_frame, &ways);
            });
        });
        widgets::note(ui, t(Text::SubjectFrameNote));
        ui.add_space(8.0);
        let note = match (&self.learning.swapped, self.learning.shortcut) {
            (Some(swapped), _) => swapped,
            (None, Some(_)) => t(Text::PressKey),
            (None, None) => t(Text::SettingsNote),
        };
        widgets::note(ui, note);
        for (title, rows) in GROUPS {
            widgets::title(ui, t(title));
            for (what, shortcuts) in rows {
                self.key_row(ui, t(*what), shortcuts);
            }
        }
        ui.add_space(12.0);
        let original = t(Text::OriginalKeys);
        if self.keys != Keys::default()
            && button(ui, Look::Quiet, Icon::None, original, original).clicked()
        {
            self.learning = Learning::default();
            self.set_keys(Keys::default());
        }
    }

    fn key_row(&mut self, ui: &mut Ui, what: &str, shortcuts: &[Shortcut]) {
        let size = vec2(ui.available_width(), 25.0);
        ui.spacing_mut().interact_size.y = size.y;
        ui.spacing_mut().item_spacing = vec2(4.0, 3.0);
        ui.spacing_mut().button_padding = vec2(10.0, 2.0);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.label(what);
            let font = FontId::proportional(KEY_SIZE);
            let width = |s: &Shortcut| {
                let name = self.keys.press(*s).name();
                let text = ui
                    .painter()
                    .layout_no_wrap(name, font.clone(), widgets::TEXT);
                text.size().x + 24.0
            };
            if shortcuts.iter().map(width).sum::<f32>() > ui.available_width() {
                ui.with_layout(Layout::top_down(Align::Max), |ui| {
                    shortcuts.iter().for_each(|s| self.key_cap(ui, *s));
                });
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    shortcuts.iter().rev().for_each(|s| self.key_cap(ui, *s));
                });
            }
        });
    }

    fn key_cap(&mut self, ui: &mut Ui, shortcut: Shortcut) {
        let name = self.keys.press(shortcut).name();
        let waiting = self.learning.shortcut == Some(shortcut);
        let shown = RichText::new(if waiting { "…" } else { &name }).size(KEY_SIZE);
        let mut cap = egui::Button::new(shown).min_size(vec2(36.0, 25.0));
        if waiting {
            cap = cap.stroke(Stroke::new(1.5, widgets::ACCENT));
        }
        let cap = ui.add(cap);
        let cap = cap.accessible_name(format!("{} : {name}", shortcut.label()));
        if cap.clicked() {
            // Sinon Espace ou Entrée appuierait encore sur ce bouton.
            cap.surrender_focus();
            self.learning = Learning {
                shortcut: Some(shortcut),
                swapped: None,
            };
        }
    }
}
