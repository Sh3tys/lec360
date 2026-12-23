//! Raccord des deux objectifs, pour l'effet poisson.
//!
//! Ce qui touche presque la caméra n'est pas vu au même endroit par les deux objectifs : une main
//! est coupée ou doublée à leur jonction. On cherche, tout autour, de combien faire glisser les
//! deux images l'une vers l'autre pour que les contours se rejoignent. La différence de couleur qui
//! reste est à fondre de chaque côté.

/// Colonnes lues tout autour de la jonction.
pub const COLUMNS: usize = 1344;
/// Lignes lues dans chaque objectif, de part et d'autre de la jonction.
pub const ROWS: usize = 6;

/// Plus grand glissement, en colonnes, pair : près de 11°, assez pour la main qui tient la caméra.
const REACH: usize = 40;
const CHOICES: usize = 2 * REACH + 1;
/// Prix d'une colonne de glissement, et d'un changement d'une colonne à la suivante.
const SLIDE: f32 = 0.0012;
const BEND: f32 = 0.05;
/// Prix à payer pour s'écarter du glissement d'avant, par colonne, jusqu'à 8.
const CHANGE: f32 = 0.004;
/// Désaccord à partir duquel deux couleurs n'ont plus rien à voir.
const UNLIKE: f32 = 0.6;
/// Une main garde sa teinte à l'ombre comme au soleil : la teinte compte plus que la lumière.
const LIGHT: f32 = 0.6;
const TINT: f32 = 1.6;
/// Part de la nouvelle image dans les désaccords retenus, et du chemin restant fait à chaque image.
const NEWS: f32 = 0.3;
const PACE: f32 = 0.35;
/// Écart entre deux images qui se suivent encore : la lecture peut en perdre quelques-unes.
const NEXT: u32 = 4;

#[derive(Default)]
pub struct Weld {
    frame: u32,
    /// Désaccord des deux objectifs pour chaque colonne et chaque glissement.
    costs: Vec<[f32; CHOICES]>,
    /// Glissement choisi pour chaque colonne, puis celui qui est montré, en colonnes.
    path: Vec<usize>,
    slide: Vec<f32>,
}

impl Weld {
    /// `strip` : RVBA, les lignes de l'objectif avant puis celles de l'arrière. Donne pour chaque
    /// colonne l'écart de couleur qui reste, avant moins arrière, et le glissement en tours.
    pub fn join(&mut self, strip: &[u8], frame: u32) -> Vec<[f32; 4]> {
        let colour = |front: bool, row: usize, x: usize| {
            let row = if front { row } else { row + ROWS };
            let i = (row * COLUMNS + x % COLUMNS) * 4;
            [strip[i], strip[i + 1], strip[i + 2]].map(|v| v as f32 / 255.0)
        };
        let news = costs(colour);
        let follows = !self.costs.is_empty() && frame.abs_diff(self.frame) <= NEXT;
        self.frame = frame;
        if follows {
            for (old, new) in self.costs.iter_mut().zip(news) {
                for (old, new) in old.iter_mut().zip(new) {
                    *old += (new - *old) * NEWS;
                }
            }
            self.path = best_path(&self.costs, Some(&self.path));
            for (shown, goal) in self.slide.iter_mut().zip(smooth(&self.path)) {
                *shown += (goal - *shown) * PACE;
            }
        } else {
            self.costs = news;
            self.path = best_path(&self.costs, None);
            self.slide = smooth(&self.path);
        }

        // Les deux lignes les plus proches de la jonction, lues là où elles se rejoignent.
        let near = |front: bool, x: f32| {
            let x = x + COLUMNS as f32;
            let (i, t) = (x as usize, x.fract());
            let mean = |x| {
                let [a, b] = [ROWS / 2 - 1, ROWS / 2].map(|row| colour(front, row, x));
                std::array::from_fn::<_, 3, _>(|k| (a[k] + b[k]) / 2.0)
            };
            let (a, b) = (mean(i), mean(i + 1));
            std::array::from_fn::<_, 3, _>(|k| a[k] + (b[k] - a[k]) * t)
        };
        let join = |(x, slide): (usize, &f32)| {
            let front = near(true, x as f32 + slide / 2.0);
            let back = near(false, x as f32 - slide / 2.0);
            let [r, g, b] = std::array::from_fn(|k| front[k] - back[k]);
            [r, g, b, slide / COLUMNS as f32]
        };
        self.slide.iter().enumerate().map(join).collect()
    }
}

