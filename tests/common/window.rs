//! La vraie fenêtre, dessinée hors écran et pilotée par de faux événements.

use eframe::App as _;
use eframe::egui::accesskit::Toggled;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use eframe::glow::HasContext;
use lec360::gl_offscreen::Offscreen;
use lec360::render::Target;
use lec360::session::Session;
use lec360::ui::App;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub struct Window {
    pub app: App,
    pub ctx: egui::Context,
    painter: egui_glow::Painter,
    target: Target,
    size: (u32, u32),
    scale: f32,
    start: Instant,
    pub events: Vec<Event>,
    /// Éléments affichés : nom lu par les lecteurs d'écran, position, actif ou grisé.
    pub widgets: Vec<(String, Rect, bool)>,
    /// Noms des boutons enfoncés.
    pub on: Vec<String>,
    pub commands: Vec<egui::ViewportCommand>,
    /// Le bureau demande de fermer la fenêtre au prochain affichage.
    pub close: bool,
    /// Ce que le bureau dit du plein écran.
    pub fullscreen: Option<bool>,
    off: Offscreen,
    _slot: super::Slot,
}

impl Window {
    pub fn new(size: (u32, u32), scale: f32) -> Window {
        let slot = super::slot();
        let off = Offscreen::new().unwrap();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        // Sur un ordinateur chargé, un affichage peut durer plus que les 0,8 s d'un clic.
        ctx.options_mut(|o| o.input_options.max_click_duration = 60.0);
        let painter = egui_glow::Painter::new(off.gl().clone(), "", None, true).unwrap();
        let mut app = App::new(&ctx, off.gl().clone(), off.get_proc()).unwrap();
        // Rien ne doit aller dans les vrais dossiers de la personne qui lance les tests.
        static N: AtomicU32 = AtomicU32::new(0);
        let private = super::fresh_dir(&format!("fenetre{}", N.fetch_add(1, Relaxed)));
        for (dir, name) in [
            (&mut app.data_dir, "data"),
            (&mut app.cache_dir, "cache"),
            (&mut app.config_dir, "config"),
            (&mut app.photo_dir, "photo"),
            (&mut app.video_dir, "video"),
        ] {
            *dir = private.join(name);
        }
        let target = Target::new(off.gl().clone(), size).unwrap();
        Window {
            app,
            ctx,
            painter,
            target,
            size,
            scale,
            start: Instant::now(),
            events: Vec::new(),
            widgets: Vec::new(),
            on: Vec::new(),
            commands: Vec::new(),
            close: false,
            fullscreen: None,
            off,
            _slot: slot,
        }
    }

    pub fn open(size: (u32, u32), scale: f32, clip: &Path) -> Window {
        let mut w = Window::new(size, scale);
        w.app.open(&w.ctx, clip);
        w.until("clip ouvert", |w| w.app.is_ready());
        w
    }

