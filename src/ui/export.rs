//! Panneau d'export et suivi de l'export en cours.

use super::widgets::{self, Icon, Look, button, choice};
use super::{Action, App, Notice, Pick, clock};
use crate::export::{self, Codec, Event, Export, Job, Problem, Quality};
use crate::i18n::{Key as Text, describe_problem, t};
use eframe::egui::{self, Ui, ViewportCommand, vec2};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

const SIZES: [(u32, &str); 3] = [(1080, "1080p"), (1440, "1440p"), (2160, "4K")];

#[derive(Serialize, Deserialize)]
pub(super) struct Settings {
    short_side: u32,
    codec: Codec,
    quality: Quality,
    #[serde(skip)]
    pub name: String,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            short_side: 1080,
            codec: Codec::H264,
            quality: Quality::Standard,
            name: String::new(),
        }
    }
}

impl Settings {
    /// Lus dans un fichier, ils peuvent dire n'importe quoi.
    pub fn valid(&self) -> bool {
        SIZES.iter().any(|(side, _)| *side == self.short_side)
    }
}

pub(super) struct Running {
    export: Export,
    done: u32,
    total: u32,
    /// Fin de la première image : la préparation ne compte pas dans le temps restant.
    first: Option<Instant>,
}

impl Running {
    pub fn percent(&self) -> String {
        format!("{} %", self.done * 100 / self.total)
    }
}

pub(super) fn default_name(clip: &Path) -> String {
    format!(
        "{}_lec360",
        clip.file_stem().unwrap_or_default().to_string_lossy()
    )
}

/// « 2 min 10 s », arrondi à 5 s près pour ne pas clignoter.
fn duration(seconds: f64) -> String {
    let s = (seconds / 5.0).ceil() as u64 * 5;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02} s"),
        (h, m, _) => format!("{h} h {m:02} min"),
    }
}

impl App {
    pub(super) fn exporting(&self) -> bool {
        self.running.is_some() || self.chase.waiting.is_some()
    }

    pub(super) fn export_panel(&mut self, ui: &mut Ui) {
        if self.exporting() {
            self.export_progress(ui);
            return;
        }
        let session = self.session.as_ref().unwrap();
        let s = &mut self.export;
        ui.add_space(8.0);
        let best = (2160, Codec::H265, Quality::Max);
        let on = (s.short_side, s.codec, s.quality) == best;
        let name = t(Text::BestQuality);
        if button(ui, Look::Toggle(on), Icon::Star, name, name).clicked() {
            (s.short_side, s.codec, s.quality) = best;
        }
        widgets::note(ui, t(Text::BestQualityNote));

        widgets::title(ui, t(Text::SizeLabel));
        choice(ui, &mut s.short_side, &SIZES);
        let (w, h) = session.shot.aspect.size(s.short_side as f32);
        let (start, end) = session.shot.trim;
        let length = clock(end - start + 1, session.clip.rate());
        widgets::note(ui, &format!("{w} x {h}, {} {length}", t(Text::Length)));

        widgets::title(ui, t(Text::FileType));
        let codecs = [(Codec::H264, "H.264"), (Codec::H265, "H.265")];
        choice(ui, &mut s.codec, &codecs);
        let note = match s.codec {
            Codec::H264 => Text::H264Note,
            Codec::H265 => Text::H265Note,
        };
        widgets::note(ui, t(note));

        widgets::title(ui, t(Text::QualityLabel));
        choice(
            ui,
            &mut s.quality,
            &[
                (Quality::Light, t(Text::QualityLight)),
                (Quality::Standard, t(Text::QualityStandard)),
                (Quality::High, t(Text::QualityHigh)),
                (Quality::Max, t(Text::QualityMax)),
            ],
        );

        widgets::title(ui, t(Text::FileName));
        ui.add(
            egui::TextEdit::singleline(&mut s.name)
                .margin(vec2(10.0, 8.0))
                .desired_width(f32::INFINITY),
        )
        .accessible_name(t(Text::Name));
        let ctx = ui.ctx().clone();
        if widgets::folder(ui, &self.video_dir) {
            self.pick(&ctx, Pick::VideoDir);
        }
    }

    pub(super) fn export_button(&mut self, ui: &mut Ui) {
        if self.exporting() {
            return;
        }
        let name = t(Text::StartExport);
        if button(ui, Look::Primary, Icon::Export, name, name).clicked() {
            let job = self.job();
            // Sans la fin du suivi, la vue resterait en chemin.
            match self.still_following() {
                Some(_) => self.chase.waiting = Some(job),
                None => self.start_export(job),
            }
        }
    }