/// Pour chaque colonne `x` et chaque glissement `s` : à quel point l'avant en `x + s/2` ne
/// ressemble pas à l'arrière en `x - s/2`.
fn costs(colour: impl Fn(bool, usize, usize) -> [f32; 3]) -> Vec<[f32; CHOICES]> {
    // Une marge de chaque côté, qui reprend l'autre bout : la jonction est un anneau.
    const MARGIN: usize = REACH / 2 + 2;
    const WIDE: usize = COLUMNS + 2 * MARGIN;
    let read = |front: bool, row: usize| {
        let mut looks = [(); 3].map(|()| vec![0.0f32; WIDE]);
        for i in 0..WIDE {
            let [r, g, b] = colour(front, row, i + COLUMNS - MARGIN);
            let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            looks[0][i] = LIGHT * light;
            looks[1][i] = TINT * (r - light);
            looks[2][i] = TINT * (b - light);
        }
        looks
    };
    let rows: [_; ROWS] = std::array::from_fn(|row| [read(true, row), read(false, row)]);

    let mut all = vec![[0.0; CHOICES]; COLUMNS];
    let mut sums = vec![0.0f32; COLUMNS + 4];
    for choice in 0..CHOICES {
        sums.fill(0.0);
        let (ahead, behind) = (choice.div_ceil(2), REACH - choice / 2);
        for [front, back] in &rows {
            let f = |k: usize| &front[k][ahead..][..COLUMNS + 4];
            let b = |k: usize| &back[k][behind..][..COLUMNS + 4];
            let (f0, f1, f2, b0, b1, b2) = (f(0), f(1), f(2), b(0), b(1), b(2));
            for (i, sum) in sums.iter_mut().enumerate() {
                let gap = (f0[i] - b0[i]).abs() + (f1[i] - b1[i]).abs() + (f2[i] - b2[i]).abs();
                *sum += gap.min(UNLIKE);
            }
        }
        let price = SLIDE * choice.abs_diff(REACH) as f32;
        for (cost, near) in all.iter_mut().zip(sums.windows(5)) {
            cost[choice] = near.iter().sum::<f32>() / (5 * ROWS) as f32 + price;
        }
    }
    all
}

fn best_path(costs: &[[f32; CHOICES]], before: Option<&[usize]>) -> Vec<usize> {
    // Un tour et quart : le tour gardé ne se ressent ni du départ ni de l'arrivée.
    let mut totals = [0.0f32; CHOICES];
    let mut origins = vec![[0u8; CHOICES]; COLUMNS * 5 / 4];
    for (i, origins) in origins.iter_mut().enumerate() {
        let x = i % COLUMNS;
        let mut next = [0.0; CHOICES];
        for choice in 0..CHOICES {
            let (mut total, mut origin) = (totals[choice], choice);
            for near in [choice.wrapping_sub(1), choice + 1] {
                if near < CHOICES && totals[near] + BEND < total {
                    (total, origin) = (totals[near] + BEND, near);
                }
            }
            let change = before.map_or(0, |path| path[x].abs_diff(choice).min(8));
            next[choice] = total + costs[x][choice] + CHANGE * change as f32;
            origins[choice] = origin as u8;
        }
        totals = next;
    }
    let mut choice = (0..CHOICES)
        .min_by(|a, b| totals[*a].total_cmp(&totals[*b]))
        .unwrap();
    let mut path = vec![0; COLUMNS];
    for (i, origins) in origins.iter().enumerate().rev() {
        if (COLUMNS / 8..COLUMNS * 9 / 8).contains(&i) {
            path[i % COLUMNS] = choice;
        }
        choice = origins[choice] as usize;
    }
    path
}

