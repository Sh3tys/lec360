//! Panneau photo.

use super::widgets::{self, Icon, Look, button, choice};
use super::{Action, App, Notice, Panel, Pick, background};
use crate::framing::Aspect;
use crate::i18n::{Key as Text, t};
use crate::photo::{self, Format, Size};
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

pub(super) struct Photo {
    pub aspect: Aspect,
    pub size: Size,
    format: Format,
    pub saving: Option<Receiver<std::io::Result<PathBuf>>>,
}

impl Default for Photo {
    fn default() -> Photo {
        Photo {
            aspect: Aspect::Wide16x9,
            size: Size::Natural,
            format: Format::Png,
            saving: None,
        }
    }
}

impl App {
    pub(super) fn shown_ratio(&self) -> (u32, u32) {
        match (self.panel, &self.session) {
            (Some(Panel::Photo), _) if self.photo.size == Size::Full360 => (2, 1),
            (Some(Panel::Photo), _) => self.photo.aspect.ratio(),
            (_, Some(session)) => session.shot.aspect.ratio(),
            _ => (16, 9),
        }
    }

    pub(super) fn shows_sphere(&self) -> bool {
        self.panel == Some(Panel::Photo) && self.photo.size == Size::Full360
    }

    pub(super) fn open_photo(&mut self) {
        let Some(session) = &self.session else {
            return;
        };
        self.player.set_paused(true);
        self.photo.aspect = session.shot.aspect;
        self.panel = Some(Panel::Photo);
    }

    pub(super) fn photo_panel(&mut self, ui: &mut Ui) {
        let session = self.session.as_ref().unwrap();
        let layout = session.clip.mode.layout();
        let (fov, photo) = (session.framing().fov, &mut self.photo);
        let full = photo.size == Size::Full360;
        widgets::title(ui, t(Text::SizeLabel));
        choice(
            ui,
            &mut photo.size,
            &[
                (Size::Natural, t(Text::SizeNatural)),
                (Size::Large4k, "4K"),
                (Size::Full360, t(Text::SizeFull)),
            ],
        );
        let (w, h) = photo.size.pixels(fov, photo.aspect, &layout);
        let note = match photo.size {
            Size::Natural => Text::SizeNaturalNote,
            Size::Large4k => Text::SizeLargeNote,
            Size::Full360 => Text::SizeFullNote,
        };
        widgets::note(ui, &format!("{w} x {h}. {}", t(note)));
        ui.add_enabled_ui(!full, |ui| {
            widgets::title(ui, t(Text::AspectHint));
            let shapes = Aspect::ALL.map(|a| (a, super::aspect_name(a)));
            choice(ui, &mut photo.aspect, &shapes);
            widgets::title(ui, t(Text::FileType));
            let mut format = if full { Format::Jpeg } else { photo.format };
            choice(
                ui,
                &mut format,
                &[(Format::Png, "PNG"), (Format::Jpeg, "JPEG")],
            );
            if !full {
                photo.format = format;
            }
        });
        widgets::note(ui, t(Text::FileTypeNote));
        let ctx = ui.ctx().clone();
        if widgets::folder(ui, &self.photo_dir) {
            self.pick(&ctx, Pick::PhotoDir);
        }
    }

    pub(super) fn photo_button(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let busy = self.photo.saving.is_some() || !self.ready;
        let save = t(Text::PhotoSave);
        let clicked = ui
            .add_enabled_ui(!busy, |ui| {
                button(ui, Look::Primary, Icon::Camera, save, save).clicked()
            })
            .inner;
        if clicked {
            self.take_photo(&ctx);
        }
    }

    fn take_photo(&mut self, ctx: &egui::Context) {
        let Some(session) = &self.session else {
            return;
        };
        let kind = self.photo.size;
        let view = match kind {
            Size::Full360 => session.level_view(),
            _ => session.view(),
        };
        let layout = session.clip.mode.layout();
        let pixels = kind.pixels(view.fov, self.photo.aspect, &layout);
        let picture = match &*self.renderer.lock().unwrap() {
            Some(r) => photo::render(r, &self.gl, &view, pixels, kind),
            None => return,
        };
        let picture = match picture {
            Ok(picture) => picture,
            Err(e) => return self.fail(format!("{} : {e}", t(Text::ErrPhoto))),
        };
        let clip = session.clip.path.file_stem().unwrap_or_default();
        let clip = clip.to_string_lossy().into_owned();
        let (format, dir) = (self.photo.format, self.photo_dir.clone());
        // Compresser une grande image prend un moment : la fenêtre n'attend pas.
        self.photo.saving = Some(background(ctx, move || {
            photo::save(&picture, format, kind, &dir, &clip)
        }));
    }

    pub(super) fn photo_tick(&mut self) {
        let saving = self.photo.saving.as_ref();
        let Some(result) = saving.and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.photo.saving = None;
        match result {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                self.notice = Some(Notice {
                    text: format!("{} : {name}", t(Text::PhotoSaved)),
                    action: path.parent().map(|dir| Action::OpenFolder(dir.into())),
                    ..Notice::default()
                });
            }
            Err(e) => self.fail(format!("{} : {e}", t(Text::ErrPhoto))),
        }
    }
}
