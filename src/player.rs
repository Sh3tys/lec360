//! Lecture à l'écran : mpv décode, empile les deux pistes et dessine dans une texture.

use crate::probe::ClipInfo;
use crate::render::Target;
use glow::HasContext;
use libmpv2::Mpv;
use libmpv2::events::{Event, PropertyData};
use libmpv2::render::{
    OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType, mpv_render_update,
};
use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub type GetProc = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

// mpv ne dit pas quelle image il vient de dessiner. Une bande de cases noires ou blanches, sous
// l'image, porte donc son numéro et celui de l'ouverture du clip.
const CELL: u32 = 16;
const FRAME_BITS: u32 = 20;
const OPENING_BITS: u32 = 4;
const CELLS: u32 = FRAME_BITS + OPENING_BITS;

pub const RETRY: Duration = Duration::from_millis(300);

pub struct Player {
    // Avant `mpv` : le contexte de rendu doit être libéré en premier.
    render: Option<RenderContext<'static>>,
    mpv: *mut Mpv,
    gl: Arc<glow::Context>,
    image: Option<Target>,
    fps: f64,
    last: u32,
    /// Numéro de l'ouverture en cours, de 1 à 15 : écarte les images encore en route de l'ancien clip.
    opening: u32,
    frame: u32,
    /// Une image du clip est arrivée : mpv accepte désormais les sauts.
    loaded: bool,
    wanted: Option<u32>,
    waiting: Option<Instant>,
    paused: bool,
    /// Depuis quand le clip est fini.
    ended: Option<Instant>,
    dropped: i64,
    error: Option<String>,
}

impl Player {
    pub fn new(
        gl: Arc<glow::Context>,
        get_proc: GetProc,
        repaint: impl Fn() + Send + Clone + 'static,
    ) -> Result<Player, String> {
        let mut mpv = Mpv::with_initializer(|i| {
            for (name, value) in [
                ("vo", "libmpv"),
                ("hwdec", "auto-copy-safe"),
                ("hr-seek", "yes"),
                ("keep-open", "yes"),
                ("pause", "yes"),
                // L'image arrive à l'heure et le rendu n'attend pas : l'interface reste fluide.
                ("video-timing-offset", "0"),
                // Un pixel dessiné par pixel filmé.
                ("keepaspect", "no"),
                ("scale", "bilinear"),
                ("dither-depth", "no"),
                // Rien à embellir dans une image encore à plat.
                ("gpu-dumb-mode", "yes"),
                ("osd-level", "0"),
                ("sub", "no"),
                ("audio-display", "no"),
                ("audio-client-name", "lec360"),
                // Sans sortie son, mpv arrêterait aussi la vidéo.
                ("audio-fallback-to-null", "yes"),
            ] {
                i.set_option(name, value)?;
            }
            // Un mpv sans scripts, comme celui livré pour macOS, ne connaît pas cette option.
            let _ = i.set_option("ytdl", "no");
            Ok(())
        })
        .map_err(message)?;
        mpv.set_wakeup_callback(repaint.clone());
        mpv.observe_property("eof-reached", libmpv2::Format::Flag, 0)
            .map_err(message)?;
        mpv.observe_property("frame-drop-count", libmpv2::Format::Int64, 0)
            .map_err(message)?;
        let mpv = Box::into_raw(Box::new(mpv));
        let mut player = Player {
            render: None,
            mpv,
            gl,
            image: None,
            fps: 1.0,
            last: 0,
            opening: 0,
            frame: 0,
            loaded: false,
            wanted: None,
            waiting: None,
            paused: true,
            ended: None,
            dropped: 0,
            error: None,
        };
        let mut render = player
            .mpv()
            .create_render_context([
                RenderParam::ApiType(RenderParamApiType::OpenGl),
                RenderParam::InitParams(OpenGLInitParams {
                    get_proc_address: |get: &GetProc, name| {
                        CString::new(name).map_or(std::ptr::null_mut(), |n| get(&n).cast_mut())
                    },
                    ctx: get_proc,
                }),
            ])
            .map_err(message)?;
        render.set_update_callback(repaint);
        player.render = Some(render);
        Ok(player)
    }

