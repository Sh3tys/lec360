//! Textes visibles, en français et en anglais.

use crate::export::Problem;
use crate::probe::ClipError;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

static LANG: LazyLock<Lang> = LazyLock::new(|| {
    let vars = ["LC_ALL", "LC_MESSAGES", "LANG"].map(|v| std::env::var(v).ok());
    #[cfg(target_os = "macos")]
    let vars = vars.into_iter().chain([crate::mac::language()]);
    detect(vars)
});

/// La première variable remplie l'emporte, comme pour les autres programmes.
fn detect(vars: impl IntoIterator<Item = Option<String>>) -> Lang {
    match vars.into_iter().flatten().find(|v| !v.is_empty()) {
        Some(v) if v.starts_with("fr") => Lang::Fr,
        _ => Lang::En,
    }
}

pub fn lang() -> Lang {
    *LANG
}

pub fn t(key: Key) -> &'static str {
    text(key, *LANG)
}

macro_rules! texts {
    ($($key:ident: $fr:literal, $en:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Key { $($key),* }
        impl Key {
            pub const ALL: &[Key] = &[$(Key::$key),*];
        }
        fn text(key: Key, lang: Lang) -> &'static str {
            match (key, lang) {
                $((Key::$key, Lang::Fr) => $fr, (Key::$key, Lang::En) => $en,)*
            }
        }
    };
}

