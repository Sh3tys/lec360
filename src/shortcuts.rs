//! Raccourcis du clavier : les touches d'origine et celles que l'utilisateur a choisies.

use crate::i18n::{Key as Text, Lang, lang, t};
use eframe::egui::{Key, Modifiers};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shortcut {
    LeanLeft,
    LeanRight,
    Fish,
    Fullscreen,
    Help,
    Play,
    Back,
    Forward,
    Previous,
    Next,
    Mute,
    Point,
    Erase,
    Undo,
    Redo,
    Photo,
    Export,
    Open,
}

type Row = (Text, &'static [Shortcut]);

pub const GROUPS: [(Text, &[Row]); 3] = {
    use Shortcut::*;
    [
        (
            Text::HelpView,
            &[
                (Text::HelpLeanDo, &[LeanLeft, LeanRight]),
                (Text::Fish, &[Fish]),
                (Text::HelpFullDo, &[Fullscreen]),
            ],
        ),
        (
            Text::HelpPlayback,
            &[
                (Text::HelpPlayDo, &[Play]),
                (Text::HelpJumpDo, &[Back, Forward]),
                (Text::HelpStepDo, &[Previous, Next]),
                (Text::HelpMuteDo, &[Mute]),
            ],
        ),
        (
            Text::HelpEdit,
            &[
                (Text::SetPoint, &[Point]),
                (Text::HelpDeleteDo, &[Erase]),
                (Text::UndoRedo, &[Undo, Redo]),
                (Text::HelpPhotoDo, &[Photo]),
                (Text::HelpExportDo, &[Export]),
                (Text::OpenClip, &[Open]),
                (Text::ShowHelp, &[Help]),
            ],
        ),
    ]
};

const CTRL: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};
/// De quoi effacer, puis sa touche de rechange. Les portables d'Apple n'ont pas de touche Suppr.
const ERASE: [Key; 2] = if cfg!(target_os = "macos") {
    [Key::Backspace, Key::Delete]
} else {
    [Key::Delete, Key::Backspace]
};

/// Touches de rechange, tant qu'elles n'ont pas été données à autre chose.
const SPARE: [(Shortcut, Press); 5] = [
    (Shortcut::Next, Press::of(Key::Semicolon, Modifiers::NONE)),
    (Shortcut::Next, Press::of(Key::Period, Modifiers::NONE)),
    (Shortcut::Next, Press::of(Key::Period, Modifiers::SHIFT)),
    (Shortcut::Erase, Press::of(ERASE[1], Modifiers::NONE)),
    (Shortcut::Redo, Press::of(Key::Y, Modifiers::COMMAND)),
];

impl Shortcut {
    fn original(self, lang: Lang) -> Press {
        let french = |fr, en| if lang == Lang::Fr { fr } else { en };
        let ctrl = Modifiers::COMMAND;
        let (key, with) = match self {
            // Deux touches proches l'une de l'autre sur les claviers de cette langue.
            Shortcut::LeanLeft => (french(Key::A, Key::Q), Modifiers::NONE),
            Shortcut::LeanRight => (Key::E, Modifiers::NONE),
            Shortcut::Previous => (Key::Comma, Modifiers::NONE),
            Shortcut::Next => (french(Key::Semicolon, Key::Period), Modifiers::NONE),
            Shortcut::Fish => (Key::P, Modifiers::NONE),
            Shortcut::Fullscreen => (Key::F, Modifiers::NONE),
            Shortcut::Help => (Key::H, Modifiers::NONE),
            Shortcut::Play => (Key::Space, Modifiers::NONE),
            Shortcut::Back => (Key::ArrowLeft, Modifiers::NONE),
            Shortcut::Forward => (Key::ArrowRight, Modifiers::NONE),
            Shortcut::Mute => (Key::M, Modifiers::NONE),
            Shortcut::Point => (Key::K, Modifiers::NONE),
            Shortcut::Erase => (ERASE[0], Modifiers::NONE),
            Shortcut::Undo => (Key::Z, ctrl),
            Shortcut::Redo => (Key::Z, ctrl.plus(Modifiers::SHIFT)),
            Shortcut::Photo => (Key::S, Modifiers::NONE),
            Shortcut::Export => (Key::E, ctrl),
            Shortcut::Open => (Key::O, ctrl),
        };
        Press::of(key, with)
    }