    fn mpv(&self) -> &'static Mpv {
        // SAFETY : libéré seulement par `drop`, après `render` qui l'emprunte.
        unsafe { &*self.mpv }
    }

    /// Envoie un ordre sans attendre. Attendre bloquerait : mpv attend lui-même que l'interface
    /// dessine l'image en cours, et finit par jeter cette image.
    fn send(&self, order: &[&str]) {
        let (_words, mut args) = words(order);
        // SAFETY : mpv copie les mots avant de rendre la main.
        unsafe {
            libmpv2_sys::mpv_command_async(self.mpv().ctx.as_ptr(), 0, args.as_mut_ptr());
        }
    }

    pub fn open(&mut self, clip: &ClipInfo) -> Result<(), String> {
        let layout = clip.mode.layout();
        let height = layout.track_h * 2;
        let size = (layout.track_w, height + CELL);
        if self.image.as_ref().is_none_or(|t| t.size() != size) {
            self.image = None; // rend la mémoire avant d'en redemander
            self.image = Some(Target::new(self.gl.clone(), size)?);
        }
        self.fps = clip.rate();
        self.last = clip.frames.saturating_sub(1);
        self.opening = self.opening % ((1 << OPENING_BITS) - 1) + 1;
        (self.frame, self.wanted, self.ended, self.error) = (0, None, None, None);
        self.loaded = false;
        self.waiting = Some(Instant::now());

        let path = std::path::absolute(&clip.path).map_err(|e| e.to_string())?;
        let path = path.as_os_str().as_bytes();
        let options = {
            let graph = self.graph(clip, height);
            format!("lavfi-complex=%{}%{graph}", graph.len())
        };
        let options = options.as_bytes();
        let load = |order: &[&[u8]]| {
            let (_words, mut args) = words(order);
            // SAFETY : mpv copie les mots avant de rendre la main.
            match unsafe { libmpv2_sys::mpv_command(self.mpv().ctx.as_ptr(), args.as_mut_ptr()) } {
                0.. => Ok(()),
                code => Err(message(libmpv2::Error::Raw(code))),
            }
        };
        // L'argument de position n'existe que depuis mpv 0.38.
        load(&[b"loadfile", path, b"replace", b"-1", options])
            .or_else(|_| load(&[b"loadfile", path, b"replace", options]))
    }

    fn graph(&self, clip: &ClipInfo, height: u32) -> String {
        let mut graph = format!("[vid1][vid2]vstack,pad=iw:{}", height + CELL);
        let (num, den) = clip.fps;
        for bit in 0..CELLS {
            let lit = match bit.checked_sub(FRAME_BITS) {
                None => format!("mod(floor(round(t*{num}/{den})/{}),2)", 1u32 << bit),
                Some(b) => (self.opening >> b & 1).to_string(),
            };
            graph += &format!(
                ",drawbox=x={}:y={height}:w={CELL}:h={CELL}:color=white:t=fill:enable='{lit}'",
                bit * CELL,
            );
        }
        // Avec ffmpeg 6, vstack oublie que les couleurs sont en pleine plage.
        graph + ",setparams=range=pc:colorspace=bt709[vo]"
    }

    /// À appeler à chaque affichage. Rend la nouvelle image et son numéro, s'il y en a une.
    pub fn update(&mut self) -> Option<(glow::Texture, u32)> {
        self.read_events();
        let render = self.render.as_ref()?;
        // mpv jette une image que la fenêtre, occupée ou cachée, n'a pas dessinée en 200 ms, et ne
        // l'annonce plus : on lui fait alors redessiner la dernière.
        let missed = self.waiting.is_some_and(|since| since.elapsed() > RETRY);
        if render.update().ok()? & mpv_render_update::Frame == 0 && !missed {
            return None;
        }
        if missed {
            self.waiting = Some(Instant::now());
        }
        let image = self.image.as_ref()?;
        let (texture, (w, h)) = (image.texture, image.size());
        unsafe {
            let before = self
                .gl
                .get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            // mpv attend l'état OpenGL de départ, qu'egui ne remet pas.
            self.gl.disable(glow::BLEND);
            self.gl.disable(glow::SCISSOR_TEST);
            let fbo = image.fbo().0.get() as i32;
            let drawn = render.render::<GetProc>(fbo, w as i32, h as i32, false);
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            drawn.ok()?;
        }
        let mut band = [0u8; (CELLS * CELL * 4) as usize];
        image.read_into(h - CELL / 2, (CELLS * CELL, 1), &mut band);
        let code = (0..CELLS).fold(0, |n, bit| {
            let lit = band[((bit * CELL + CELL / 2) * 4) as usize] > 127;
            n | (lit as u32) << bit
        });
        if code >> FRAME_BITS != self.opening {
            return None;
        }
        self.frame = code & ((1 << FRAME_BITS) - 1);
        if !std::mem::replace(&mut self.loaded, true)
            && let Some(n) = self.wanted
        {
            self.seek(n, true);
        }
        // La dernière image peut suivre l'annonce de la fin. Celle d'un fichier abîmé ne vient jamais.
        let expected = |end: Instant| self.frame < self.last && end.elapsed() < 10 * RETRY;
        if self.wanted.is_none_or(|n| n == self.frame) && !self.ended.is_some_and(expected) {
            (self.wanted, self.waiting) = (None, None);
        }
        Some((texture, self.frame))
    }

    fn read_events(&mut self) {
        while let Some(event) = self.mpv().wait_event(0.0) {
            match event {
                Ok(Event::PropertyChange {
                    name: "eof-reached",
                    change: PropertyData::Flag(true),
                    ..
                }) => {
                    (self.ended, self.paused) = (Some(Instant::now()), true);
                    self.waiting = Instant::now().checked_sub(2 * RETRY);
                }
                Ok(Event::PropertyChange {
                    name: "frame-drop-count",
                    change: PropertyData::Int64(n),
                    ..
                }) => self.dropped = n,
                // Un ordre refusé, par exemple un saut une fois le clip fermé : sans gravité.
                Err(libmpv2::Error::Raw(libmpv2::mpv_error::Command)) => {}
                Err(e) => self.error = Some(message(e)),
                _ => {}
            }
        }
    }

    pub fn image(&self) -> Option<&Target> {
        self.image.as_ref()
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.error.take()
    }

    /// Image affichée, ou celle demandée si elle n'est pas encore arrivée.
    pub fn target(&self) -> u32 {
        self.wanted.unwrap_or(self.frame)
    }

    /// Une image demandée n'est pas encore affichée : rappeler `update` après `RETRY`.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    pub fn dropped(&self) -> i64 {
        self.dropped
    }

    pub fn ended(&self) -> bool {
        self.ended.is_some()
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        if !paused && self.ended() {
            self.seek(0, true);
        }
        self.paused = paused;
        self.send(&["set", "pause", yes_no(paused)]);
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.send(&["set", "mute", yes_no(muted)]);
    }

    /// `exact` : cette image précisément. Sinon l'image clé d'avant, bien plus rapide à afficher.
    pub fn seek(&mut self, frame: u32, exact: bool) {
        let frame = frame.min(self.last);
        self.ended = None;
        self.wanted = exact.then_some(frame);
        self.waiting = Some(Instant::now());
        if !self.loaded {
            self.wanted = Some(frame);
            return;
        }
        // Un quart d'image en avance : l'arrondi ne peut pas faire sauter l'image voulue.
        let time = (frame as f64 - 0.25).max(0.0) / self.fps;
        let mode = if exact {
            "absolute+exact"
        } else {
            "absolute+keyframes"
        };
        self.send(&["seek", &format!("{time:.6}"), mode]);
    }

    /// Avance ou recule de `n` images, à partir de la dernière demandée, et met en pause.
    pub fn step(&mut self, n: i32) {
        self.set_paused(true);
        let from = self.target();
        let to = from.saturating_add_signed(n).min(self.last);
        if to == from {
            return;
        }
        if n == 1 && self.wanted.is_none() && self.loaded {
            self.wanted = Some(to);
            self.waiting = Some(Instant::now());
            self.send(&["frame-step"]);
        } else {
            self.seek(to, true);
        }
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// Mots d'un ordre, finis par zéro, et leurs adresses suivies d'un pointeur nul. En octets : un nom
/// de fichier n'est pas toujours de l'UTF-8.
fn words(order: &[impl AsRef<[u8]>]) -> (Vec<CString>, Vec<*const c_char>) {
    let words: Vec<CString> = order
        .iter()
        .flat_map(|w| CString::new(w.as_ref()))
        .collect();
    let ends = [std::ptr::null()];
    let args = words.iter().map(|w| w.as_ptr()).chain(ends).collect();
    (words, args)
}

fn message(e: libmpv2::Error) -> String {
    let libmpv2::Error::Raw(code) = e else {
        return format!("mpv : {e}");
    };
    // SAFETY : mpv rend un texte fixe, même pour un code qu'il ne connaît pas.
    let text = unsafe { CStr::from_ptr(libmpv2_sys::mpv_error_string(code)) };
    format!("mpv : {}", text.to_string_lossy())
}

impl Drop for Player {
    fn drop(&mut self) {
        // libmpv2 7.0 libère nos fonctions de rappel avant d'arrêter mpv, qui peut encore les
        // appeler. On les remplace d'abord par des fonctions vides.
        if let Some(render) = &mut self.render {
            render.set_update_callback(|| ());
        }
        self.render = None;
        // SAFETY : créé par `Box::into_raw` dans `new`, et plus personne ne l'emprunte.
        let mut mpv = unsafe { Box::from_raw(self.mpv) };
        mpv.set_wakeup_callback(|| ());
    }
}