texts! {
    Open: "Ouvrir", "Open";
    OpenHint: "Ouvrir un fichier .360 ({})", "Open a .360 file ({})";
    Opening: "Ouverture…", "Opening…";
    Welcome: "Ouvrez une vidéo 360 de votre caméra", "Open a 360 video from your camera";
    DropHere: "ou déposez un fichier .360 ici", "or drop a .360 file here";
    ClipFiles: "Vidéos 360", "360 videos";
    Previous: "Clip précédent du dossier", "Previous clip in the folder";
    Next: "Clip suivant du dossier", "Next clip in the folder";
    Play: "Lire ({})", "Play ({})";
    Pause: "Pause ({})", "Pause ({})";
    Mute: "Couper le son ({})", "Mute ({})";
    Unmute: "Remettre le son ({})", "Unmute ({})";
    Horizon: "Horizon", "Horizon";
    HorizonHint: "Garder l'horizon droit", "Keep the horizon level";
    Stabilise: "Stabiliser", "Stabilise";
    StabiliseHint: "Enlever les secousses", "Remove shakes";
    Follow: "Suivre", "Follow";
    FollowHint: "Tourner avec la caméra dans les virages. Se coupe quand on tourne la vue.",
        "Turn with the camera. Switches off when you rotate the view.";
    FollowNeedsStabilise: "Activez d'abord « Stabiliser »", "Turn on \u{201c}Stabilise\u{201d} first";
    NoMotionData: "Ce fichier ne contient pas les mouvements de la caméra",
        "This file has no camera motion data";
    Subject: "Sujet", "Subject";
    SubjectHint: "Garder au centre la personne ou l'objet choisi",
        "Keep the person or object you picked in the middle";
    SubjectStop: "Ne plus suivre ce sujet", "Stop following this subject";
    SubjectLost: "Perdu de vue. Cliquez dessus s'il réapparaît.",
        "Out of sight. Click it again if it comes back.";
    SubjectProgress: "Suivi du sujet", "Following the subject";
    SubjectNotFound: "Le sujet n'a pas été retrouvé pour finir de le suivre. Cliquez de nouveau dessus là où la vue le perd.",
        "The subject was not found again to finish following it. Click it again where the view loses it.";
    PointsRemoved: "Les points de cadrage placés après ont été retirés : la vue suit ce sujet jusqu'à la fin.",
        "The framing points after this moment were removed: the view follows this subject to the end.";
    NothingThere: "Rien de reconnu à cet endroit.", "Nothing was recognised there.";
    FollowAnyway: "Suivre cet endroit quand même", "Follow this spot anyway";
    Fish: "Effet poisson", "Fisheye";
    FishHint: "Effet poisson ({}) : l'image s'arrondit et la séparation entre les deux objectifs s'efface",
        "Fisheye ({}): the picture gets rounder and the line between the two lenses goes away";
    AspectHint: "Forme de l'image", "Picture shape";
    Keyframe: "Poser un point de cadrage ici ({})", "Set a framing point here ({})";
    KeyframeUpdate: "Mettre à jour ce point ({})", "Update this point ({})";
    KeyframeMark: "Point de cadrage. Clic pour y aller, {} pour l'effacer.",
        "Framing point. Click to go there, {} to remove it.";
    Transition: "Transition", "Transition";
    TransitionHint: "Comment la vue passe d'un point à l'autre",
        "How the view goes from one point to the other";
    CurveSmooth: "Douce", "Smooth";
    CurveSteady: "Régulière", "Steady";
    CurveFaster: "Accélérée", "Speeding up";
    CurveSlower: "Ralentie", "Slowing down";
    CurveSwift: "Vive", "Swift";
    CurveCut: "Coupe nette", "Cut";
    TrialView: "Vue à l'essai. {} pour la garder ici.", "Trial view. Press {} to keep it here.";
    TrimStart: "Début de la vidéo exportée", "Start of the exported video";
    TrimEnd: "Fin de la vidéo exportée", "End of the exported video";
    Timeline: "Barre de temps", "Timeline";
    Fullscreen: "Plein écran ({})", "Full screen ({})";
    Help: "Aide ({})", "Help ({})";
    Close: "Fermer", "Close";
    Photo: "Photo", "Photo";
    PhotoHint: "Prendre cette image en photo ({})", "Take a photo of this frame ({})";
    PhotoSave: "Enregistrer la photo", "Save photo";
    PhotoSaved: "Photo enregistrée", "Photo saved";
    ErrPhoto: "Photo non enregistrée", "Photo not saved";
    SizeLabel: "Taille", "Size";
    SizeNatural: "Naturelle", "Natural";
    SizeNaturalNote: "Tout le détail filmé, sans agrandir.", "All the detail that was filmed, not enlarged.";
    SizeLargeNote: "Plus grande, pas plus nette.", "Larger, not sharper.";
    SizeFull: "360 entière", "Full 360";
    SizeFullNote: "Toute la sphère, pour les visionneuses de photos 360.", "The whole sphere, for 360 photo viewers.";
    FileType: "Format du fichier", "File format";
    FileTypeNote: "PNG : aucune perte. JPEG : bien plus léger.", "PNG: no loss. JPEG: much lighter.";
    SaveIn: "Enregistrer dans", "Save in";
    ChangeFolder: "Choisir un autre dossier", "Choose another folder";
    OpenFolder: "Ouvrir le dossier", "Open folder";
    Export: "Exporter", "Export";
    Exporting: "Export :", "Export:";
    ExportHint: "Exporter la vidéo ({})", "Export the video ({})";
    StartExport: "Lancer l'export", "Start export";
    CancelExport: "Annuler l'export", "Cancel export";
    ExportForgotten: "L'export n'a pas été lancé : le suivi du sujet n'était pas fini.",
        "The export was not started: the subject was still being followed.";
    ExportDone: "Vidéo exportée", "Video exported";
    ExportRepaired: "L'original contient des images illisibles : elles ont été remplacées par leurs voisines.",
        "The original contains unreadable frames: they were replaced by their neighbours.";
    Length: "durée", "length";
    BestQuality: "Qualité maximale", "Best quality";
    BestQualityNote: "4K en H.265 : tout le détail filmé, dans un fichier plus lourd.",
        "4K in H.265: all the detail that was filmed, in a larger file.";
    H264Note: "Lu par tous les appareils.", "Plays on every device.";
    H265Note: "Plus léger à qualité égale, pour appareils récents.", "Lighter for the same quality, for recent devices.";
    QualityLabel: "Qualité", "Quality";
    QualityLight: "Légère", "Light";
    QualityStandard: "Standard", "Standard";
    QualityHigh: "Haute", "High";
    QualityMax: "Max", "Max";
    FileName: "Nom du fichier", "File name";
    Name: "Nom", "Name";
    Preparing: "Préparation…", "Getting ready…";
    Finishing: "Finalisation…", "Finishing…";
    Remaining: "Reste environ", "Time left: about";
    KeepUsing: "Vous pouvez continuer à utiliser lec360.", "You can keep using lec360.";
    CannotStart: "lec360 n'a pas pu s'ouvrir sur ce Mac.", "lec360 could not open on this Mac.";
    MenuAbout: "À propos de lec360", "About lec360";
    MenuHide: "Masquer lec360", "Hide lec360";
    MenuHideOthers: "Masquer les autres", "Hide Others";
    MenuShowAll: "Tout afficher", "Show All";
    MenuQuit: "Quitter lec360", "Quit lec360";
    MenuWindow: "Fenêtre", "Window";
    MenuMinimise: "Placer dans le Dock", "Minimize";
    QuitTitle: "Un export est en cours", "An export is running";
    QuitText: "Quitter maintenant l'annule et efface le fichier commencé.",
        "Quitting now cancels it and deletes the unfinished file.";
    QuitStay: "Continuer l'export", "Keep exporting";
    QuitLeave: "Quitter", "Quit";
    HelpView: "La vue", "The view";
    HelpDrag: "Glisser", "Drag";
    HelpDragDo: "Tourner la vue", "Rotate the view";
    HelpWheel: "Molette", "Wheel";
    HelpWheelDo: "Zoomer. Trackpad : pincez, ou glissez à deux doigts",
        "Zoom. Trackpad: pinch, or slide two fingers";
    HelpPlanet: "Planète", "Planet";
    HelpPlanetDo: "Dézoomer à fond, puis tirer l'image vers le haut",
        "Zoom all the way out, then drag the picture up";
    HelpClick: "Clic", "Click";
    HelpClickDo: "Suivre cette personne ou cet objet", "Follow this person or object";
    HelpDouble: "Double-clic", "Double-click";
    HelpDoubleDo: "Revenir face à la caméra", "Look straight ahead again";
    HelpFishDo: "Effet poisson : arrondir l'image, effacer la séparation des objectifs",
        "Fisheye: rounder picture, no line between the lenses";
    HelpLeanDo: "Pencher", "Tilt";
    HelpPlayback: "La lecture", "Playback";
    HelpPlayDo: "Lire ou mettre en pause", "Play or pause";
    HelpJumpDo: "Reculer ou avancer de 5 s", "Back or forward 5 s";
    HelpStepDo: "Image par image", "Frame by frame";
    HelpMuteDo: "Couper le son", "Mute";
    HelpFullDo: "Plein écran", "Full screen";
    HelpPhotoDo: "Photo de l'image", "Photo of the frame";
    HelpExportDo: "Exporter la vidéo", "Export the video";
    HelpEdit: "Le montage", "Editing";
    HelpPointDo: "Poser un point de cadrage : la vue glissera d'un point à l'autre",
        "Set a framing point: the view glides from one point to the next";
    HelpCurveDo: "En pause entre deux points : accélérer, ralentir, couper net",
        "Paused between two points: speed up, slow down, cut";
    HelpDeleteDo: "Effacer le point affiché", "Remove the point shown";
    HelpUndoDo: "Annuler ({} pour rétablir)", "Undo ({} to redo)";
    HelpTrimDo: "Glisser les poignées orange pour couper le début et la fin",
        "Drag the orange handles to cut the start and the end";
    HelpTrim: "Poignées", "Handles";
    Settings: "Paramètres", "Settings";
    SubjectFrame: "Cadre du sujet", "Subject frame";
    FrameAlways: "Toujours", "Always";
    FrameBriefly: "Un instant", "Briefly";
    SubjectFrameNote: "Visible ici, jamais dans vos vidéos et photos.",
        "Only shown here, never in your videos and photos.";
    SettingsNote: "Raccourcis : cliquez sur une touche pour la changer.",
        "Keyboard shortcuts. Click a key to change it.";
    PressKey: "Appuyez sur la nouvelle touche. Échap pour garder l'ancienne.",
        "Press the new key. Escape to keep the old one.";
    KeysSwapped: "{key} servait à « {what} » : les deux touches sont échangées.",
        "{key} was used for \u{201c}{what}\u{201d}: the two keys were swapped.";
    OriginalKeys: "Remettre les touches d'origine", "Restore the original keys";
    LeanLeft: "Pencher à gauche", "Tilt left";
    LeanRight: "Pencher à droite", "Tilt right";
    Back: "Reculer de 5 s", "Back 5 s";
    Forward: "Avancer de 5 s", "Forward 5 s";
    PreviousFrame: "Image précédente", "Previous frame";
    NextFrame: "Image suivante", "Next frame";
    SetPoint: "Poser un point de cadrage", "Set a framing point";
    Undo: "Annuler", "Undo";
    Redo: "Rétablir", "Redo";
    UndoRedo: "Annuler, rétablir", "Undo, redo";
    OpenClip: "Ouvrir une vidéo", "Open a video";
    ShowHelp: "Afficher l'aide", "Show help";
    KeySpace: "Espace", "Space";
    KeyDelete: "Suppr", "Delete";
    KeyBackspace: "Retour arrière", "Backspace";
    KeyEnter: "Entrée", "Enter";
    KeyInsert: "Inser", "Insert";
    KeyHome: "Début", "Home";
    KeyEnd: "Fin", "End";
    KeyPageUp: "Page préc.", "Page Up";
    KeyPageDown: "Page suiv.", "Page Down";
    KeyShift: "Maj", "Shift";
    SlowPlayback: "La lecture est saccadée : ce PC ne décode pas ces vidéos assez vite. L'export, lui, sera complet.",
        "Playback is choppy: this computer cannot decode these videos fast enough. Exports will still be complete.";
    ErrNotFound: "Ce fichier n'existe plus.", "This file no longer exists.";
    ErrIncomplete: "Ce fichier est incomplet : la copie n'est pas terminée, ou il est abîmé.",
        "This file is incomplete: it is still being copied, or it is damaged.";
    ErrNotThreeSixty: "Ce fichier n'est pas une vidéo 360 de GoPro MAX.", "This file is not a GoPro MAX 360 video.";
    ErrMode: "Ce format 360 n'est pas encore pris en charge", "This 360 format is not supported yet";
    ErrTool: "Il manque un programme. Installez ffmpeg avec votre gestionnaire de logiciels, par exemple",
        "A program is missing. Install ffmpeg with your package manager, for example";
    ErrOther: "Impossible d'ouvrir ce fichier", "Cannot open this file";
    ErrFolder: "Impossible d'écrire dans ce dossier. Choisissez-en un autre",
        "Cannot write to this folder. Choose another one";
    ErrDiskFull: "Le disque est plein. Libérez de la place, ou choisissez un autre dossier.",
        "The disk is full. Free some space, or choose another folder.";
    ErrTooLarge: "Ce disque refuse les fichiers de plus de 4 Go. Choisissez un autre dossier.",
        "This drive refuses files over 4 GB. Choose another folder.";
    ErrSource: "La vidéo d'origine ne se lit plus : carte retirée, fichier déplacé ou abîmé.",
        "The original video can no longer be read: card removed, file moved or damaged.";
    ErrNoEncoder: "Aucun encodeur utilisable. Essayez l'autre format, ou installez la version complète de ffmpeg.",
        "No usable encoder. Try the other format, or install the full version of ffmpeg.";
    ErrExport: "L'export a échoué", "The export failed";
    ErrSave: "Vos réglages ne peuvent pas être enregistrés", "Your settings cannot be saved";
    ErrFollow: "Le suivi n'a pas pu se faire", "Following did not work";
}

