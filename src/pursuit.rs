//! Suit une personne ou un objet d'image en image, partout autour de la caméra.
//!
//! Comment ça se décide : docs/fonctionnement.md.

use crate::framing::View;
use crate::gl_offscreen::Offscreen;
use crate::layout::Layout;
use crate::nets::{Area, Found, Input, Nets, PERSON, PORTRAIT, Print, SCENE, SEARCH, TEMPLATE};
use crate::render::{Renderer, Source, Target};
use crate::subject::{angles, direction, facing};
use glam::{Quat, Vec2, Vec3};

/// Direction d'une chose, et sa largeur et sa hauteur apparentes en radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: Vec3,
    pub size: Vec2,
}

impl Place {
    pub const fn point(at: Vec3) -> Place {
        Place {
            at,
            size: Vec2::ZERO,
        }
    }

    fn side(self) -> f32 {
        self.size.element_product().sqrt()
    }

    fn gap(self, o: Place) -> f32 {
        self.at.angle_between(o.at)
    }

    fn spread(self, o: Place) -> f32 {
        let r = self.side() / o.side();
        r.max(1.0 / r)
    }

    fn overlap(self, o: Place) -> f32 {
        let there = angles(facing(self.at).conjugate() * o.at);
        let here = Area {
            centre: Vec2::ZERO,
            size: self.size,
        };
        here.overlap(Area {
            centre: Vec2::from(there.map(f32::to_radians)),
            size: o.size,
        })
    }
}

#[derive(Clone, Copy)]
struct Lens {
    aim: Quat,
    fov: f32,
}

impl Lens {
    fn new(at: Vec3, fov: f32) -> Lens {
        Lens {
            aim: facing(at),
            fov,
        }
    }

    /// Vue où cette chose occupe environ `1 / room` du côté.
    fn on(p: Place, room: f32) -> Lens {
        let ahead = Place { at: Vec3::Z, ..p };
        let (mut low, mut high) = (2.0, 260.0);
        for _ in 0..16 {
            let fov = (low + high) / 2.0;
            let size = Lens::new(Vec3::Z, fov).area(ahead).size;
            if size.element_product().sqrt() * room > 1.0 {
                low = fov;
            } else {
                high = fov;
            }
        }
        Lens::new(p.at, high)
    }

    /// Vue pour repérer cette chose et ce qui l'entoure. Trop serrée, une personne lointaine
    /// devient floue et n'est plus reconnue.
    fn wide(p: Place, room: f32) -> Lens {
        let whole = (p.size.max_element().to_degrees() * 1.5).min(170.0);
        let fov = Lens::on(p, room).fov.clamp(28.0, 130.0).max(whole);
        Lens::new(p.at, fov)
    }

    fn view(&self) -> View {
        View {
            cam_from_view: self.aim,
            fov: self.fov,
            fish: 0.0,
        }
    }

    fn ray(&self, p: Vec2) -> Vec3 {
        self.view().ray(p * 2.0 - 1.0)
    }

    fn point(&self, at: Vec3) -> Vec2 {
        (self.view().point(at) + 1.0) / 2.0
    }

    fn place(&self, a: Area) -> Place {
        let edge = |x: f32, y: f32| self.ray(a.centre + a.size * Vec2::new(x, y) / 2.0);
        let [l, r, t, b] =
            [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)].map(|(x, y)| edge(x, y));
        Place {
            at: (l + r + t + b).normalize(),
            size: Vec2::new(l.angle_between(r), t.angle_between(b)),
        }
    }

    fn area(&self, p: Place) -> Area {
        let turn = facing(p.at);
        let edge = |x: f32, y: f32| self.point(turn * direction([x, y].map(f32::to_degrees)));
        let half = p.size / 2.0;
        Area {
            centre: self.point(p.at),
            size: Vec2::new(
                edge(half.x, 0.0).distance(edge(-half.x, 0.0)),
                edge(0.0, half.y).distance(edge(0.0, -half.y)),
            ),
        }
    }
}

pub struct Eye {
    renderer: Renderer,
    targets: Vec<Target>,
    cam_from_level: Quat,
    offscreen: Offscreen,
}

impl Eye {
    pub fn new(layout: Layout) -> Result<Eye, String> {
        let offscreen = Offscreen::new()?;
        Ok(Eye {
            renderer: Renderer::new(offscreen.gl().clone(), layout)?,
            targets: Vec::new(),
            cam_from_level: Quat::IDENTITY,
            offscreen,
        })
    }

