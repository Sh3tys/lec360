//! Contexte OpenGL sans fenêtre sous macOS, pour l'export et les tests. Sans passer par glutin : il
//! fait attendre le fil principal, qui peut lui-même attendre le nôtre.

use cgl::*;
use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;
use std::sync::Arc;

/// OpenGL moderne. macOS n'en a qu'un, le 4.1, qu'il donne pour toute demande à partir de 3.2.
const CORE_PROFILE: CGLPixelFormatAttribute = 0x3200;
/// Cherche dans toutes les bibliothèques du programme, dont OpenGL.
const EVERYWHERE: *mut c_void = -2_isize as *mut c_void;

unsafe extern "C" {
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

fn find(name: &CStr) -> *const c_void {
    // SAFETY : le nom finit par un zéro.
    unsafe { dlsym(EVERYWHERE, name.as_ptr()) }
}

/// Le contexte appartient au fil qui l'a créé.
pub struct Offscreen {
    gl: Arc<glow::Context>,
    context: CGLContextObj,
}

impl Offscreen {
    pub fn new() -> Result<Offscreen, String> {
        let check = |error: CGLError| {
            if error == kCGLNoError {
                return Ok(());
            }
            // SAFETY : macOS rend un texte à lui, qui reste en place.
            Err(unsafe { CStr::from_ptr(CGLErrorString(error)) }.to_string_lossy())
        };
        let wanted = [
            kCGLPFAOpenGLProfile,
            CORE_PROFILE,
            kCGLPFAColorSize,
            24,
            kCGLPFAAllowOfflineRenderers,
            0,
        ];
        let (mut format, mut count, mut context) = (null_mut(), 0, null_mut());
        // SAFETY : la liste finit par un zéro, et chaque objet créé est rendu une fois.
        unsafe {
            check(CGLChoosePixelFormat(
                wanted.as_ptr(),
                &mut format,
                &mut count,
            ))?;
            let created = CGLCreateContext(format, null_mut(), &mut context);
            CGLReleasePixelFormat(format);
            check(created)?;
            let off = Offscreen {
                gl: Arc::new({
                    check(CGLSetCurrentContext(context))?;
                    glow::Context::from_loader_function_cstr(find)
                }),
                context,
            };
            Ok(off)
        }
    }

    pub fn gl(&self) -> &Arc<glow::Context> {
        &self.gl
    }

    pub fn get_proc(&self) -> Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync> {
        Arc::new(find)
    }
}

impl Drop for Offscreen {
    fn drop(&mut self) {
        // SAFETY : créé par nous, dans ce fil.
        unsafe {
            CGLSetCurrentContext(null_mut());
            CGLDestroyContext(self.context);
        }
    }
}