/// En colonnes, sans marche d'escalier. À peine : un contour resterait décalé.
fn smooth(path: &[usize]) -> Vec<f32> {
    let weights =
        [-4i32, -3, -2, -1, 0, 1, 2, 3, 4].map(|d| (-0.5 * (d as f32 / 1.5).powi(2)).exp());
    let total: f32 = weights.iter().sum();
    let mean = |x: usize| {
        let near = weights.iter().enumerate().map(|(i, weight)| {
            let choice = path[(x + COLUMNS + i - 4) % COLUMNS];
            weight * (choice as f32 - REACH as f32)
        });
        near.sum::<f32>() / total
    };
    (0..COLUMNS).map(mean).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKIN: [f32; 3] = [0.8, 0.6, 0.45];

    fn strip(colour: impl Fn(usize, bool) -> [f32; 3]) -> Vec<u8> {
        let lines = (0..2 * ROWS).flat_map(|row| (0..COLUMNS).map(move |x| (x, row < ROWS)));
        lines
            .flat_map(|(x, front)| {
                let [r, g, b] = colour(x, front).map(|v| (v * 255.0).round() as u8);
                [r, g, b, 255]
            })
            .collect()
    }

    fn snow(x: usize) -> [f32; 3] {
        let grain = (x * 7919 % 101) as f32 / 101.0 * 0.15;
        [0.65 + grain, 0.7 + grain, 0.8 + grain]
    }

    fn hand(front: usize, back: usize) -> Vec<u8> {
        strip(|x, is_front| {
            let start = if is_front { front } else { back };
            match (x + COLUMNS - start) % COLUMNS < 70 {
                true => SKIN,
                false => snow(x),
            }
        })
    }

    fn slide(joined: &[[f32; 4]], x: usize) -> f32 {
        joined[x % COLUMNS][3] * COLUMNS as f32
    }

    #[test]
    fn nothing_moves_when_both_lenses_agree() {
        let joined = Weld::default().join(&strip(|x, _| snow(x)), 0);
        assert_eq!(joined.len(), COLUMNS);
        assert!(joined.iter().flatten().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn an_empty_sky_does_not_move() {
        let joined = Weld::default().join(&strip(|_, _| [0.2, 0.4, 0.8]), 0);
        assert!((0..COLUMNS).all(|x| slide(&joined, x).abs() < 1e-3));
    }

    #[test]
    fn the_outlines_of_a_near_object_meet() {
        let joined = Weld::default().join(&hand(400, 380), 0);
        for x in [390, 460] {
            let s = slide(&joined, x);
            assert!((s - 20.0).abs() < 2.0, "{s} colonnes en {x}");
        }
        for x in (0..300).chain(560..COLUMNS) {
            assert!(slide(&joined, x).abs() < 0.1, "la neige ne bouge pas : {x}");
        }
        let joined = Weld::default().join(&hand(380, 400), 0);
        assert!((slide(&joined, 390) + 20.0).abs() < 2.0);
    }

    #[test]
    fn the_seam_is_a_ring() {
        for start in [COLUMNS - 35, 0, 133, 160, 172] {
            let joined = Weld::default().join(&hand(start + 20, start), 0);
            for x in 0..COLUMNS {
                let step = slide(&joined, x + 1) - slide(&joined, x);
                assert!(step.abs() < 1.1, "marche de {step} colonnes en {x}");
            }
            for x in [start + 10, start + 80] {
                let s = slide(&joined, x);
                assert!((s - 20.0).abs() < 2.0, "{s} colonnes en {x}");
            }
        }
    }

    #[test]
    fn a_shade_is_blended_not_moved() {
        let joined = Weld::default().join(
            &strip(|x, front| {
                let light = if front { 1.0 } else { 0.7 };
                if (400..470).contains(&x) {
                    SKIN
                } else {
                    snow(x)
                }
                .map(|v| v * light)
            }),
            0,
        );
        assert!((0..COLUMNS).all(|x| slide(&joined, x).abs() < 1.0));
        for k in 0..3 {
            let gap = joined[435][k];
            assert!((gap - 0.3 * SKIN[k]).abs() < 0.01, "{gap}");
        }
    }

    #[test]
    fn a_new_object_slides_in_gently() {
        let mut weld = Weld::default();
        for frame in 0..10 {
            weld.join(&strip(|x, _| snow(x)), frame);
        }
        let mut before = 0.0;
        for frame in 10..60 {
            let s = slide(&weld.join(&hand(400, 380), frame), 390);
            assert!(
                (-0.1..8.0).contains(&(s - before)),
                "de {before} à {s} colonnes d'un coup, image {frame}"
            );
            before = s;
        }
        assert!((before - 20.0).abs() < 2.0, "{before}");
    }

    #[test]
    fn a_hesitation_is_not_seen() {
        let mut weld = Weld::default();
        let slides: Vec<f32> = (0..40)
            .map(|frame| {
                let shift = if frame % 2 == 0 { 20 } else { 26 };
                slide(&weld.join(&hand(400, 400 - shift), frame), 390)
            })
            .collect();
        for pair in slides[10..].windows(2) {
            assert!((pair[1] - pair[0]).abs() < 0.5, "{pair:?}");
        }
    }

    #[test]
    fn a_jump_in_the_clip_starts_afresh() {
        let mut weld = Weld::default();
        for frame in 0..20 {
            weld.join(&hand(400, 380), frame);
        }
        let joined = weld.join(&strip(|x, _| snow(x)), 500);
        assert!((0..COLUMNS).all(|x| slide(&joined, x).abs() < 0.1));
        let joined = weld.join(&hand(400, 380), 900);
        assert!((slide(&joined, 390) - 20.0).abs() < 2.0);
    }
}
