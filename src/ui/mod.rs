//! Fenêtre de lec360.

mod export;
mod photo;
mod settings;
mod subject;
mod timeline;
mod view;
mod widgets;

use crate::framing::{Aspect, Follow};
use crate::i18n::{Key as Text, describe, t};
use crate::orientation::Track;
use crate::pinch::Pinch;
use crate::player::{GetProc, Player, RETRY};
use crate::probe::{ClipError, ClipInfo, probe};
use crate::render::{Renderer, Source};
use crate::session::Session;
use crate::shortcuts::{Keys, Press, Shortcut};
use crate::{folder, framing::Shot, gpmf, project};
use eframe::egui::{
    self, Align, Align2, FontId, Id, Key, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2,
};
use egui::ViewportCommand as Command;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use widgets::{Icon, Look, button};

pub const SMALLEST: [f32; 2] = [900.0, 520.0];
const TOP: f32 = 50.0;
const BOTTOM: f32 = 126.0;
const SIDE: f32 = 320.0;
const HIDE_AFTER_S: f32 = 2.5;
const SAVE_EVERY: Duration = Duration::from_secs(1);
const GESTURE_ENDS: Duration = Duration::from_millis(400);

#[derive(Default)]
struct Notice {
    text: String,
    error: bool,
    action: Option<Action>,
    until: Option<f64>,
}

#[derive(Clone)]
enum Action {
    OpenFolder(PathBuf),
    FollowAnyway(subject::Click),
    UndoPick,
}

const CHOICES: &str = "choix.json";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel {
    Photo,
    Export,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    Clip,
    PhotoDir,
    VideoDir,
}

struct Opened {
    clip: ClipInfo,
    track: Option<Arc<Track>>,
    folder: Vec<PathBuf>,
}

pub struct App {
    // Libérés avant le contexte OpenGL, dans cet ordre.
    renderer: Arc<Mutex<Option<Renderer>>>,
    player: Player,
    gl: Arc<eframe::glow::Context>,
    session: Option<Session>,
    /// Réglages tels qu'ils sont sur le disque, et moment de la dernière écriture.
    saved: Option<(Shot, Instant)>,
    save_failed: bool,
    pub data_dir: PathBuf,
    /// La texture montre bien le clip ouvert, et plus le précédent.
    ready: bool,
    opening: Option<Receiver<Result<Opened, ClipError>>>,
    picking: Option<(Pick, Receiver<Option<PathBuf>>)>,
    folder: Vec<PathBuf>,
    thumbs: timeline::Thumbs,
    pub cache_dir: PathBuf,
    pub config_dir: PathBuf,
    notice: Option<Notice>,
    /// Image visée pendant qu'on déplace le curseur, et si elle a été demandée exactement.
    scrub: Option<(u32, bool)>,
    resume_after_scrub: bool,
    /// La lecture est partie d'avant la fin de la découpe : elle s'y arrêtera.
    bounded: bool,
    grab: f32,
    muted: bool,
    pub pinch: Option<Pinch>,
    pinched: f64,
    fullscreen: bool,
    /// Dernier état annoncé par le bureau.
    desktop_fullscreen: Option<bool>,
    keys: Keys,
    learning: settings::Learning,
    keep_frame: bool,
    help: bool,
    panel: Option<Panel>,
    photo: photo::Photo,
    pub photo_dir: PathBuf,
    export: export::Settings,
    pub video_dir: PathBuf,
    /// Dossiers des photos et des vidéos absents au lancement, comme ceux d'une clé USB débranchée.
    absent: [Option<PathBuf>; 2],
    running: Option<export::Running>,
    chase: subject::Chase,
    quitting: bool,
    /// Début du contrôle de fluidité, puis images perdues à ce moment et à la dernière image.
    drops: (f64, i64, i64),
    warned_slow: bool,
}

fn show_folder(dir: PathBuf) {
    let mut open = std::process::Command::new(if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    });
    // `status` attend la fin, pour ne pas laisser de processus fantôme.
    std::thread::spawn(move || open.arg(dir).status());
}

