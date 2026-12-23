//! Suit le sujet dans tout le clip pendant qu'on continue à utiliser la fenêtre.

use crate::export::decode_command;
use crate::nets::Nets;
use crate::orientation::{Motion, Track};
use crate::probe::ClipInfo;
use crate::pursuit::{Eye, Place, Seen, Tracker, pick};
use crate::subject::{STEP, Subject};
use glam::{Quat, Vec2, Vec3};
use std::collections::BTreeSet;
use std::io::Read;
use std::ops::Range;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Relevés décodés d'un coup en remontant le temps. La GoPro met une image clé toutes les trente
/// images, soit dix relevés.
const BATCH: usize = 20;

pub struct Order {
    pub clip: ClipInfo,
    pub track: Option<Arc<Track>>,
    pub path: Subject,
    pub frame: u32,
    /// Direction montrée sur cette image, dans le repère de la caméra.
    pub at: Vec3,
    /// Taille en degrés d'une chose à suivre sans chercher à savoir ce que c'est.
    pub size: Option<f32>,
    /// Partie gardée du clip : à faire en premier.
    pub trim: (u32, u32),
}

#[derive(Debug)]
pub enum News {
    /// Quelqu'un ou quelque chose de reconnu. Les directions sont dans le repère de la caméra.
    Found(Place),
    Nothing,
    Seen(usize, Option<Place>),
    Unreadable,
    Failed(String),
}

#[derive(Default)]
pub struct Hunt {
    news: Option<Receiver<News>>,
    /// Le travail s'arrête quand il n'existe plus.
    alive: Arc<()>,
    worker: Option<JoinHandle<()>>,
}

impl Hunt {
    pub fn start(&mut self, order: Order) {
        self.cancel();
        let (watch, previous) = (Arc::downgrade(&self.alive), self.worker.take());
        let (tx, rx) = channel();
        let work = move || {
            previous.map(JoinHandle::join);
            let end = follow(&order, &tx, || watch.strong_count() > 0);
            let _ = end.map_err(|news| tx.send(news));
        };
        let thread = thread::Builder::new().name("suivi".into());
        (self.news, self.worker) = (Some(rx), thread.spawn(work).ok());
    }

    pub fn cancel(&mut self) {
        (self.alive, self.news) = (Arc::new(()), None);
    }

    /// Arrête et attend. À appeler avant de quitter : le pilote graphique plante si un fil dessine
    /// encore.
    pub fn stop(&mut self) {
        self.cancel();
        self.worker.take().map(JoinHandle::join);
    }

    pub fn running(&self) -> bool {
        self.news.is_some()
    }

    pub fn news(&mut self) -> Vec<News> {
        let mut all = Vec::new();
        while let Some(rx) = &self.news {
            match rx.try_recv() {
                Ok(news) => all.push(news),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => self.news = None,
            }
        }
        all
    }
}

type Image = (usize, Vec<u8>);