    /// `cam_from_level` : repère où les gens tiennent debout, vers la caméra.
    pub fn show(&mut self, yuv: &[u8], cam_from_level: Quat) {
        self.renderer.upload(Source::Yuv420(yuv), 0);
        self.cam_from_level = cam_from_level;
    }

    fn look(&mut self, lens: Lens, side: u32) -> Vec<u8> {
        let size = (side, side);
        let known = self.targets.iter().position(|t| t.size() == size);
        let i = known.unwrap_or_else(|| {
            let new = Target::new(self.offscreen.gl().clone(), size);
            self.targets.push(new.expect("petite image"));
            self.targets.len() - 1
        });
        self.targets[i].bind();
        let view = View {
            cam_from_view: (self.cam_from_level * lens.aim).normalize(),
            fov: lens.fov,
            fish: 0.0,
        };
        self.renderer.draw(&view, size, false);
        self.targets[i].read_rgba()
    }

    fn portrait(&mut self, p: Place) -> Vec<u8> {
        const SIDE: u32 = 320;
        let lens = Lens::on(p, p.size.max_element() / p.side() / 0.9);
        let (view, area) = (self.look(lens, SIDE), lens.area(p));
        let (w, h) = PORTRAIT;
        let colour = |x: i32, y: i32| {
            let [x, y] = [x, y].map(|v| v.clamp(0, SIDE as i32 - 1) as usize);
            let i = (y * SIDE as usize + x) * 4;
            Vec3::new(view[i] as f32, view[i + 1] as f32, view[i + 2] as f32)
        };
        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let p = (Vec2::new(x as f32, y as f32) + 0.5) / Vec2::new(w as f32, h as f32);
                let p = (area.centre + area.size * (p - 0.5)) * SIDE as f32 - 0.5;
                let (i, t) = (p.floor().as_ivec2(), p - p.floor());
                let line = |y: i32| colour(i.x, y).lerp(colour(i.x + 1, y), t.x);
                let c = line(i.y).lerp(line(i.y + 1), t.y);
                rgb.extend(c.to_array().map(|v| v.round() as u8));
            }
        }
        rgb
    }
}

#[derive(Clone)]
struct Memory {
    me: Print,
    others: Vec<(Print, u32)>,
}

impl Memory {
    /// Positif : c'est plutôt la personne. Négatif : plutôt un de ses voisins.
    fn lean(&self, p: &Print) -> f32 {
        // Tant qu'on connaît peu de monde, on suppose un voisin assez ressemblant.
        let unknown = if self.others.len() < 3 { 0.4 } else { 0.3 };
        let rival = self.others.iter().map(|(o, _)| o.like(p));
        self.me.like(p) - rival.fold(unknown, f32::max)
    }

    fn meet(&mut self, p: Print) {
        let like = |o: &(Print, u32)| o.0.like(&p);
        let close = self
            .others
            .iter_mut()
            .max_by(|a, b| like(a).total_cmp(&like(b)));
        match close {
            Some((o, times)) if o.like(&p) > 0.65 => {
                *times += 1;
                o.learn(&p, (1.0 / *times as f32).max(0.1));
            }
            _ => self.others.push((p, 1)),
        }
        if self.others.len() > 16 {
            // Le moins ressemblant est celui qu'on risque le moins de confondre.
            let like = |o: &(Print, u32)| self.me.like(&o.0);
            let least = (0..self.others.len())
                .min_by(|a, b| like(&self.others[*a]).total_cmp(&like(&self.others[*b])));
            self.others.swap_remove(least.unwrap());
        }
    }
}

#[derive(Clone)]
struct Suspect {
    place: Place,
    seen: u32,
    missed: u32,
    proof: f32,
    expected: bool,
}

#[derive(Clone, Default)]
struct Search {
    steps: u32,
    suspect: Option<Suspect>,
    /// Déjà examinés : à laisser de côté jusqu'à ce pas.
    refused: Vec<(Place, u32)>,
}