    fn job(&self) -> Job {
        let session = self.session.as_ref().unwrap();
        let typed = self.export.name.trim().replace('/', "-");
        let name = match typed.is_empty() {
            true => default_name(&session.clip.path),
            false => typed,
        };
        Job {
            clip: session.clip.clone(),
            shot: session.shot.clone(),
            track: session.track.clone(),
            short_side: self.export.short_side,
            codec: self.export.codec,
            quality: self.export.quality,
            dir: self.video_dir.clone(),
            name,
        }
    }

    pub(super) fn start_export(&mut self, job: Job) {
        self.notice = None;
        self.remember();
        self.running = Some(Running {
            export: export::start(job),
            done: 0,
            total: 1,
            first: None,
        });
    }

    fn export_progress(&mut self, ui: &mut Ui) {
        let (part, text) = match &self.running {
            None => {
                let asked = self.chase.waiting.as_ref();
                let part = asked.and_then(|j| j.shot.still_following()).unwrap_or(1.0);
                let percent = (part * 100.0) as u32;
                (part, format!("{} : {percent} %", t(Text::SubjectProgress)))
            }
            Some(running) => {
                let text = match (running.done, running.first) {
                    (0, _) | (_, None) => t(Text::Preparing).to_owned(),
                    (done, _) if done == running.total => t(Text::Finishing).to_owned(),
                    (done, Some(first)) => {
                        let each = first.elapsed().as_secs_f64() / (done - 1).max(1) as f64;
                        let left = duration(each * (running.total - done) as f64);
                        format!("{}. {} {left}", running.percent(), t(Text::Remaining))
                    }
                };
                (running.done as f32 / running.total as f32, text)
            }
        };
        ui.add_space(16.0);
        ui.add(
            egui::ProgressBar::new(part)
                .desired_height(10.0)
                .fill(widgets::ACCENT),
        );
        ui.label(text);
        widgets::note(ui, t(Text::KeepUsing));
        ui.add_space(12.0);
        let name = t(Text::CancelExport);
        if button(ui, Look::Toggle(false), Icon::Close, name, name).clicked() {
            match &self.running {
                Some(running) => running.export.cancel(),
                None => self.chase.waiting = None,
            }
        }
    }

    pub(super) fn export_tick(&mut self, ctx: &egui::Context) {
        let Some(running) = &mut self.running else {
            return;
        };
        let end = loop {
            match running.export.events.try_recv() {
                Ok(Event::Progress { done, total }) => {
                    // Un autre encodeur reprend la vidéo au début.
                    running.first.take_if(|_| done < running.done);
                    running.first.get_or_insert_with(Instant::now);
                    (running.done, running.total) = (done, total);
                }
                Ok(end) => break end,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(200));
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    break Event::Failed(Problem::Other(String::new()));
                }
            }
        };
        self.running = None;
        self.quitting = false;
        match end {
            Event::Finished { file, repaired } => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                let mut text = format!("{} : {name}", t(Text::ExportDone));
                if repaired {
                    text += &format!("\n\n{}", t(Text::ExportRepaired));
                }
                self.notice = Some(Notice {
                    text,
                    action: file.parent().map(|dir| Action::OpenFolder(dir.into())),
                    ..Notice::default()
                });
            }
            Event::Failed(problem) => self.fail(describe_problem(&problem)),
            Event::Cancelled | Event::Progress { .. } => {}
        }
    }

    pub(super) fn guard_closing(&mut self, ctx: &egui::Context) {
        if !self.exporting() || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        // Réduite, la fenêtre reçoit la même demande à chaque passage : une seule suffit.
        if !self.quitting {
            self.quitting = true;
            let call = ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical);
            for order in [
                ViewportCommand::Minimized(false),
                call,
                ViewportCommand::Focus,
            ] {
                ctx.send_viewport_cmd(order);
            }
        }
    }

    pub(super) fn quit_question(&mut self, ctx: &egui::Context) {
        if !self.quitting {
            return;
        }
        let response = widgets::modal(ctx, "quitter", |ui| {
            ui.set_max_width(400.0);
            ui.heading(t(Text::QuitTitle));
            ui.add_space(4.0);
            ui.label(t(Text::QuitText));
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let (stay, leave) = (t(Text::QuitStay), t(Text::QuitLeave));
                if button(ui, Look::Primary, Icon::None, stay, stay).clicked() {
                    self.quitting = false;
                }
                button(ui, Look::Quiet, Icon::None, leave, leave).clicked()
            })
            .inner
        });
        if response.inner {
            (self.running, self.chase.waiting) = (None, None);
            self.quitting = false;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if response.should_close() {
            self.quitting = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_time_is_readable() {
        assert_eq!(duration(0.4), "5 s");
        assert_eq!(duration(127.0), "2 min 10 s");
        assert_eq!(duration(3661.0), "1 h 01 min");
    }
}
