//! lec360 : lit, recadre et exporte les vidéos 360 de la GoPro MAX.

use eframe::egui;
use lec360::ui::{App, SMALLEST};
use std::path::PathBuf;

fn main() -> eframe::Result {
    // Sous X11, le pilote NVIDIA réécrit sinon les fonctions OpenGL pour la seule fenêtre :
    // l'export et les miniatures, qui dessinent à part, n'en trouveraient plus aucune.
    // SAFETY : aucun autre fil n'existe encore.
    #[cfg(target_os = "linux")]
    unsafe {
        std::env::set_var("__GLVND_DISALLOW_PATCHING", "1")
    };
    let file = std::env::args_os().nth(1).map(PathBuf::from);
    // macOS prend l'icône livrée avec l'application.
    #[cfg(target_os = "macos")]
    let icon = egui::IconData::default();
    #[cfg(not(target_os = "macos"))]
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../packaging/lec360.png"))
        .expect("icône lisible");
    // Sur un portable d'Apple de 13 pouces, il reste 840 points entre la barre de menus et le Dock.
    let height = if cfg!(target_os = "macos") {
        780.0
    } else {
        860.0
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("lec360")
            .with_title("lec360")
            .with_icon(icon)
            .with_inner_size([1280.0, height])
            .with_min_inner_size(SMALLEST),
        ..Default::default()
    };
    let start: eframe::AppCreator = Box::new(move |cc| {
        let gl = cc.gl.clone().ok_or("OpenGL indisponible")?;
        let get_proc = cc.get_proc_address.clone().ok_or("OpenGL indisponible")?;
        let mut app = App::new(&cc.egui_ctx, gl, get_proc)?;
        app.restore();
        #[cfg(target_os = "linux")]
        {
            let repaint = cc.egui_ctx.clone();
            app.pinch = lec360::pinch::Pinch::listen(cc, move || repaint.request_repaint());
        }
        // Une barre de titre sombre, comme le reste, même quand le Mac est en mode clair.
        #[cfg(target_os = "macos")]
        cc.egui_ctx
            .send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        if let Some(file) = &file {
            app.open(&cc.egui_ctx, file);
        }
        Ok(Box::new(app))
    });
    #[cfg(not(target_os = "macos"))]
    return eframe::run_native("lec360", options, start);
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        let events = winit::event_loop::EventLoop::with_user_event()
            .with_default_menu(false)
            .build()?;
        lec360::mac::prepare();
        let mut window = eframe::create_native("lec360", options, start, &events);
        events.run_app(&mut window)?;
        lec360::mac::explain_failure();
        Ok(())
    }
}