#[derive(Clone)]
pub struct Tracker<'a> {
    nets: &'a Nets,
    kind: Option<usize>,
    memory: Option<Memory>,
    first: Input,
    recent: Input,
    place: Place,
    speed: Vec3,
    /// Pas où on l'a bien vu, en tout et d'affilée.
    known: u32,
    sure: u32,
    /// Pas d'affilée sans que le repérage le confirme.
    alone: u32,
    /// Ressemblance moyenne des derniers pas ; négative, on suit sans doute quelqu'un d'autre.
    trust: f32,
    astray: u32,
    search: Option<Search>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seen {
    At(Place),
    Hidden,
    /// Perdu, et les derniers endroits donnés étaient ceux de quelqu'un d'autre.
    Mistaken(u32),
}

/// Ce qu'il y a dans une direction : une personne d'abord, sinon un objet reconnu.
pub fn pick(nets: &Nets, eye: &mut Eye, at: Vec3) -> Option<(usize, Place)> {
    let mut thing = None;
    // D'une vue large à un gros plan : le sujet peut être tout près ou très loin.
    for fov in [100.0, 50.0, 25.0, 12.0] {
        let lens = Lens::new(at, fov);
        let mut under = nets.spot(&eye.look(lens, SCENE), 0.35);
        under.retain(|f| {
            let off = (f.area.centre - 0.5).abs() - f.area.size / 2.0;
            off.max_element() < 0.01 && (f.kind == PERSON || f.score > 0.5)
        });
        let small = |f: &&Found| (f.area.size.element_product() * 1e6) as u32;
        let found = |f: &Found| (f.kind, lens.place(f.area));
        if let Some(f) = under.iter().filter(|f| f.kind == PERSON).min_by_key(small) {
            return Some(found(f));
        }
        thing = thing.or(under.iter().min_by_key(small).map(found));
    }
    thing
}