fn background<T: Send + 'static>(
    ctx: &egui::Context,
    work: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (tx, rx) = channel();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let _ = tx.send(work());
        ctx.request_repaint();
    });
    rx
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        gl: Arc<eframe::glow::Context>,
        get_proc: GetProc,
    ) -> Result<App, String> {
        widgets::install_theme(ctx);
        let repaint = ctx.clone();
        Ok(App {
            renderer: Arc::default(),
            player: Player::new(gl.clone(), get_proc, move || repaint.request_repaint())?,
            gl,
            session: None,
            saved: None,
            save_failed: false,
            data_dir: folder::own_dir("XDG_DATA_HOME", ".local/share").join("v2"),
            ready: false,
            opening: None,
            picking: None,
            folder: Vec::new(),
            thumbs: timeline::Thumbs::default(),
            cache_dir: folder::own_dir("XDG_CACHE_HOME", ".cache"),
            config_dir: folder::own_dir("XDG_CONFIG_HOME", ".config").join("v2"),
            notice: None,
            scrub: None,
            resume_after_scrub: false,
            bounded: false,
            grab: 0.0,
            muted: false,
            pinch: None,
            pinched: f64::NEG_INFINITY,
            fullscreen: false,
            desktop_fullscreen: None,
            keys: Keys::default(),
            learning: settings::Learning::default(),
            keep_frame: true,
            help: false,
            panel: None,
            photo: photo::Photo::default(),
            photo_dir: folder::user_dir("PICTURES"),
            export: export::Settings::default(),
            video_dir: folder::user_dir("VIDEOS"),
            absent: [None, None],
            running: None,
            chase: subject::Chase::default(),
            quitting: false,
            drops: (0.0, 0, 0),
            warned_slow: false,
        })
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    pub fn player(&self) -> &Player {
        &self.player
    }

    pub fn notice_text(&self) -> Option<&str> {
        self.notice.as_ref().map(|n| n.text.as_str())
    }

    pub fn is_ready(&self) -> bool {
        self.session.is_some() && self.ready
    }

    /// Au premier lancement, part des réglages de la version 1, rangés juste au-dessus des nôtres.
    fn import(&self) {
        if let Some(old) = self.data_dir.parent() {
            project::import(old, &self.data_dir);
        }
        if let Some(old) = self
            .config_dir
            .parent()
            .filter(|_| !self.config_dir.exists())
        {
            for name in [CHOICES, settings::KEYS] {
                if let Ok(text) = std::fs::read(old.join(name)) {
                    let _ = folder::write_atomic(&self.config_dir.join(name), &text);
                }
            }
        }
    }

    pub fn restore(&mut self) {
        self.import();
        self.restore_keys();
        type Old = (export::Settings, PathBuf, PathBuf);
        type Kept = (export::Settings, PathBuf, PathBuf, bool);
        let text = std::fs::read(self.choices_file()).unwrap_or_default();
        let old = || serde_json::from_slice::<Old>(&text).map(|(e, p, v)| (e, p, v, true));
        let kept = serde_json::from_slice::<Kept>(&text).or_else(|_| old());
        let Ok((export, photos, videos, keep_frame)) = kept else {
            return;
        };
        self.keep_frame = keep_frame;
        if !export.valid() {
            return;
        }
        self.export = export;
        let dirs = [&mut self.photo_dir, &mut self.video_dir];
        for ((dir, absent), kept) in dirs.into_iter().zip(&mut self.absent).zip([photos, videos]) {
            match kept.is_dir() {
                true => *dir = kept,
                false => *absent = Some(kept),
            }
        }
    }

    fn remember(&self) {
        let [photos, videos] = &self.absent;
        let photos = photos.as_ref().unwrap_or(&self.photo_dir);
        let videos = videos.as_ref().unwrap_or(&self.video_dir);
        // Rien d'important à perdre : en cas d'échec, les anciens choix resteront.
        if let Ok(text) = serde_json::to_vec(&(&self.export, photos, videos, self.keep_frame)) {
            let _ = folder::write_atomic(&self.choices_file(), &text);
        }
    }

    fn choices_file(&self) -> PathBuf {
        self.config_dir.join(CHOICES)
    }

    /// Lit le fichier dans un autre fil ; le clip en cours reste affiché jusque-là.
    pub fn open(&mut self, ctx: &egui::Context, path: &Path) {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
        self.notice = None;
        self.opening = Some(background(ctx, move || {
            let clip = probe(&path)?;
            // Sans orientation, tout le reste marche : seuls les boutons concernés sont grisés.
            let raw = gpmf::load(&clip).unwrap_or(None);
            let track = raw.and_then(|r| Track::build(&r, clip.frames, clip.rate()));
            Ok(Opened {
                track: track.map(Arc::new),
                folder: path.parent().map(folder::clips).unwrap_or_default(),
                clip,
            })
        }));
    }

    fn pick(&mut self, ctx: &egui::Context, what: Pick) {
        if self.picking.is_some() {
            return;
        }
        let start = match what {
            Pick::Clip => self.session.as_ref().and_then(|s| s.clip.path.parent()),
            Pick::PhotoDir => Some(self.photo_dir.as_path()),
            Pick::VideoDir => Some(self.video_dir.as_path()),
        };
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = start {
            dialog = dialog.set_directory(dir);
        }
        let ask = move || match what {
            Pick::Clip => dialog.add_filter(t(Text::ClipFiles), &["360"]).pick_file(),
            Pick::PhotoDir | Pick::VideoDir => dialog.pick_folder(),
        };
        let answer = if cfg!(target_os = "macos") {
            // macOS n'ouvre ce sélecteur que depuis le fil principal.
            let (tx, rx) = channel();
            let _ = tx.send(ask());
            rx
        } else {
            background(ctx, ask)
        };
        self.picking = Some((what, answer));
    }

    fn fail(&mut self, text: String) {
        self.notice = Some(Notice {
            text,
            error: true,
            ..Notice::default()
        });
    }

    fn tick(&mut self, ctx: &egui::Context) {
        let picked = self.picking.as_ref();
        if let Some((what, path)) = picked.and_then(|(w, rx)| Some((*w, rx.try_recv().ok()?))) {
            self.picking = None;
            match (what, path) {
                (Pick::Clip, Some(path)) => self.open(ctx, &path),
                (Pick::PhotoDir, Some(dir)) => (self.photo_dir, self.absent[0]) = (dir, None),
                (Pick::VideoDir, Some(dir)) => (self.video_dir, self.absent[1]) = (dir, None),
                (_, None) => {}
            }
        }
        self.thumbs.tick(ctx);
        self.photo_tick();
        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(ctx, &path);
        }
        if let Some(result) = self.opening.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.opening = None;
            match result {
                Ok(opened) => {
                    if let Err(e) = self.start(ctx, opened) {
                        (self.session, self.panel) = (None, None);
                        self.fail(e);
                    }
                }
                Err(e) => self.fail(describe(&e)),
            }
        }
        // Une seule image par affichage : sur un ordinateur lent il y en a toujours une autre prête,
        // et la fenêtre resterait figée jusqu'à la fin du clip.
        if let Some((texture, frame)) = self.player.update() {
            self.show_frame(texture, frame);
        }
        self.stop_at_trim();
        if self.player.waiting() {
            ctx.request_repaint_after(RETRY);
        }
        if let Some(e) = self.player.take_error() {
            self.fail(e);
        }
        self.autosave(ctx);
        self.watch_speed(ctx);
    }

    fn start(&mut self, ctx: &egui::Context, opened: Opened) -> Result<(), String> {
        let Opened {
            clip,
            track,
            folder,
        } = opened;
        let forgotten = self.chase.waiting.is_some();
        self.chase.reset();
        // Neuf à chaque clip : l'effet poisson se souvient des images d'avant.
        let renderer = Renderer::new(self.gl.clone(), clip.mode.layout())?;
        *self.renderer.lock().unwrap() = Some(renderer);
        self.save_now();
        // La lecture commencera avec la première image affichée, pour ne rien rater du début.
        self.player.set_paused(true);
        self.player.open(&clip)?;
        let name = clip.path.file_name().unwrap_or_default().to_string_lossy();
        ctx.send_viewport_cmd(Command::Title(format!("{name} — lec360")));
        self.export.name = export::default_name(&clip.path);
        let shot = project::load(&self.data_dir, &clip).unwrap_or_else(|| Shot::new(clip.frames));
        if shot.trim.0 > 0 {
            self.player.seek(shot.trim.0, true);
        }
        self.saved = Some((shot.clone(), Instant::now()));
        self.save_failed = false;
        let cache = self.cache_dir.clone();
        self.thumbs.prepare(ctx, cache, clip.clone(), track.clone());
        self.session = Some(Session::new(clip, track, shot));
        self.folder = folder;
        self.ready = false;
        self.scrub = None;
        self.notice = forgotten.then(|| Notice {
            text: t(Text::ExportForgotten).into(),
            ..Notice::default()
        });
        self.warned_slow = false;
        Ok(())
    }

    fn show_frame(&mut self, texture: eframe::glow::Texture, frame: u32) {
        let (Some(session), Some(image)) = (&mut self.session, self.player.image()) else {
            return;
        };
        if let Some(r) = &mut *self.renderer.lock().unwrap() {
            let height = image.size().1;
            r.upload(Source::Rgba { texture, height }, frame);
        }
        session.frame = frame;
        if !std::mem::replace(&mut self.ready, true) {
            self.play();
        }
    }

    fn stop_at_trim(&mut self) {
        let Some(session) = self.session.as_ref().filter(|_| self.bounded) else {
            return;
        };
        let end = session.shot.trim.1;
        if self.player.target() >= end || self.player.ended() {
            self.bounded = false;
            self.player.set_paused(true);
            // Toujours : mpv a pu passer à l'image suivante avant d'apprendre la pause.
            self.player.seek(end, true);
        }
    }

    fn autosave(&mut self, ctx: &egui::Context) {
        let (Some(session), Some((shot, when))) = (&self.session, &self.saved) else {
            return;
        };
        if session.shot == *shot || self.save_failed {
            return;
        }
        match SAVE_EVERY.checked_sub(when.elapsed()) {
            Some(left) => ctx.request_repaint_after(left),
            None => self.save_now(),
        }
    }

    fn save_now(&mut self) {
        let (Some(session), Some((shot, when))) = (&self.session, &mut self.saved) else {
            return;
        };
        if session.shot == *shot {
            return;
        }
        match project::save(&self.data_dir, &session.clip, &session.shot) {
            Ok(()) => (*shot, *when) = (session.shot.clone(), Instant::now()),
            Err(e) => {
                if !std::mem::replace(&mut self.save_failed, true) {
                    self.fail(format!("{} : {e}", t(Text::ErrSave)));
                }
            }
        }
    }

    fn watch_speed(&mut self, ctx: &egui::Context) {
        let (now, since_last) = ctx.input(|i| (i.time, i.unstable_dt));
        let Some(session) = &self.session else {
            return;
        };
        let dropped = self.player.dropped();
        let (start, before, last) = &mut self.drops;
        if self.player.paused() || !self.ready {
            (*start, *before) = (now, dropped);
        } else if since_last > 0.5 {
            // Fenêtre réduite ou cachée : rien n'était dessiné, ces images perdues ne comptent pas.
            *start += f64::from(since_last);
            *before += dropped - *last;
        } else if now - *start > 4.0 && !self.warned_slow {
            let expected = (now - *start) * session.clip.rate();
            if (dropped - *before) as f64 > 0.2 * expected {
                self.warned_slow = true;
                self.notice = Some(Notice {
                    text: t(Text::SlowPlayback).into(),
                    ..Notice::default()
                });
            }
            (*start, *before) = (now, dropped);
        }
        *last = dropped;
    }

    fn play(&mut self) {
        self.player.set_paused(false);
        self.bound();
    }

    fn bound(&mut self) {
        let end = self.session.as_ref().map_or(0, |s| s.shot.trim.1);
        self.bounded = !self.player.paused() && self.player.target() < end;
    }

    fn toggle_play(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        if !self.player.paused() {
            self.player.set_paused(true);
            return;
        }
        session.forget_trial();
        if let Some(start) = session.play_from(self.player.target()) {
            self.player.seek(start, true);
        }
        self.play();
    }

    fn jump(&mut self, frame: u32) {
        if let Some(session) = &mut self.session {
            session.forget_trial();
            self.player.seek(frame, true);
            self.bound();
        }
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, on: bool) {
        self.fullscreen = on;
        ctx.send_viewport_cmd(Command::Fullscreen(on));
    }

    fn neighbour(&self, step: isize) -> Option<&PathBuf> {
        let current = &self.session.as_ref()?.clip.path;
        let here = self.folder.iter().position(|p| p == current)?;
        self.folder.get(here.checked_add_signed(step)?)
    }

    fn hint(&self, text: Text, shortcut: Shortcut) -> String {
        t(text).replace("{}", &self.keys.press(shortcut).name())
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let read = |e: &egui::Event| match e {
            egui::Event::Key {
                key,
                pressed: true,
                repeat,
                modifiers,
                ..
            } => Some((Press::of(*key, *modifiers), *repeat)),
            _ => None,
        };
        let presses: Vec<_> = ctx.input(|i| i.events.iter().filter_map(read).collect());
        if self.learn(&presses) || ctx.text_edit_focused() || self.quitting {
            return;
        }
        // Un bouton choisi au clavier garde les touches qui le commandent.
        let button = ctx.egui_wants_keyboard_input();
        let its_own = |key| {
            use Key::*;
            let own = [Space, Enter, ArrowUp, ArrowDown, ArrowLeft, ArrowRight];
            button && own.contains(&key)
        };
        for (press, repeat) in presses {
            if its_own(press.key) {
                continue;
            }
            if press.key == Key::Escape && !repeat {
                self.step_back(ctx);
            } else if let Some(shortcut) = self.keys.find(press)
                && (!repeat || shortcut.repeats())
            {
                self.perform(ctx, shortcut);
            }
        }
    }

    fn step_back(&mut self, ctx: &egui::Context) {
        if egui::Popup::is_any_open(ctx) {
            // Un menu se ferme tout seul.
        } else if self.help {
            self.help = false;
        } else if self.panel.is_some() {
            self.panel = None;
        } else if self.fullscreen {
            self.set_fullscreen(ctx, false);
        }
    }

    fn perform(&mut self, ctx: &egui::Context, shortcut: Shortcut) {
        match shortcut {
            Shortcut::Help => return self.help = !self.help,
            _ if self.help => return,
            Shortcut::Open => return self.pick(ctx, Pick::Clip),
            Shortcut::Fullscreen => return self.set_fullscreen(ctx, !self.fullscreen),
            Shortcut::Mute => return self.toggle_sound(),
            _ => {}
        }
        let Some(session) = &mut self.session else {
            return;
        };
        let five_seconds = (session.clip.rate() * 5.0).round() as i32;
        match shortcut {
            Shortcut::LeanLeft => session.roll(-1.0),
            Shortcut::LeanRight => session.roll(1.0),
            Shortcut::Fish => session.set_fish(!session.shot.fish),
            Shortcut::Point => session.put_keyframe(),
            Shortcut::Erase => {
                if let Some(frame) = session.keyframe_here() {
                    session.remove_keyframe(frame);
                }
            }
            // Juste après un clic malheureux, c'est lui qu'on annule.
            Shortcut::Undo if self.chase.drop_click() => {}
            Shortcut::Undo => _ = session.undo(),
            Shortcut::Redo => _ = session.redo(),
            Shortcut::Play => self.toggle_play(),
            Shortcut::Back => self.skip(-five_seconds),
            Shortcut::Forward => self.skip(five_seconds),
            Shortcut::Previous => self.player.step(-1),
            Shortcut::Next => self.player.step(1),
            Shortcut::Photo => self.open_photo(),
            Shortcut::Export => self.panel = Some(Panel::Export),
            Shortcut::Help | Shortcut::Open | Shortcut::Fullscreen | Shortcut::Mute => {}
        }
    }

    fn skip(&mut self, frames: i32) {
        let last = self.session.as_ref().map_or(0, |s| s.clip.frames - 1);
        self.jump(self.player.target().saturating_add_signed(frames).min(last));
    }

    fn toggle_sound(&mut self) {
        self.muted = !self.muted;
        self.player.set_muted(self.muted);
    }

    fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.tick(&ctx);
        self.shortcuts(&ctx);
        // Le bouton vert d'un Mac ou un raccourci du bureau changent aussi le plein écran.
        let told = ctx.input(|i| i.viewport().fullscreen);
        if told != self.desktop_fullscreen {
            self.desktop_fullscreen = told;
            self.fullscreen = told.unwrap_or(self.fullscreen);
        }

        let all = ui.max_rect();
        let mut top = all;
        top.max.y = all.top() + TOP;
        let mut bottom = all;
        bottom.min.y = all.bottom() - if self.session.is_some() { BOTTOM } else { 0.0 };
        let idle = ctx.input(|i| i.pointer.time_since_last_movement());
        let bars = !self.fullscreen
            || self.player.paused()
            || idle < HIDE_AFTER_S
            || self.scrub.is_some()
            || self.panel.is_some();
        let middle = Rect::from_min_max(top.left_bottom(), bottom.right_top());
        let mut picture = if self.fullscreen { all } else { middle };
        let mut side = middle;
        side.min.x = side.max.x - SIDE;
        if self.panel.is_some() {
            picture.max.x -= SIDE;
        }
        self.view(ui, picture);
        if bars {
            let fill = match self.fullscreen {
                true => widgets::PANEL.gamma_multiply(0.85),
                false => widgets::PANEL,
            };
            for (name, bar) in [("haut", top), ("bas", bottom)] {
                ui.painter().rect_filled(bar, 0.0, fill);
                // Un clic dans un creux de la barre ne doit pas tourner la vue dessous.
                ui.interact(bar, Id::unique(name), Sense::click_and_drag());
            }
            self.top_bar(ui, top.shrink2(vec2(10.0, 8.0)));
            if self.session.is_some() {
                self.bottom_bar(ui, bottom.shrink2(vec2(12.0, 8.0)));
            }
            if self.fullscreen {
                ctx.request_repaint_after(Duration::from_secs_f32(HIDE_AFTER_S));
            }
        } else {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
        if let Some(panel) = self.panel {
            self.side_panel(ui, side, panel);
        }
        self.notice(&ctx, picture);
        if self.help {
            self.help_panel(&ctx);
        }
        self.quit_question(&ctx);
        // Souris relâchée, molette et doigts arrêtés : le prochain geste sera une nouvelle étape à
        // annuler.
        let wait = GESTURE_ENDS.as_secs_f64();
        let (pressed, zooming) = ctx.input(|i| {
            if i.zoom_delta() != 1.0 {
                self.pinched = i.time;
            }
            let scrolling = i.is_scrolling() || (i.time_since_last_scroll() as f64) < wait;
            (
                i.pointer.any_down(),
                scrolling || i.time - self.pinched < wait,
            )
        });
        if zooming {
            ctx.request_repaint_after(GESTURE_ENDS);
        } else if !pressed && let Some(session) = &mut self.session {
            session.end_gesture();
        }
    }

    fn row(ui: &mut Ui, rect: Rect, layout: Layout, add: impl FnOnce(&mut Ui)) {
        ui.scope_builder(UiBuilder::new().max_rect(rect).layout(layout), add);
    }

    fn side_panel(&mut self, ui: &mut Ui, rect: Rect, panel: Panel) {
        ui.painter().rect_filled(rect, 0.0, widgets::PANEL);
        ui.interact(rect, Id::unique("côté"), Sense::click_and_drag());
        let inner = rect.shrink2(vec2(18.0, 10.0));
        let mut wide = inner;
        wide.max.x += 14.0;
        Self::row(ui, wide, Layout::top_down(Align::Min), |ui| {
            let room = inner.height() - if panel == Panel::Settings { 0.0 } else { 48.0 };
            let content = egui::ScrollArea::vertical()
                .max_height(room)
                .auto_shrink([false, true]);
            content.show(ui, |ui| {
                ui.set_width(inner.width());
                let name = match panel {
                    Panel::Photo => t(Text::Photo),
                    Panel::Export => t(Text::Export),
                    Panel::Settings => t(Text::Settings),
                };
                ui.horizontal(|ui| {
                    ui.heading(name);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, Look::Quiet, Icon::Close, "", t(Text::Close)).clicked() {
                            self.panel = None;
                        }
                    });
                });
                match panel {
                    Panel::Photo => self.photo_panel(ui),
                    Panel::Export => self.export_panel(ui),
                    Panel::Settings => self.settings_panel(ui),
                }
            });
            ui.add_space(8.0);
            match panel {
                Panel::Photo => self.photo_button(ui),
                Panel::Export => self.export_button(ui),
                Panel::Settings => {}
            }
        });
    }

    fn top_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let ctx = ui.ctx().clone();
        let mut left_end = rect.left();
        Self::row(ui, rect, Layout::left_to_right(Align::Center), |ui| {
            let b = button(ui, Look::Quiet, Icon::Folder, t(Text::Open), t(Text::Open));
            if b.on_hover_text(self.hint(Text::OpenHint, Shortcut::Open))
                .clicked()
            {
                self.pick(&ctx, Pick::Clip);
            }
            left_end = ui.min_rect().right();
        });
        let mut right_start = rect.right();
        Self::row(ui, rect, Layout::right_to_left(Align::Center), |ui| {
            let hint = self.hint(Text::Help, Shortcut::Help);
            let b = button(ui, Look::Quiet, Icon::Help, "", &hint);
            if b.on_hover_text(hint).clicked() {
                self.help = true;
            }
            let on = self.panel == Some(Panel::Settings);
            let look = if on { Look::Toggle(true) } else { Look::Quiet };
            let b = button(ui, look, Icon::Gear, "", t(Text::Settings));
            if b.on_hover_text(t(Text::Settings)).clicked() {
                match on {
                    true => self.panel = None,
                    false => self.open_settings(),
                }
            }
            if self.session.is_some() {
                let on = self.panel == Some(Panel::Export);
                let look = if on {
                    Look::Toggle(true)
                } else {
                    Look::Primary
                };
                let name = match (&self.running, &self.chase.waiting) {
                    (Some(running), _) => format!("{} {}", t(Text::Exporting), running.percent()),
                    (None, Some(_)) => format!("{}…", t(Text::Export)),
                    (None, None) => t(Text::Export).into(),
                };
                let b = button(ui, look, Icon::Export, &name, &name);
                let hint = self.hint(Text::ExportHint, Shortcut::Export);
                if b.on_hover_text(hint).clicked() {
                    self.panel = (!on).then_some(Panel::Export);
                }
                let on = self.panel == Some(Panel::Photo);
                let look = if on { Look::Toggle(true) } else { Look::Quiet };
                let b = button(ui, look, Icon::Camera, t(Text::Photo), t(Text::Photo));
                let hint = self.hint(Text::PhotoHint, Shortcut::Photo);
                if b.on_hover_text(hint).clicked() {
                    match on {
                        true => self.panel = None,
                        false => self.open_photo(),
                    }
                }
            }
            right_start = ui.min_rect().left();
        });
        let Some(session) = &self.session else {
            return;
        };
        let name = session
            .clip
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let half = (rect.center().x - left_end).min(right_start - rect.center().x) - 46.0;
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.into(),
            FontId::proportional(15.0),
            widgets::TEXT,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(2.0 * half.max(20.0));
        let galley = ui.painter().layout_job(job);
        let size = galley.size();
        let at = rect.center() - size / 2.0;
        ui.painter().galley(at, galley, widgets::TEXT);
        let arrow = |x: f32| Rect::from_center_size(pos2(x, rect.center().y), vec2(34.0, 34.0));
        let mut open = None;
        for (step, icon, hint, x) in [
            (-1, Icon::Left, Text::Previous, at.x - 22.0),
            (1, Icon::Right, Text::Next, at.x + size.x + 22.0),
        ] {
            let target = self.neighbour(step).cloned();
            Self::row(ui, arrow(x), Layout::left_to_right(Align::Center), |ui| {
                ui.add_enabled_ui(target.is_some(), |ui| {
                    let b = button(ui, Look::Quiet, icon, "", t(hint));
                    if b.on_hover_text(t(hint)).clicked() {
                        open = target;
                    }
                });
            });
        }
        if let Some(path) = open {
            self.open(&ctx, &path);
        }
    }

    fn bottom_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let mut controls = rect;
        controls.max.y = rect.top() + 36.0;
        let mut bar = rect;
        bar.min.y = controls.bottom() + 10.0;
        Self::row(ui, controls, Layout::left_to_right(Align::Center), |ui| {
            self.controls(ui)
        });
        self.timeline(ui, bar);
    }

    fn controls(&mut self, ui: &mut Ui) {
        let paused = self.player.paused();
        let (icon, label) = match paused {
            true => (Icon::Play, Text::Play),
            false => (Icon::Pause, Text::Pause),
        };
        let label = self.hint(label, Shortcut::Play);
        if button(ui, Look::Quiet, icon, "", &label)
            .on_hover_text(label)
            .clicked()
        {
            self.toggle_play();
        }
        let session = self.session.as_mut().unwrap();
        let shown = self.scrub.map_or(self.player.target(), |s| s.0);
        let rate = session.clip.rate();
        let time = format!(
            "{} / {}",
            clock(shown, rate),
            clock(session.clip.frames - 1, rate)
        );
        ui.add_space(4.0);
        ui.monospace(time);
        ui.add_space(4.0);
        let (icon, label) = match self.muted {
            true => (Icon::Muted, Text::Unmute),
            false => (Icon::Sound, Text::Mute),
        };
        let label = self.hint(label, Shortcut::Mute);
        if button(ui, Look::Quiet, icon, "", &label)
            .on_hover_text(label)
            .clicked()
        {
            self.toggle_sound();
        }
        ui.add_space(14.0);

        let session = self.session.as_mut().unwrap();
        let has_track = session.track.is_some();
        let can_follow = session.can_follow();
        let toggle =
            |ui: &mut Ui, on: bool, enabled: bool, label: Text, hint: Text, why_not: Text| {
                ui.add_enabled_ui(enabled, |ui| {
                    let b = button(
                        ui,
                        Look::Toggle(on && enabled),
                        Icon::None,
                        t(label),
                        t(label),
                    );
                    b.on_hover_text(t(hint))
                        .on_disabled_hover_text(t(why_not))
                        .clicked()
                })
                .inner
            };
        let (horizon, stabilise) = (session.shot.horizon, session.shot.stabilise);
        if toggle(
            ui,
            horizon,
            has_track,
            Text::Horizon,
            Text::HorizonHint,
            Text::NoMotionData,
        ) {
            session.set_horizon(!horizon);
        }
        if toggle(
            ui,
            stabilise,
            has_track,
            Text::Stabilise,
            Text::StabiliseHint,
            Text::NoMotionData,
        ) {
            session.set_stabilise(!stabilise);
        }
        let follow = session.framing().follow == Follow::Camera;
        let why_not = if has_track {
            Text::FollowNeedsStabilise
        } else {
            Text::NoMotionData
        };
        if toggle(
            ui,
            follow,
            can_follow,
            Text::Follow,
            Text::FollowHint,
            why_not,
        ) {
            session.set_follow(match follow {
                true => Follow::Nothing,
                false => Follow::Camera,
            });
        }
        self.subject_controls(ui);
        ui.add_space(8.0);
        let hint = self.hint(Text::FishHint, Shortcut::Fish);
        let session = self.session.as_mut().unwrap();
        let fish = session.shot.fish;
        let b = button(ui, Look::Toggle(fish), Icon::Fish, "", t(Text::Fish));
        if b.on_hover_text(hint).clicked() {
            session.set_fish(!fish);
        }
        let mut aspect = session.shot.aspect;
        egui::ComboBox::from_id_salt("format")
            .width(64.0)
            .selected_text(aspect_name(aspect))
            .show_ui(ui, |ui| {
                for a in Aspect::ALL {
                    ui.selectable_value(&mut aspect, a, aspect_name(a));
                }
            })
            .response
            .accessible_name(t(Text::AspectHint))
            .on_hover_text(t(Text::AspectHint));
        session.set_aspect(aspect);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let ctx = ui.ctx().clone();
            let hint = self.hint(Text::Fullscreen, Shortcut::Fullscreen);
            let b = button(ui, Look::Quiet, Icon::Fullscreen, "", &hint);
            if b.on_hover_text(hint).clicked() {
                self.set_fullscreen(&ctx, !self.fullscreen);
            }
            self.transition_menu(ui);
        });
    }

    fn notice(&mut self, ctx: &egui::Context, picture: Rect) {
        let now = ctx.input(|i| i.time);
        self.notice.take_if(|n| n.until.is_some_and(|t| now > t));
        if !self.session.as_ref().is_some_and(Session::just_picked) {
            self.notice
                .take_if(|n| matches!(n.action, Some(Action::UndoPick)));
        }
        let Some(notice) = &self.notice else {
            return;
        };
        if let Some(until) = notice.until {
            ctx.request_repaint_after(Duration::from_secs_f64(until - now));
        }
        let color = if notice.error {
            widgets::ERROR
        } else {
            widgets::ACCENT
        };
        let mut close = false;
        let mut accepted = None;
        egui::Area::new(Id::unique("avis"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(picture.center_top() + vec2(0.0, 16.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(widgets::PANEL)
                    .stroke(egui::Stroke::new(1.0, color))
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_max_width((picture.width() - 80.0).clamp(200.0, 620.0));
                        ui.horizontal_top(|ui| {
                            ui.vertical(|ui| {
                                ui.set_max_width(ui.available_width() - 44.0);
                                ui.add(egui::Label::new(&notice.text).wrap());
                                let (icon, name) = match &notice.action {
                                    None => return,
                                    Some(Action::OpenFolder(_)) => (Icon::Folder, Text::OpenFolder),
                                    Some(Action::FollowAnyway(_)) => {
                                        (Icon::None, Text::FollowAnyway)
                                    }
                                    Some(Action::UndoPick) => (Icon::None, Text::Undo),
                                };
                                if button(ui, Look::Toggle(true), icon, t(name), t(name)).clicked()
                                {
                                    accepted = notice.action.clone();
                                }
                            });
                            close =
                                button(ui, Look::Quiet, Icon::Close, "", t(Text::Close)).clicked();
                        });
                    });
            });
        if close {
            self.notice = None;
        }
        match accepted {
            Some(Action::OpenFolder(dir)) => show_folder(dir),
            Some(Action::FollowAnyway(click)) => self.follow_anyway(click),
            Some(Action::UndoPick) => self.session.as_mut().unwrap().undo_pick(),
            None => {}
        }
    }

    fn help_panel(&mut self, ctx: &egui::Context) {
        use Shortcut::*;
        let key = |shortcut| self.keys.press(shortcut).name();
        let both = |a, b| format!("{}  {}", key(a), key(b));
        let undo = self.hint(Text::HelpUndoDo, Shortcut::Redo);
        let lines = |ui: &mut Ui, title: Text, lines: &[(&str, &str)]| {
            ui.add_space(8.0);
            ui.colored_label(widgets::ACCENT, t(title));
            egui::Grid::new(t(title))
                .num_columns(2)
                .min_row_height(20.0)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    for (keys, what) in lines {
                        ui.add_sized(
                            [84.0, 18.0],
                            egui::Label::new(egui::RichText::new(*keys).strong()),
                        );
                        ui.label(*what);
                        ui.end_row();
                    }
                });
        };
        let response = widgets::modal(ctx, "aide", |ui| {
            ui.spacing_mut().interact_size.y = 20.0;
            lines(
                ui,
                Text::HelpView,
                &[
                    (t(Text::HelpDrag), t(Text::HelpDragDo)),
                    (t(Text::HelpWheel), t(Text::HelpWheelDo)),
                    (t(Text::HelpPlanet), t(Text::HelpPlanetDo)),
                    (t(Text::HelpClick), t(Text::HelpClickDo)),
                    (t(Text::HelpDouble), t(Text::HelpDoubleDo)),
                    (&both(LeanLeft, LeanRight), t(Text::HelpLeanDo)),
                    (&key(Fish), t(Text::HelpFishDo)),
                ],
            );
            lines(
                ui,
                Text::HelpPlayback,
                &[
                    (&key(Play), t(Text::HelpPlayDo)),
                    (&both(Back, Forward), t(Text::HelpJumpDo)),
                    (&both(Previous, Next), t(Text::HelpStepDo)),
                    (&key(Mute), t(Text::HelpMuteDo)),
                    (&key(Fullscreen), t(Text::HelpFullDo)),
                    (&key(Shortcut::Photo), t(Text::HelpPhotoDo)),
                ],
            );
            lines(
                ui,
                Text::HelpEdit,
                &[
                    (t(Text::HelpTrim), t(Text::HelpTrimDo)),
                    (&key(Point), t(Text::HelpPointDo)),
                    (t(Text::Transition), t(Text::HelpCurveDo)),
                    (&key(Erase), t(Text::HelpDeleteDo)),
                    (&key(Undo), &undo),
                    (&key(Shortcut::Export), t(Text::HelpExportDo)),
                ],
            );
            ui.add_space(10.0);
            button(
                ui,
                Look::Primary,
                Icon::None,
                t(Text::Close),
                t(Text::Close),
            )
            .clicked()
        });
        if response.inner || response.should_close() {
            self.help = false;
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.save_now();
        self.remember();
        // Finit d'écrire la photo en cours, sinon le fichier resterait coupé.
        if let Some(saving) = self.photo.saving.take() {
            let _ = saving.recv();
        }
        self.thumbs.stop();
        self.chase.stop();
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        let zoom = self.pinch.as_ref().map_or(1.0, Pinch::take);
        if zoom != 1.0 {
            input.events.push(egui::Event::Zoom(zoom));
        }
    }

    /// Appelé juste avant `ui`, et seul quand la fenêtre est réduite : un export doit survivre.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.chase_tick(ctx);
        self.export_tick(ctx);
        #[cfg(target_os = "macos")]
        if let Some(file) = crate::mac::news(ctx, self.exporting(), !self.player.paused()) {
            ctx.send_viewport_cmd(Command::Minimized(false));
            self.open(ctx, &file);
        }
        self.guard_closing(ctx);
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }
}

pub fn aspect_name(a: Aspect) -> String {
    let (w, h) = a.ratio();
    format!("{w}:{h}")
}

fn clock(frame: u32, rate: f64) -> String {
    let tenths = (frame as f64 / rate * 10.0) as u32;
    let (h, m, s) = (tenths / 36_000, tenths / 600 % 60, tenths / 10 % 60);
    let hours = if h > 0 {
        format!("{h}:")
    } else {
        String::new()
    };
    format!("{hours}{m:02}:{s:02}.{}", tenths % 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_is_readable() {
        assert_eq!(clock(0, 30.0), "00:00.0");
        assert_eq!(clock(374, 29.97), "00:12.4");
        assert_eq!(clock(30 * 3725, 30.0), "1:02:05.0");
    }
}
