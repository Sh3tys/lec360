//! Ce que macOS demande à part : les fichiers ouverts depuis le Finder, « Quitter » pendant un
//! export, la mise en veille et la langue.

use crate::i18n::{Key as Text, t};
use eframe::egui;
use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};
use objc2_foundation::{NSActivityOptions, NSArray, NSLocale, NSProcessInfo, NSURL, ns_string};
use std::cell::RefCell;
use std::mem::transmute;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static WINDOW: OnceLock<egui::Context> = OnceLock::new();
static EXPORTING: AtomicBool = AtomicBool::new(false);

type Activity = (
    NSActivityOptions,
    Retained<ProtocolObject<dyn NSObjectProtocol>>,
);
thread_local! {
    static ACTIVITY: RefCell<Option<Activity>> = const { RefCell::new(None) };
}

/// Fichier choisi dans le Finder depuis le dernier appel. Pendant un export, le Mac ne s'endort pas
/// et « Quitter » demande d'abord à la fenêtre ; pendant la lecture, l'écran reste allumé.
pub fn news(ctx: &egui::Context, exporting: bool, playing: bool) -> Option<PathBuf> {
    WINDOW.get_or_init(|| ctx.clone());
    EXPORTING.store(exporting, Relaxed);
    let mut needs = NSActivityOptions::empty();
    needs.set(NSActivityOptions::UserInitiated, exporting || playing);
    needs.set(NSActivityOptions::IdleDisplaySleepDisabled, playing);
    ACTIVITY.with_borrow_mut(|activity| {
        let current = activity.as_ref().map(|(options, _)| *options);
        if current.unwrap_or(NSActivityOptions::empty()) == needs {
            return;
        }
        let process = NSProcessInfo::processInfo();
        if let Some((_, old)) = activity.take() {
            // SAFETY : rendu par `beginActivity`, et une seule fois.
            unsafe { process.endActivity(&old) };
        }
        if !needs.is_empty() {
            let new = process.beginActivityWithOptions_reason(needs, ns_string!("lec360"));
            *activity = Some((needs, new));
        }
    });
    FILE.lock().unwrap().take()
}

/// À appeler après la boucle d'événements. eframe se tait quand la fenêtre n'a pas pu s'ouvrir.
pub fn explain_failure() {
    if WINDOW.get().is_none() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("lec360")
            .set_description(t(Text::CannotStart))
            .show();
    }
}

pub fn language() -> Option<String> {
    Some(NSLocale::preferredLanguages().firstObject()?.to_string())
}

type OpenFiles = extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>);
type MayQuit = extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply;

extern "C-unwind" fn open_files(_: &AnyObject, _: Sel, _: &NSApplication, files: &NSArray<NSURL>) {
    let path = files.firstObject().and_then(|file| file.path());
    *FILE.lock().unwrap() = path.map(|path| path.to_string().into());
    if let Some(window) = WINDOW.get() {
        window.request_repaint();
    }
}

extern "C-unwind" fn may_quit(
    _: &AnyObject,
    _: Sel,
    app: &NSApplication,
) -> NSApplicationTerminateReply {
    if !EXPORTING.load(Relaxed) {
        return NSApplicationTerminateReply::TerminateNow;
    }
    for window in app.windows() {
        window.performClose(None);
    }
    NSApplicationTerminateReply::TerminateCancel
}

/// À appeler une fois la boucle d'événements créée, avant son départ : macOS annonce dès ce moment
/// le fichier sur lequel on a double-cliqué. winit tient à rester le délégué de l'application, alors
/// on ajoute ces réponses au sien.
pub fn prepare() {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("fil principal"));
    let delegate = app.delegate().expect("délégué de winit");
    let object: &AnyObject = (*delegate).as_ref();
    let class = std::ptr::from_ref(object.class()).cast_mut();
    // SAFETY : les fonctions ont bien la forme annoncée, et la classe ne connaît pas ces noms.
    unsafe {
        let open_files = transmute::<OpenFiles, Imp>(open_files);
        class_addMethod(
            class,
            sel!(application:openURLs:),
            open_files,
            c"v@:@@".as_ptr(),
        );
        let may_quit = transmute::<MayQuit, Imp>(may_quit);
        class_addMethod(
            class,
            sel!(applicationShouldTerminate:),
            may_quit,
            c"Q@:@".as_ptr(),
        );
    }
    // macOS regarde ce que sait faire un délégué au moment où il le reçoit.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
}