const INSTALL: &str = if cfg!(target_os = "macos") {
    "brew install ffmpeg"
} else {
    "sudo pacman -S ffmpeg\nsudo apt install ffmpeg\nsudo dnf install ffmpeg"
};

pub fn describe(e: &ClipError) -> String {
    match e {
        ClipError::NotFound => t(Key::ErrNotFound).into(),
        ClipError::Incomplete => t(Key::ErrIncomplete).into(),
        ClipError::NotThreeSixty => t(Key::ErrNotThreeSixty).into(),
        ClipError::UnsupportedMode { w, h } => format!("{} ({w}x{h}).", t(Key::ErrMode)),
        ClipError::ToolMissing(name) => format!("{} :\n\n{INSTALL}\n\n({name})", t(Key::ErrTool)),
        ClipError::Other(detail) => format!("{} : {detail}", t(Key::ErrOther)),
    }
}

pub fn describe_problem(p: &Problem) -> String {
    match p {
        Problem::Folder(detail) => format!("{} ({detail}).", t(Key::ErrFolder)),
        Problem::DiskFull => t(Key::ErrDiskFull).into(),
        Problem::TooLarge => t(Key::ErrTooLarge).into(),
        Problem::Source(_) => t(Key::ErrSource).into(),
        Problem::NoEncoder => t(Key::ErrNoEncoder).into(),
        Problem::ToolMissing => describe(&ClipError::ToolMissing("ffmpeg")),
        Problem::Other(detail) => format!("{} : {detail}", t(Key::ErrExport)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_both_languages() {
        for key in Key::ALL {
            assert!(
                !text(*key, Lang::Fr).is_empty() && !text(*key, Lang::En).is_empty(),
                "{key:?}"
            );
        }
    }

    #[test]
    fn language_follows_the_system() {
        let lang = |vars: [Option<&str>; 3]| detect(vars.map(|v| v.map(str::to_owned)));
        assert_eq!(lang([None, None, Some("fr_FR.UTF-8")]), Lang::Fr);
        assert_eq!(lang([None, None, Some("de_DE.UTF-8")]), Lang::En);
        assert_eq!(
            lang([None, Some("en_US.UTF-8"), Some("fr_FR.UTF-8")]),
            Lang::En
        );
        assert_eq!(
            lang([Some("fr_CA"), Some("en_US"), Some("en_US")]),
            Lang::Fr
        );
        // Une variable vide compte comme absente.
        assert_eq!(lang([Some(""), None, Some("fr")]), Lang::Fr);
        assert_eq!(lang([None, None, None]), Lang::En);
    }

    #[test]
    fn clip_errors_are_explained() {
        for e in [
            ClipError::NotFound,
            ClipError::Incomplete,
            ClipError::NotThreeSixty,
            ClipError::UnsupportedMode { w: 1920, h: 1080 },
            ClipError::ToolMissing("ffprobe"),
            ClipError::Other("détail".into()),
        ] {
            assert!(describe(&e).len() > 20, "{e:?}");
        }
        assert!(describe(&ClipError::UnsupportedMode { w: 1920, h: 1080 }).contains("1920x1080"));
        assert!(describe(&ClipError::ToolMissing("ffprobe")).contains("ffprobe"));
    }
}
