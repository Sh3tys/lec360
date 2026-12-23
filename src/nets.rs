//! Trois petits réseaux de neurones, embarqués dans le programme et calculés sur le processeur :
//! repérer les personnes et les objets, en suivre un, et reconnaître une personne parmi d'autres.

use glam::Vec2;
use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::{NdTensor, Tensor, prelude::*};
use std::sync::Arc;

/// Côté des vues carrées attendues par chaque réseau, en pixels.
pub const SCENE: u32 = 416;
pub const SEARCH: u32 = 256;
pub const TEMPLATE: u32 = 128;
pub const PORTRAIT: (u32, u32) = (128, 256);

/// Numéro donné aux personnes par le réseau de repérage, parmi 80 sortes d'objets.
pub const PERSON: usize = 0;

/// Boîte dans une vue, dont les côtés vont de 0 à 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub centre: Vec2,
    pub size: Vec2,
}

impl Area {
    pub fn overlap(self, o: Area) -> f32 {
        let low = (self.centre - self.size / 2.0).max(o.centre - o.size / 2.0);
        let high = (self.centre + self.size / 2.0).min(o.centre + o.size / 2.0);
        let common = (high - low).max(Vec2::ZERO).element_product();
        common / (self.size.element_product() + o.size.element_product() - common).max(1e-9)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub kind: usize,
    pub score: f32,
    pub area: Area,
}

#[derive(Clone)]
pub struct Input(NdTensor<f32, 4>);

#[derive(Clone, Debug)]
pub struct Print(pub Vec<f32>);

impl Print {
    /// 1 : identiques. La même personne donne en général plus de 0,5, une autre moins.
    pub fn like(&self, o: &Print) -> f32 {
        self.0.iter().zip(&o.0).map(|(a, b)| a * b).sum()
    }

    pub fn learn(&mut self, new: &Print, share: f32) {
        for (a, b) in self.0.iter_mut().zip(&new.0) {
            *a += (b - *a) * share;
        }
        self.scale();
    }

    fn scale(&mut self) {
        let long = self.0.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
        self.0.iter_mut().for_each(|x| *x /= long);
    }
}

pub struct Nets {
    spot: Model,
    follow: Model,
    print: Model,
    threads: Arc<ThreadPool>,
}

impl Nets {
    pub fn load() -> Result<Nets, String> {
        let load = |bytes| Model::load_static_slice(bytes).map_err(|e| e.to_string());
        Ok(Nets {
            spot: load(include_bytes!("../models/reperage.onnx"))?,
            follow: load(include_bytes!("../models/suivi.onnx"))?,
            print: load(include_bytes!("../models/empreinte.onnx"))?,
            // Au-delà de quatre fils, ces petits réseaux ne vont pas plus vite.
            threads: Arc::new(ThreadPool::with_num_threads(4)),
        })
    }

    fn run(&self, model: &Model, inputs: &[(&str, &Input)], outputs: &[&str]) -> Vec<Vec<f32>> {
        let id = |name: &&str| model.node_id(name).expect("nom connu du réseau");
        let inputs = inputs.iter().map(|(name, i)| (id(name), i.0.view().into()));
        let outputs: Vec<_> = outputs.iter().map(id).collect();
        let options = RunOptions::default().with_thread_pool(Some(self.threads.clone()));
        let results = model.run(inputs.collect(), &outputs, Some(options));
        // Les réseaux et leurs tailles d'entrée sont figés : un essai suffit à les vérifier.
        results
            .expect("réseau embarqué")
            .into_iter()
            .map(|v| Tensor::<f32>::try_from(v).expect("nombres").to_vec())
            .collect()
    }

