//! Contexte OpenGL sans fenêtre, pour l'export et les tests.

use glutin::api::egl::context::PossiblyCurrentContext;
use glutin::api::egl::device::Device;
use glutin::api::egl::display::Display;
use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder};
use glutin::context::{ContextApi, ContextAttributesBuilder, Version};
use glutin::display::GlDisplay;
use std::ffi::{CStr, c_void};
use std::sync::Arc;

/// Le contexte appartient au fil qui l'a créé.
pub struct Offscreen {
    gl: Arc<glow::Context>,
    display: Display,
    _context: PossiblyCurrentContext,
}

impl Offscreen {
    /// Essaie chaque carte graphique dans l'ordre du système, rendu logiciel compris.
    pub fn new() -> Result<Offscreen, String> {
        let mut last = "aucune carte graphique EGL".to_owned();
        for device in Device::query_devices().map_err(|e| e.to_string())? {
            match Self::on(&device) {
                Ok(o) => return Ok(o),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }

    fn on(device: &Device) -> Result<Offscreen, glutin::error::Error> {
        let template = ConfigTemplateBuilder::new()
            .with_surface_type(ConfigSurfaceTypes::empty())
            .build();
        let attributes = ContextAttributesBuilder::new()
            .with_context_api(ContextApi::OpenGl(Some(Version::new(3, 3))))
            .build(None);
        // SAFETY : pas de fenêtre, donc aucun identifiant du système à garder en vie.
        unsafe {
            let display = Display::with_device(device, None)?;
            let config = display
                .find_configs(template)?
                .next()
                .ok_or(glutin::error::ErrorKind::BadConfig)?;
            let context = display
                .create_context(&config, &attributes)?
                .make_current_surfaceless()?;
            let gl = glow::Context::from_loader_function_cstr(|s| display.get_proc_address(s));
            Ok(Offscreen {
                gl: Arc::new(gl),
                display,
                _context: context,
            })
        }
    }

    pub fn gl(&self) -> &Arc<glow::Context> {
        &self.gl
    }

    pub fn get_proc(&self) -> Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync> {
        let display = self.display.clone();
        Arc::new(move |name| display.get_proc_address(name))
    }
}
