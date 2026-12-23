//! `packaging/install.sh`, essayé dans un dossier à part avec un faux programme.
#![cfg(target_os = "linux")]

mod common;

use common::fresh_dir;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn script(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o755)).unwrap();
}

fn install(root: &Path, prefix: &Path, args: &[&str]) {
    let path = std::env::var("PATH").unwrap();
    let path = format!("{}:{path}", root.join("outils").display());
    let status = Command::new(root.join("packaging/install.sh"))
        .args(args)
        .env("PREFIX", prefix)
        .env("PATH", path)
        .status()
        .unwrap();
    assert!(status.success());
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let out = Command::new("find")
        .arg(dir)
        .args(["-type", "f", "-name", "*lec360*"])
        .output()
        .unwrap();
    let list = String::from_utf8(out.stdout).unwrap();
    list.lines().map(PathBuf::from).collect()
}

/// Le menu ne connaît pas toujours `~/.local/bin` : l'entrée doit donner le chemin complet.
#[test]
fn menu_entry_starts_the_installed_program() {
    let root = fresh_dir("installe");
    let status = Command::new("cp")
        .args(["-r", concat!(env!("CARGO_MANIFEST_DIR"), "/packaging")])
        .arg(&root)
        .status();
    assert!(status.unwrap().success());
    script(&root.join("outils/cargo"), "#!/bin/sh\n");
    script(&root.join("target/release/lec360"), "#!/bin/sh\n");

    // `xdg-mime` ne trouve pas un programme écrit entre guillemets : seulement quand il le faut.
    for (dir, quote) in [("logiciels", ""), ("mes logiciels & co", "\"")] {
        let prefix = root.join(dir);
        install(&root, &prefix, &[]);
        let entry =
            std::fs::read_to_string(prefix.join("share/applications/lec360.desktop")).unwrap();
        let program = prefix.join("bin/lec360");
        assert!(program.is_file());
        let exec = format!("Exec={quote}{}{quote} %f", program.display());
        assert!(
            entry.lines().any(|l| l == exec),
            "{exec} absent de :\n{entry}"
        );

        install(&root, &prefix, &["--remove"]);
        assert_eq!(files(&prefix), Vec::<PathBuf>::new());
    }
}