    /// Personnes et objets d'une vue RGBA de côté `SCENE`, du plus sûr au moins sûr.
    pub fn spot(&self, rgba: &[u8], least: f32) -> Vec<Found> {
        let view = input(rgba, SCENE, [2, 1, 0], [0.0; 3], [1.0; 3]);
        let out = self
            .run(&self.spot, &[("images", &view)], &["output"])
            .remove(0);
        // Une réponse par case de trois grilles : centre, taille, présence, puis les 80 sortes.
        let cells = [8, 16, 32].into_iter().flat_map(|step| {
            let n = SCENE / step;
            (0..n * n).map(move |i| {
                (
                    step as f32 / SCENE as f32,
                    Vec2::new((i % n) as f32, (i / n) as f32),
                )
            })
        });
        let mut found: Vec<Found> = Vec::new();
        for ((step, corner), v) in cells.zip(out.as_chunks::<85>().0) {
            if v[4] < least {
                continue;
            }
            let (kind, best) = v[5..]
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap();
            if v[4] * best >= least {
                found.push(Found {
                    kind,
                    score: v[4] * best,
                    area: Area {
                        centre: (Vec2::new(v[0], v[1]) + corner) * step,
                        size: Vec2::new(v[2].exp(), v[3].exp()) * step,
                    },
                });
            }
        }
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut kept: Vec<Found> = Vec::new();
        for f in found {
            if kept
                .iter()
                .all(|k| k.kind != f.kind || k.area.overlap(f.area) < 0.6)
            {
                kept.push(f);
            }
        }
        kept
    }

    /// Prépare le modèle à suivre (vue de côté `TEMPLATE`) ou l'endroit où chercher (`SEARCH`).
    pub fn prepare(rgba: &[u8], side: u32) -> Input {
        input(
            rgba,
            side,
            [0, 1, 2],
            [123.675, 116.28, 103.53],
            [58.395, 57.12, 57.375],
        )
    }

    pub fn follow(&self, template: &Input, search: &Input) -> (Area, f32) {
        let inputs = [("template", template), ("search", search)];
        let out = self.run(&self.follow, &inputs, &["output1", "output2", "output3"]);
        let [score, size, shift] = &out[..] else {
            unreachable!()
        };
        // Près du centre de préférence : l'objet n'a pas pu aller loin.
        let bell = |i: usize| 0.5 - 0.5 * (std::f32::consts::TAU * (i + 1) as f32 / 17.0).cos();
        let trust = |i: usize| score[i] * bell(i % 16) * bell(i / 16);
        let blend = |i: usize| score[i] + trust(i);
        let best = (0..256)
            .max_by(|a, b| blend(*a).total_cmp(&blend(*b)))
            .unwrap();
        let cell = Vec2::new((best % 16) as f32, (best / 16) as f32);
        let pair = |v: &[f32]| Vec2::new(v[best], v[256 + best]);
        let area = Area {
            centre: (cell + pair(shift)) / 16.0,
            size: pair(size),
        };
        (area, trust(best))
    }

    /// Empreinte d'une personne dont le portrait RVB occupe toute l'image `PORTRAIT`.
    pub fn print(&self, rgb: &[u8]) -> Print {
        let (w, h) = PORTRAIT;
        let planes = [2, 1, 0]
            .into_iter()
            .flat_map(|c| rgb.iter().skip(c).step_by(3));
        let planes: Vec<f32> = planes.map(|v| *v as f32).collect();
        let view = Input(NdTensor::from_data([1, 3, h as usize, w as usize], planes));
        let mut print = Print(
            self.run(&self.print, &[("image", &view)], &["empreinte"])
                .remove(0),
        );
        print.scale();
        print
    }
}

/// Vue RGBA carrée, en trois plans de nombres dans l'ordre `order`.
fn input(rgba: &[u8], side: u32, order: [usize; 3], mean: [f32; 3], spread: [f32; 3]) -> Input {
    let planes = order.into_iter().enumerate().flat_map(|(k, c)| {
        let pixels = rgba.iter().skip(c).step_by(4);
        pixels.map(move |v| (*v as f32 - mean[k]) / spread[k])
    });
    let side = side as usize;
    Input(NdTensor::from_data(
        [1, 3, side, side],
        planes.collect::<Vec<_>>(),
    ))
}