impl<'a> Tracker<'a> {
    pub fn new(nets: &'a Nets, eye: &mut Eye, kind: Option<usize>, place: Place) -> Tracker<'a> {
        let first = Nets::prepare(&eye.look(Lens::on(place, 2.0), TEMPLATE), TEMPLATE);
        let memory = (kind == Some(PERSON)).then(|| Memory {
            me: nets.print(&eye.portrait(place)),
            others: Vec::new(),
        });
        Tracker {
            nets,
            kind,
            memory,
            recent: first.clone(),
            first,
            place,
            speed: Vec3::ZERO,
            known: 0,
            sure: 0,
            alone: 0,
            trust: 0.1,
            astray: 0,
            search: None,
        }
    }

    pub fn rewind(&mut self, place: Place) {
        (self.place, self.speed) = (place, Vec3::ZERO);
        self.recent = self.first.clone();
        (self.sure, self.alone, self.astray, self.trust) = (0, 0, 0, 0.1);
        self.search = None;
    }

    pub fn step(&mut self, eye: &mut Eye) -> Seen {
        if self.search.is_some() {
            return self.seek(eye);
        }
        let ahead = Place {
            at: (self.place.at + self.speed).normalize(),
            ..self.place
        };
        let (guess, score) = self.follow(eye, ahead);
        let mut all = self.spot(eye, Lens::wide(ahead, 5.0));
        // Le suivi seul doute vite ; pour une personne, l'empreinte dit le reste.
        let least = if self.memory.is_some() { 0.4 } else { 0.3 };
        let mut best: Option<(f32, usize, f32)> = None;
        let mut prints: Vec<Option<Print>> = all.iter().map(|_| None).collect();
        for (i, p) in all.iter().enumerate() {
            let near = p.overlap(ahead);
            if near < 0.1 || p.spread(ahead) > 1.8 {
                continue;
            }
            let agree = p.overlap(guess) * score;
            let (like, lean) = match &self.memory {
                Some(m) => {
                    let print = self.nets.print(&eye.portrait(*p));
                    let lean = m.lean(&print);
                    prints[i] = Some(print);
                    (((lean + 0.1) / 0.3).clamp(0.0, 1.0), lean)
                }
                None => (agree, score - least),
            };
            let total = 0.35 * near + 0.25 * agree + 0.4 * like;
            if total > 0.36 && best.is_none_or(|b| total > b.0) {
                best = Some((total, i, lean));
            }
        }
        let (place, print, lean, spotted) = match best {
            Some((_, i, lean)) => (all.swap_remove(i), prints.swap_remove(i), lean, true),
            None => {
                // Le repérage ne le voit plus : on se fie un moment au suivi seul.
                let print = self
                    .memory
                    .is_some()
                    .then(|| self.nets.print(&eye.portrait(guess)));
                let lean = match (&self.memory, &print) {
                    (Some(m), Some(p)) => m.lean(p),
                    _ => score - least,
                };
                let taken = all.iter().any(|p| p.overlap(guess) > 0.4);
                let line = if self.memory.is_none() {
                    0.0
                } else if self.alone < 8 {
                    -0.05
                } else {
                    0.05
                };
                let tired = self.kind.is_some() && self.alone >= 30;
                if score < least || lean < line || taken || tired || guess.spread(ahead) > 1.5 {
                    return self.lose(0);
                }
                (guess, print, lean, false)
            }
        };
        self.trust += (lean.clamp(-0.2, 0.2) - self.trust) * 0.1;
        self.astray = if lean < 0.0 { self.astray + 1 } else { 0 };
        if self.memory.is_some() && self.trust < -0.04 {
            return self.lose(self.astray);
        }
        self.speed = self.speed * 0.6 + (place.at - self.place.at) * 0.4;
        self.place.at = place.at;
        self.place.size += (place.size - self.place.size) * if spotted { 0.5 } else { 0.1 };
        self.alone = if spotted { 0 } else { self.alone + 1 };
        let apart = all.iter().all(|p| p.overlap(place) < 0.02);
        let clear = match self.memory {
            Some(_) => spotted && apart && lean > 0.0,
            None => score > 0.5,
        };
        self.sure = if clear { self.sure + 1 } else { 0 };
        if self.sure > 2 {
            self.learn(eye, print, &all);
        }
        Seen::At(self.place)
    }

    fn lose(&mut self, mistaken: u32) -> Seen {
        let mut search = Search::default();
        if mistaken > 0 {
            search.refused.push((self.place, 12));
        }
        (self.search, self.sure, self.astray) = (Some(search), 0, 0);
        match mistaken {
            0 => Seen::Hidden,
            n => Seen::Mistaken(n),
        }
    }

    fn learn(&mut self, eye: &mut Eye, print: Option<Print>, others: &[Place]) {
        self.known += 1;
        if self.sure.is_multiple_of(10) {
            let view = eye.look(Lens::on(self.place, 2.0), TEMPLATE);
            self.recent = Nets::prepare(&view, TEMPLATE);
        }
        let (Some(memory), Some(print)) = (&mut self.memory, print) else {
            return;
        };
        memory
            .me
            .learn(&print, (1.0 / (self.known + 1) as f32).max(0.03));
        let every = if self.known < 40 { 3 } else { 12 };
        if !self.known.is_multiple_of(every) {
            return;
        }
        // Un voisin proche, puis quelqu'un ailleurs autour de la caméra.
        let turn = self.known / every;
        let mut met = Vec::new();
        if !others.is_empty() {
            met.push(others[turn as usize % others.len()]);
        }
        let pitch = if turn.is_multiple_of(2) { -14.0 } else { 0.0 };
        let lens = Lens::new(direction([turn as f32 * 45.0, pitch]), 80.0);
        let far = self.spot(eye, lens);
        let far = far.into_iter().filter(|p| p.side() > 0.04);
        met.extend(far.max_by(|a, b| a.side().total_cmp(&b.side())));
        for p in met {
            if p.gap(self.place) > 0.8 * p.side().max(self.place.side()) {
                let print = self.nets.print(&eye.portrait(p));
                self.memory.as_mut().unwrap().meet(print);
            }
        }
    }

    fn follow(&self, eye: &mut Eye, around: Place) -> (Place, f32) {
        let on = Lens::on(around, 4.0);
        let lens = Lens::new(around.at, on.fov.min(150.0));
        let view = Nets::prepare(&eye.look(lens, SEARCH), SEARCH);
        let mut hit = self.nets.follow(&self.recent, &view);
        if hit.1 < 0.5 {
            let old = self.nets.follow(&self.first, &view);
            if old.1 > hit.1 {
                hit = old;
            }
        }
        (lens.place(hit.0), hit.1)
    }

    fn spot(&self, eye: &mut Eye, lens: Lens) -> Vec<Place> {
        let Some(kind) = self.kind else {
            return Vec::new();
        };
        let mut found = self.nets.spot(&eye.look(lens, SCENE), 0.3);
        found.retain(|f| {
            let (low, high) = (
                f.area.centre - f.area.size / 2.0,
                f.area.centre + f.area.size / 2.0,
            );
            f.kind == kind && low.min_element() > 0.005 && high.max_element() < 0.995
        });
        found.iter().map(|f| lens.place(f.area)).collect()
    }

    fn seek(&mut self, eye: &mut Eye) -> Seen {
        let mut search = self.search.take().unwrap_or_default();
        search.steps += 1;
        let n = search.steps;
        if n < 6 {
            self.place.at = (self.place.at + self.speed).normalize();
            self.speed *= 0.6;
        }
        search.refused.retain(|r| r.1 > n);
        let suspect = search.suspect.take();
        let lens = match &suspect {
            Some(s) => Lens::wide(s.place, 5.0),
            None if n < 10 || n.is_multiple_of(2) => {
                Lens::wide(self.place, 5.0 + (n as f32 / 5.0).min(4.0))
            }
            None => {
                let turn = n / 2 % 8;
                let pitch = if turn.is_multiple_of(2) { -20.0 } else { 3.0 };
                let [yaw, _] = angles(self.place.at);
                Lens::new(direction([yaw + (turn as f32 + 0.5) * 45.0, pitch]), 80.0)
            }
        };
        let all = match self.kind {
            Some(_) => self.spot(eye, lens),
            // Chose inconnue : le suivi seul dit où elle pourrait être.
            None => Vec::from([self
                .follow(eye, suspect.as_ref().map_or(self.place, |s| s.place))
                .0]),
        };
        let found = match suspect {
            None => {
                search.suspect = self.suspect(eye, &search, &all);
                None
            }
            Some(mut s) => {
                let same =
                    |p: &&Place| p.gap(s.place) < 0.7 * s.place.side() && p.spread(s.place) < 1.5;
                let close = |p: &&Place| (p.gap(s.place) * 1e6) as u32;
                match all.iter().filter(same).min_by_key(close) {
                    Some(p) => {
                        (s.seen, s.missed, s.place) = (s.seen + 1, 0, *p);
                        s.proof += self.lean(eye, *p);
                    }
                    None => s.missed += 1,
                }
                self.judge(&mut search, s)
            }
        };
        let Some(place) = found else {
            self.search = Some(search);
            return Seen::Hidden;
        };
        (self.place, self.speed, self.alone, self.trust) = (place, Vec3::ZERO, 0, 0.1);
        let view = eye.look(Lens::on(place, 2.0), TEMPLATE);
        self.recent = Nets::prepare(&view, TEMPLATE);
        Seen::At(place)
    }

    fn suspect(&self, eye: &mut Eye, search: &Search, all: &[Place]) -> Option<Suspect> {
        let n = search.steps as f32;
        // Plus le temps passe, plus il a pu s'éloigner et changer de taille.
        let reach = self.place.side() * (1.0 + n * 0.12) + 0.03;
        let near = |p: &Place| p.gap(self.place) < reach;
        let mut best: Option<Suspect> = None;
        for p in all {
            let refused = search
                .refused
                .iter()
                .any(|(r, _)| r.gap(*p) < 0.7 * r.side());
            let grown = p.spread(self.place) > 1.6 + n * 0.03;
            if refused || grown || (n < 15.0 && !near(p)) {
                continue;
            }
            let proof = self.lean(eye, *p);
            if proof > -0.1 && best.as_ref().is_none_or(|b| proof > b.proof) {
                best = Some(Suspect {
                    place: *p,
                    seen: 1,
                    missed: 0,
                    proof,
                    expected: n < 20.0 && near(p) && all.len() == 1,
                });
            }
        }
        best
    }

    fn judge(&self, search: &mut Search, s: Suspect) -> Option<Place> {
        let line = match (s.expected, self.known < 10) {
            (true, _) => 0.0,
            (_, true) => 0.12,
            _ => 0.07,
        };
        let mean = s.proof / s.seen as f32;
        if (s.seen >= 5 && mean > line) || (s.seen >= 3 && mean > line + 0.06) {
            return Some(s.place);
        }
        if s.seen >= 5 || s.missed > 3 || (s.seen >= 2 && mean < line - 0.1) {
            search.refused.push((s.place, search.steps + 12));
        } else {
            search.suspect = Some(s);
        }
        None
    }

    fn lean(&self, eye: &mut Eye, p: Place) -> f32 {
        match &self.memory {
            Some(m) => m.lean(&self.nets.print(&eye.portrait(p))),
            None => {
                let (guess, score) = self.follow(eye, p);
                guess.overlap(p) * score - 0.4
            }
        }
    }
}