    pub fn frame(&mut self) {
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            vec2(self.size.0 as f32, self.size.1 as f32) / self.scale,
        );
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.start.elapsed().as_secs_f64()),
            events: std::mem::take(&mut self.events),
            focused: true,
            max_texture_side: Some(self.painter.max_texture_side()),
            ..Default::default()
        };
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(self.scale);
        viewport.fullscreen = self.fullscreen;
        if std::mem::take(&mut self.close) {
            viewport.events.push(egui::ViewportEvent::Close);
        }
        let mut frame = eframe::Frame::_new_kittest();
        let mut out = self.ctx.run_ui(input, |ui| {
            self.app.logic(ui.ctx(), &mut frame);
            self.app.ui(ui, &mut frame);
        });
        if let Some(root) = out.viewport_output.get(&egui::ViewportId::ROOT) {
            self.commands.extend(root.commands.iter().cloned());
        }
        if let Some(update) = &out.platform_output.accesskit_update {
            let on = update
                .nodes
                .iter()
                .filter(|(_, n)| n.toggled() == Some(Toggled::True));
            self.on = on
                .filter_map(|(_, n)| Some(n.label()?.to_owned()))
                .collect();
            self.widgets = update
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    // egui range le texte des simples étiquettes dans `value`.
                    let (b, label) = (n.bounds()?, n.label().or(n.value())?);
                    let rect = Rect::from_min_max(
                        pos2(b.x0 as f32, b.y0 as f32),
                        pos2(b.x1 as f32, b.y1 as f32),
                    );
                    Some((label.to_owned(), rect, !n.is_disabled()))
                })
                .collect();
        }
        let primitives = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.target.bind();
        unsafe {
            self.off.gl().clear_color(0.0, 0.0, 0.0, 1.0);
            self.off.gl().clear(egui_glow::glow::COLOR_BUFFER_BIT);
        }
        self.painter.paint_and_update_textures(
            self.size.into(),
            out.pixels_per_point,
            &primitives,
            &mut out.textures_delta,
        );
        // Comme une vraie fenêtre, attendre que l'image soit dessinée. Sinon elles s'empilent, et
        // avec Mesa logiciel un export en cours n'a jamais son tour.
        unsafe { self.off.gl().finish() };
    }

    /// Ce que fait eframe quand la fenêtre est réduite : rien n'est dessiné, et la demande de
    /// fermeture reste en attente. Rend les ordres donnés au bureau.
    pub fn hidden_frame(&mut self) -> Vec<egui::ViewportCommand> {
        std::thread::sleep(Duration::from_millis(5));
        let mut input = egui::RawInput::default();
        let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        if self.close {
            viewport.events.push(egui::ViewportEvent::Close);
        }
        let mut frame = eframe::Frame::_new_kittest();
        let logic = |ctx: &egui::Context| self.app.logic(ctx, &mut frame);
        let mut out = self.ctx.run_logic(&input, logic);
        let root = out.viewport_commands.remove(&egui::ViewportId::ROOT);
        root.unwrap_or_default()
    }

    pub fn frames(&mut self, n: u32) {
        for _ in 0..n {
            self.frame();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    pub fn until(&mut self, what: &str, done: impl Fn(&Window) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(
                start.elapsed() < Duration::from_secs(300),
                "attendu : {what} ; message : {:?}, image {:?}, cible {}, pause {}",
                self.app.notice_text(),
                self.app.session().map(|s| s.frame),
                self.app.player().target(),
                self.app.player().paused(),
            );
            self.frame();
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    pub fn is_on(&self, fr: &str, en: &str) -> bool {
        self.on.iter().any(|name| name == fr || name == en)
    }

    pub fn session(&self) -> &Session {
        self.app.session().unwrap()
    }

    pub fn pause_at(&mut self, frame: u32) {
        if !self.app.player().paused() {
            self.key(Key::Space);
        }
        // Une image déjà en route pourrait passer pour celle qu'on va demander.
        let mut shown = None;
        while shown != Some(self.session().frame) {
            shown = Some(self.session().frame);
            self.frames(15);
        }
        let x = self.rect("Barre de temps", "Timeline");
        let last = self.session().clip.frames - 1;
        self.click_at(pos2(
            x.left() + x.width() * frame as f32 / last as f32,
            x.top() + 3.0,
        ));
        // Un point de la barre couvre plusieurs images d'un long clip : on finit image par image.
        let settled =
            |w: &Window| !w.app.player().waiting() && w.session().frame == w.app.player().target();
        self.until("saut terminé", settled);
        let gap = frame as i32 - self.session().frame as i32;
        for _ in 0..gap.abs() {
            self.key(if gap > 0 { Key::Period } else { Key::Comma });
        }
        self.until(&format!("image {frame}"), |w| {
            settled(w) && w.session().frame == frame
        });
    }

    pub fn find(&self, fr: &str, en: &str) -> Option<&(String, Rect, bool)> {
        self.widgets.iter().find(|w| w.0 == fr || w.0 == en)
    }

    pub fn rect(&self, fr: &str, en: &str) -> Rect {
        let names: Vec<_> = self.widgets.iter().map(|w| &w.0).collect();
        self.find(fr, en)
            .unwrap_or_else(|| panic!("« {fr} » absent de {names:?}"))
            .1
    }

    pub fn move_to(&mut self, at: Pos2) {
        self.events.push(Event::PointerMoved(at));
        self.frame();
    }

    fn button(&mut self, at: Pos2, pressed: bool) {
        self.events.push(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
    }

    pub fn press(&mut self, at: Pos2, pressed: bool) {
        self.button(at, pressed);
        self.frame();
    }

    /// Clic si court, ou PC si chargé, que l'appui et le relâchement arrivent ensemble.
    pub fn tap(&mut self, at: Pos2) {
        self.move_to(at);
        self.button(at, true);
        self.button(at, false);
        self.frame();
    }

    pub fn click_at(&mut self, at: Pos2) {
        self.move_to(at);
        self.press(at, true);
        self.press(at, false);
        self.frame();
    }

    pub fn click(&mut self, fr: &str, en: &str) {
        self.frame();
        self.click_at(self.rect(fr, en).center());
    }

    pub fn drag(&mut self, from: Pos2, to: Pos2) {
        self.move_to(from);
        self.press(from, true);
        for i in 1..=8 {
            self.move_to(from + (to - from) * i as f32 / 8.0);
        }
        self.press(to, false);
        // Laisse le geste se terminer avant le suivant.
        self.frames(2);
    }

    pub fn wheel(&mut self, at: Pos2, notches: f32) {
        self.move_to(at);
        self.events.push(Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, notches),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: Modifiers::NONE,
        });
        // La molette est adoucie sur plusieurs affichages.
        self.frames(60);
    }

    pub fn key_with(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.events.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            });
        }
        self.frame();
    }

    pub fn key(&mut self, key: Key) {
        self.key_with(key, Modifiers::NONE);
    }

    pub fn image(&self) -> Vec<u8> {
        self.target
            .read_rgba()
            .chunks(self.size.0 as usize * 4)
            .rev()
            .flatten()
            .copied()
            .collect()
    }

    pub fn screenshot(&self, path: impl AsRef<Path>) {
        let image = image::RgbaImage::from_raw(self.size.0, self.size.1, self.image()).unwrap();
        image::DynamicImage::from(image)
            .to_rgb8()
            .save(path)
            .unwrap();
    }
}
