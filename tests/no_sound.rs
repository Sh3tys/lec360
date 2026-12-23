//! Ordinateur sans sortie son. Seul dans son programme : il coupe le son de tout le processus.
#![cfg(target_os = "linux")]

mod common;

use common::window::Window;
use common::*;

#[test]
fn clip_plays_without_any_sound_output() {
    let empty = fresh_dir("sans-son");
    // SAFETY : aucun autre fil de ce programme ne touche encore à l'environnement.
    unsafe {
        std::env::set_var("XDG_RUNTIME_DIR", &empty);
        std::env::set_var("PULSE_SERVER", "unix:/nulle-part");
        std::env::set_var("ALSA_CONFIG_PATH", "/dev/null");
        std::env::set_var("JACK_NO_START_SERVER", "1");
    }
    let mut w = Window::open((1280, 860), 1.0, &long_clip());
    w.until("lecture sans son", |w| w.session().frame > 5);
    assert_eq!(w.app.notice_text(), None);
}
