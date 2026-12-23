//! lec360 : lit, recadre, découpe et exporte les `.360` de la GoPro MAX.
//!
//! Repère commun à tout le code : x à droite, y vers le bas, z devant l'objectif avant.

pub mod export;
pub mod folder;
pub mod framing;
#[cfg_attr(target_os = "macos", path = "gl_offscreen_mac.rs")]
pub mod gl_offscreen;
pub mod gpmf;
pub mod hunt;
pub mod i18n;
pub mod layout;
#[cfg(target_os = "macos")]
pub mod mac;
pub mod nets;
pub mod orientation;
pub mod photo;
#[cfg(target_os = "linux")]
pub mod pinch;
/// Sous macOS, la bibliothèque de fenêtres transmet elle-même ce geste.
#[cfg(target_os = "macos")]
pub mod pinch {
    pub enum Pinch {}
    impl Pinch {
        pub fn take(&self) -> f32 {
            match *self {}
        }
    }
}
pub mod player;
pub mod probe;
pub mod project;
pub mod pursuit;
pub mod render;
pub mod session;
pub mod shortcuts;
pub mod subject;
pub mod thumbs;
pub mod ui;
pub mod weld;
