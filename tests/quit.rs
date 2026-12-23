//! Quitter pendant que la carte graphique travaille encore. Seul dans son programme : le test
//! regarde tous les fils du processus.
#![cfg(target_os = "linux")]

mod common;

use common::window::Window;
use common::*;

#[test]
fn nothing_draws_once_the_window_is_closed() {
    let drawing = || {
        let threads = std::fs::read_dir("/proc/self/task").unwrap();
        threads
            .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
            .any(|name| name.trim() == "miniatures")
    };
    let w = Window::open((1280, 860), 1.0, &clip30());
    assert!(drawing(), "les miniatures devraient encore se préparer");
    drop(w);
    assert!(!drawing());
}
