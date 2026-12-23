//! Mesure la fluidité dans une vraie fenêtre pendant qu'on tourne la vue sans arrêt :
//! `cargo run --release --example mesure -- clip.360 [secondes]`

use eframe::egui::{self, Event, Modifiers, PointerButton, vec2};
use eframe::glow::HasContext;
use lec360::ui::App;
use std::time::Instant;

struct Measure {
    app: App,
    card: String,
    seconds: f32,
    start: Option<Instant>,
    last: u32,
    shown: u32,
    missing: u32,
    passes: Vec<f64>,
}

impl eframe::App for Measure {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let Some(start) = self.start else {
            return;
        };
        let (s, c) = (start.elapsed().as_secs_f32() * 2.0).sin_cos();
        let pos = ctx.content_rect().center() + vec2(c, s) * 120.0;
        input.events.push(Event::PointerMoved(pos));
        if self.passes.is_empty() {
            input.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            });
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let before = Instant::now();
        self.app.ui(ui, frame);
        if let Some(text) = self.app.notice_text() {
            println!("message : {text}");
            std::process::exit(1);
        }
        if !self.app.is_ready() {
            return;
        }
        let start = *self.start.get_or_insert_with(Instant::now);
        self.passes.push(before.elapsed().as_secs_f64() * 1e3);
        let frame = self.app.session().unwrap().frame;
        if frame != self.last {
            self.shown += 1;
            self.missing += frame.saturating_sub(self.last + 1);
            self.last = frame;
        }
        ui.ctx().request_repaint();
        let elapsed = start.elapsed().as_secs_f32();
        if elapsed > self.seconds {
            self.passes.sort_by(f64::total_cmp);
            let at = |p: f64| self.passes[((self.passes.len() - 1) as f64 * p) as usize];
            println!(
                "{} : {} images vidéo en {elapsed:.0} s, {} manquées, {} perdues selon mpv ; {:.0} affichages/s ; interface {:.1} ms (99 % : {:.1}, max {:.1})",
                self.card,
                self.shown,
                self.missing,
                self.app.player().dropped(),
                self.passes.len() as f32 / elapsed,
                at(0.5),
                at(0.99),
                at(1.0),
            );
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            self.seconds = f32::MAX;
        }
    }
}

fn main() -> eframe::Result {
    let mut args = std::env::args_os().skip(1);
    let file = args.next().expect("chemin d'un clip .360");
    let seconds = args
        .next()
        .map_or(20.0, |s| s.to_str().unwrap().parse().unwrap());
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("lec360")
            .with_inner_size([1280.0, 860.0]),
        ..Default::default()
    };
    eframe::run_native(
        "lec360",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.clone().unwrap();
            let card = unsafe { gl.get_parameter_string(eframe::glow::RENDERER) };
            let mut app = App::new(&cc.egui_ctx, gl, cc.get_proc_address.clone().unwrap())?;
            // La mesure tourne la vue : elle ne doit pas toucher aux vrais réglages du clip.
            let private = std::env::temp_dir().join("lec360-mesure");
            app.data_dir = private.clone();
            app.config_dir = private.clone();
            app.cache_dir = private;
            app.open(&cc.egui_ctx, file.as_ref());
            Ok(Box::new(Measure {
                app,
                card,
                seconds,
                start: None,
                last: 0,
                shown: 0,
                missing: 0,
                passes: Vec::new(),
            }))
        }),
    )
}