    pub fn label(self) -> &'static str {
        t(match self {
            Shortcut::LeanLeft => Text::LeanLeft,
            Shortcut::LeanRight => Text::LeanRight,
            Shortcut::Fish => Text::Fish,
            Shortcut::Fullscreen => Text::HelpFullDo,
            Shortcut::Help => Text::ShowHelp,
            Shortcut::Play => Text::HelpPlayDo,
            Shortcut::Back => Text::Back,
            Shortcut::Forward => Text::Forward,
            Shortcut::Previous => Text::PreviousFrame,
            Shortcut::Next => Text::NextFrame,
            Shortcut::Mute => Text::HelpMuteDo,
            Shortcut::Point => Text::SetPoint,
            Shortcut::Erase => Text::HelpDeleteDo,
            Shortcut::Undo => Text::Undo,
            Shortcut::Redo => Text::Redo,
            Shortcut::Photo => Text::HelpPhotoDo,
            Shortcut::Export => Text::HelpExportDo,
            Shortcut::Open => Text::OpenClip,
        })
    }

    /// Recommence tant que la touche est tenue. Les autres allument et éteignent : ils
    /// clignoteraient.
    pub fn repeats(self) -> bool {
        use Shortcut::*;
        let steps = [
            LeanLeft, LeanRight, Back, Forward, Previous, Next, Undo, Redo,
        ];
        steps.contains(&self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Press {
    pub key: Key,
    ctrl: bool,
    alt: bool,
    shift: bool,
}

impl Press {
    pub const fn of(key: Key, with: Modifiers) -> Press {
        Press {
            key,
            ctrl: with.command,
            alt: with.alt,
            shift: with.shift,
        }
    }

    /// Peut servir de raccourci. Échap ferme, Tab passe d'un bouton à l'autre ; Ctrl, Maj et les
    /// verrous n'en font pas un à eux seuls.
    pub fn usable(self) -> bool {
        use Key::*;
        let taken = [Escape, Tab, CapsLock, NumLock, ScrollLock, Fn];
        let held = [
            ShiftLeft,
            ShiftRight,
            ControlLeft,
            ControlRight,
            AltLeft,
            AltRight,
            SuperLeft,
            SuperRight,
        ];
        // Ctrl et ces touches agrandissent ou réduisent déjà toute la fenêtre.
        let resizes = self.ctrl && [Plus, Equals, Minus, Num0].contains(&self.key);
        !taken.contains(&self.key) && !held.contains(&self.key) && !resizes
    }

    pub fn name(self) -> String {
        let key = match self.key {
            Key::ArrowLeft => "←",
            Key::ArrowRight => "→",
            Key::ArrowUp => "↑",
            Key::ArrowDown => "↓",
            Key::Space => t(Text::KeySpace),
            Key::Delete => t(Text::KeyDelete),
            Key::Backspace => t(Text::KeyBackspace),
            Key::Enter => t(Text::KeyEnter),
            Key::Insert => t(Text::KeyInsert),
            Key::Home => t(Text::KeyHome),
            Key::End => t(Text::KeyEnd),
            Key::PageUp => t(Text::KeyPageUp),
            Key::PageDown => t(Text::KeyPageDown),
            Key::Quote => "'",
            key => key.symbol_or_name(),
        };
        self.spell([CTRL, "Alt", t(Text::KeyShift)], key)
    }

    fn spell(self, [ctrl, alt, shift]: [&str; 3], key: &str) -> String {
        let with = [(self.ctrl, ctrl), (self.alt, alt), (self.shift, shift)];
        let held = with.iter().filter(|(on, _)| *on).map(|(_, word)| *word);
        held.chain([key]).collect::<Vec<_>>().join("+")
    }
}

impl From<Press> for String {
    fn from(press: Press) -> String {
        press.spell(["Ctrl", "Alt", "Shift"], press.key.name())
    }
}

impl TryFrom<String> for Press {
    type Error = String;

    fn try_from(text: String) -> Result<Press, String> {
        let (with, key) = text.rsplit_once('+').unwrap_or(("", &text));
        let mut held = Modifiers::NONE;
        for word in with.split('+').filter(|w| !w.is_empty()) {
            match word {
                "Ctrl" => held.command = true,
                "Alt" => held.alt = true,
                "Shift" => held.shift = true,
                _ => return Err(text),
            }
        }
        let press = Key::from_name(key).map(|key| Press::of(key, held));
        press.filter(|p| p.usable()).ok_or(text)
    }
}

pub type Changes = Vec<(Shortcut, Press)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Keys(Vec<(Shortcut, Press)>);

impl Default for Keys {
    fn default() -> Keys {
        Keys::original(lang())
    }
}

impl Keys {
    pub fn original(lang: Lang) -> Keys {
        let rows = GROUPS.iter().flat_map(|(_, rows)| *rows);
        let all = rows.flat_map(|(_, shortcuts)| *shortcuts);
        Keys(all.map(|s| (*s, s.original(lang))).collect())
    }

    pub fn press(&self, shortcut: Shortcut) -> Press {
        let entry = self.0.iter().find(|(s, _)| *s == shortcut);
        entry.expect("rangé dans GROUPS").1
    }

    pub fn find(&self, press: Press) -> Option<Shortcut> {
        let mut all = self.0.iter().chain(&SPARE);
        all.find(|(_, p)| *p == press).map(|(s, _)| *s)
    }

    /// Donne cette touche à ce raccourci. Si un autre l'avait, il reçoit l'ancienne en échange, et
    /// on rend cet autre.
    pub fn set(&mut self, shortcut: Shortcut, press: Press) -> Option<Shortcut> {
        let old = self.press(shortcut);
        let mut other = None;
        for (s, p) in &mut self.0 {
            if *s == shortcut {
                *p = press;
            } else if *p == press {
                (*p, other) = (old, Some(*s));
            }
        }
        other
    }

    pub fn changes(&self, lang: Lang) -> Changes {
        let changed = self.0.iter().filter(|(s, p)| s.original(lang) != *p);
        changed.copied().collect()
    }

    pub fn with(mut self, changes: &Changes) -> Keys {
        for (shortcut, press) in changes {
            self.set(*shortcut, *press);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::Shortcut::*;
    use super::*;
    use crate::i18n::Lang::{En, Fr};

    fn press(key: Key) -> Press {
        Press::of(key, Modifiers::NONE)
    }

    #[test]
    fn every_shortcut_has_its_own_key() {
        for lang in [Fr, En] {
            let keys = Keys::original(lang);
            for (shortcut, press) in &keys.0 {
                assert_eq!(keys.find(*press), Some(*shortcut), "{lang:?}");
            }
        }
        assert_eq!(Keys::original(Fr).find(press(Key::A)), Some(LeanLeft));
        assert_eq!(Keys::original(En).find(press(Key::Q)), Some(LeanLeft));
        let with_ctrl = Press::of(Key::K, Modifiers::COMMAND);
        assert_eq!(
            Keys::original(Fr).find(with_ctrl),
            None,
            "Ctrl+K n'est pas K"
        );
    }

    #[test]
    fn a_key_already_in_use_is_exchanged() {
        let mut keys = Keys::original(Fr);
        assert_eq!(keys.set(Mute, press(Key::J)), None);
        assert_eq!(keys.find(press(Key::J)), Some(Mute));
        assert_eq!(
            keys.find(press(Key::M)),
            None,
            "l'ancienne touche est libre"
        );
        assert_eq!(keys.set(Mute, press(Key::K)), Some(Point));
        assert_eq!(keys.find(press(Key::K)), Some(Mute));
        assert_eq!(keys.find(press(Key::J)), Some(Point));
        assert_eq!(keys.set(Mute, press(Key::K)), None, "déjà la sienne");
    }

    #[test]
    fn spare_keys_work_until_they_are_chosen() {
        for lang in [Fr, En] {
            let mut keys = Keys::original(lang);
            for (key, shortcut) in [
                (press(Key::Semicolon), Next),
                (press(Key::Period), Next),
                // Sur un clavier français, le point se tape avec Maj.
                (Press::of(Key::Period, Modifiers::SHIFT), Next),
                (press(Key::Backspace), Erase),
                (Press::of(Key::Y, Modifiers::COMMAND), Redo),
            ] {
                assert_eq!(keys.find(key), Some(shortcut), "{key:?} {lang:?}");
            }
            keys.set(Mute, press(Key::Backspace));
            assert_eq!(keys.find(press(Key::Backspace)), Some(Mute));
        }
    }

    #[test]
    fn choices_survive_a_restart_even_in_another_language() {
        let mut keys = Keys::original(Fr);
        keys.set(Mute, press(Key::K));
        // Q ne sert à rien en français, mais penche la vue en anglais.
        keys.set(Fish, press(Key::Q));
        let all = Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT;
        keys.set(Export, Press::of(Key::F2, all));
        keys.set(Photo, Press::of(Key::Plus, Modifiers::ALT));
        let text = serde_json::to_string(&keys.changes(Fr)).unwrap();
        let read =
            |lang| Keys::original(lang).with(&serde_json::from_str::<Changes>(&text).unwrap());
        assert_eq!(read(Fr), keys);
        let english = read(En);
        for (shortcut, press) in &english.0 {
            assert_eq!(english.find(*press), Some(*shortcut), "deux pour {press:?}");
        }
        assert_eq!(english.press(Fish), press(Key::Q));
        assert_eq!(Keys::original(Fr).changes(Fr), []);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        for bad in [
            "",
            "Ctrl+",
            "Ctrl+Machin",
            "Bidule+K",
            "Escape",
            "Shift+Tab",
            "ShiftLeft",
        ] {
            let text = format!(r#"[["Mute","{bad}"]]"#);
            assert!(serde_json::from_str::<Changes>(&text).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_real_keys_can_be_chosen() {
        for key in [
            Key::Escape,
            Key::Tab,
            Key::ShiftLeft,
            Key::ControlRight,
            Key::CapsLock,
        ] {
            assert!(!press(key).usable(), "{key:?}");
        }
        for key in [Key::A, Key::Num0, Key::Space, Key::F5, Key::Enter] {
            assert!(press(key).usable(), "{key:?}");
        }
        for key in [Key::Plus, Key::Equals, Key::Minus, Key::Num0] {
            assert!(!Press::of(key, Modifiers::COMMAND).usable(), "Ctrl+{key:?}");
        }
    }

    #[test]
    fn keys_have_readable_names() {
        let shift = t(Text::KeyShift);
        let both = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(Press::of(Key::Z, both).name(), format!("{CTRL}+{shift}+Z"));
        assert_eq!(press(Key::Space).name(), t(Text::KeySpace));
        assert_eq!(press(Key::ArrowLeft).name(), "←");
        assert_eq!(press(Key::Semicolon).name(), ";");
        assert_eq!(press(Key::Num4).name(), "4");
    }
}