fn follow(order: &Order, news: &Sender<News>, alive: impl Fn() -> bool) -> Result<(), News> {
    let Order { clip, path, .. } = order;
    let step = path.nearest(order.frame);
    let (all, kept) = (path.missing(step), path.around(order.trim));
    let low = (*kept.start()).clamp(all.start, step);
    let high = (*kept.end() + 1).clamp(step + 1, all.end);
    let shown = images(clip, step..step + 1, false);
    let nets = Nets::load().map_err(News::Failed)?;
    let mut eye = Eye::new(clip.mode.layout()).map_err(News::Failed)?;
    let next = |images: &Receiver<Image>| loop {
        match images.recv_timeout(Duration::from_millis(100)) {
            _ if !alive() => return None,
            Ok(image) => return Some(image),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    };

    let Some((_, image)) = next(&shown) else {
        return if alive() {
            Err(News::Unreadable)
        } else {
            Ok(())
        };
    };
    let cam = order.cam_from_level(step as u32 * STEP);
    eye.show(&image, cam);
    let at = order.cam_from_level(order.frame).conjugate() * order.at;
    let (kind, place) = match order.size {
        Some(size) => (
            None,
            Place {
                at,
                size: Vec2::splat(size.to_radians()),
            },
        ),
        None => match pick(&nets, &mut eye, at) {
            Some((kind, place)) => (Some(kind), place),
            None => return Err(News::Nothing),
        },
    };
    let _ = news.send(News::Found(Place {
        at: cam * place.at,
        ..place
    }));

    let mut onward = Tracker::new(&nets, &mut eye, kind, place);
    let mut run = |tracker: &mut Tracker, steps: Range<usize>, back: bool| {
        let mut unread: BTreeSet<usize> = steps.clone().collect();
        let coming = images(clip, steps, back);
        while let Some((step, image)) = next(&coming) {
            unread.remove(&step);
            let cam = order.cam_from_level(step as u32 * STEP);
            eye.show(&image, cam);
            let _ = match tracker.step(&mut eye) {
                Seen::At(p) => news.send(News::Seen(
                    step,
                    Some(Place {
                        at: cam * p.at,
                        ..p
                    }),
                )),
                Seen::Hidden => news.send(News::Seen(step, None)),
                // Les derniers relevés étaient ceux de quelqu'un d'autre : on les retire.
                Seen::Mistaken(n) => (0..n as usize).try_for_each(|i| {
                    let step = if back { step + i } else { step - i };
                    news.send(News::Seen(step, None))
                }),
            };
        }
        if unread.is_empty() || !alive() {
            return Ok(());
        }
        // Passage abîmé, où le sujet ne se verra jamais, ou vidéo disparue, à reprendre plus tard ?
        next(&images(clip, step..step + 1, false)).ok_or(News::Unreadable)?;
        for step in unread {
            let _ = news.send(News::Seen(step, None));
        }
        Ok(())
    };
    run(&mut onward, step + 1..high, false)?;
    // En remontant le temps, on sait déjà à quoi ressemble le sujet.
    let mut backward = onward.clone();
    backward.rewind(place);
    run(&mut backward, low..step, true)?;
    run(&mut onward, high..all.end, false)?;
    run(&mut backward, all.start..low, true)
}

impl Order {
    fn cam_from_level(&self, frame: u32) -> Quat {
        self.track.as_ref().map_or(Quat::IDENTITY, |t| {
            let level = t.reference(frame, Motion::UPRIGHT);
            (t.world_from_cam(frame).conjugate() * level).normalize()
        })
    }
}

/// Une image par relevé, décodées d'avance dans un autre fil. `back` : de la dernière à la première.
fn images(clip: &ClipInfo, steps: Range<usize>, back: bool) -> Receiver<Image> {
    // À rebours, un paquet entier attend son tour pendant que le suivant se décode.
    let (tx, rx) = sync_channel(if back { BATCH } else { 3 });
    let clip = clip.clone();
    thread::spawn(move || {
        if !back {
            decode(&clip, steps, |image| tx.send(image).is_ok());
            return;
        }
        // ffmpeg ne sait lire qu'à l'endroit : un paquet à la fois, qu'on retourne.
        let mut end = steps.end;
        while end > steps.start {
            let start = ((end - 1) / BATCH * BATCH).max(steps.start);
            let mut batch = Vec::new();
            decode(&clip, start..end, |image| {
                batch.push(image);
                true
            });
            for image in batch.into_iter().rev() {
                if tx.send(image).is_err() {
                    return;
                }
            }
            end = start;
        }
    });
    rx
}

/// Donne chaque image à `each`, jusqu'à la dernière ou tant qu'il répond oui.
fn decode(clip: &ClipInfo, steps: Range<usize>, mut each: impl FnMut(Image) -> bool) {
    if steps.is_empty() {
        return;
    }
    let (start, count) = (steps.start as u32 * STEP, steps.len() as u32);
    // La carte graphique va plus vite, mais met une demi-seconde à se préparer.
    let mut command = decode_command(clip, start, count, STEP, count > 1);
    let Ok(mut child) = command.stderr(Stdio::null()).spawn() else {
        return;
    };
    let mut input = child.stdout.take().unwrap();
    let layout = clip.mode.layout();
    for step in steps {
        let mut image = vec![0; (layout.track_w * layout.track_h * 3) as usize];
        if input.read_exact(&mut image).is_err() || !each((step, image)) {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}
