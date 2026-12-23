//! Horizon droit, stabilisation et suivi des virages, à partir de l'orientation de la caméra.
//!
//! Choix et constantes : docs/fonctionnement.md.

use crate::gpmf::RawOrientation;
use glam::{DMat3, DQuat, DVec3, DVec4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::ops::{Add, Mul};

/// Lissage du « bas » : assez long pour ignorer les virages et les bosses.
const DOWN_SIGMA_S: f64 = 5.0;
/// Lissage du cap suivi : enlève les secousses, garde les virages.
const HEADING_SIGMA_S: f64 = 0.6;
/// Recentrage du cap suivi vers l'objectif avant : par seconde, puis plafond en radians/s.
const RECENTRE_RATE: f64 = 0.4;
const RECENTRE_MAX: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    pub horizon: bool,
    pub stabilise: bool,
    pub follow: bool,
}

impl Motion {
    pub const UPRIGHT: Motion = Motion {
        horizon: true,
        stabilise: true,
        follow: false,
    };
}

/// Orientations calculées d'avance, une par image. Toutes vont vers le monde (y = bas).
pub struct Track {
    world_from_cam: Vec<Quat>,
    level_fixed: Vec<Quat>,
    level_raw: Vec<Quat>,
    level_smooth: Vec<Quat>,
    cam_smooth: Vec<Quat>,
}

impl Track {
    /// `None` si les données manquent ou s'arrêtent bien avant la fin du clip.
    pub fn build(raw: &RawOrientation, frames: u32, fps: f64) -> Option<Track> {
        let n = frames as usize;
        let known = raw.cori.len().min(raw.grav.len());
        if known < 2 || known * 10 < n * 9 {
            return None;
        }
        let upto = |i: usize| i.min(known - 1);
        let cam_from_world: Vec<DQuat> = (0..n)
            .map(|i| {
                let [w, x, y, z] = raw.cori[upto(i)];
                Quat::from_xyzw(x, y, z, w).as_dquat().normalize()
            })
            .collect();
        let gravity: Vec<DVec3> = (0..n)
            .map(|i| Vec3::from(raw.grav[upto(i)]).as_dvec3())
            .collect();

        let cam_from_world = remove_gyro_bias(&cam_from_world, &gravity, fps);
        let world_from_cam: Vec<DQuat> = cam_from_world.iter().map(|q| q.conjugate()).collect();

        let pulled: Vec<DVec3> = world_from_cam
            .iter()
            .zip(&gravity)
            .map(|(q, g)| q * g)
            .collect();
        let down: Vec<DVec3> = smooth(&pulled, DOWN_SIGMA_S * fps)
            .iter()
            .map(|d| d.try_normalize().unwrap_or(DVec3::Y))
            .collect();
        let level = transported_level(&down, world_from_cam[0]);
        let heading = heading(&world_from_cam, &down, &level, fps);
        let turned = |h: &[f64]| -> Vec<Quat> {
            level
                .iter()
                .zip(h)
                .map(|(l, &h)| (l * DQuat::from_rotation_y(h)).as_quat())
                .collect()
        };
        Some(Track {
            level_fixed: level.iter().map(|q| q.as_quat()).collect(),
            level_raw: turned(&heading),
            level_smooth: turned(&smooth(&heading, HEADING_SIGMA_S * fps)),
            cam_smooth: smooth_rotations(&world_from_cam, HEADING_SIGMA_S * fps),
            world_from_cam: world_from_cam.iter().map(|q| q.as_quat()).collect(),
        })
    }

    pub fn world_from_cam(&self, frame: u32) -> Quat {
        self.pick(&self.world_from_cam, frame)
    }

    pub fn reference(&self, frame: u32, m: Motion) -> Quat {
        let series = match (m.horizon, m.stabilise, m.follow) {
            (true, true, true) => &self.level_smooth,
            (true, true, false) => &self.level_fixed,
            (true, false, _) => &self.level_raw,
            (false, true, true) => &self.cam_smooth,
            (false, true, false) => return self.world_from_cam[0],
            (false, false, _) => &self.world_from_cam,
        };
        self.pick(series, frame)
    }

    fn pick(&self, series: &[Quat], frame: u32) -> Quat {
        series[(frame as usize).min(series.len() - 1)]
    }
}

/// `CORI` dérive d'environ 0,2°/s, jusqu'à 75° en 8 minutes. Un biais constant du gyroscope
/// l'explique : on cherche celui qui rend la gravité la plus fixe possible dans le monde.
fn remove_gyro_bias(cam_from_world: &[DQuat], gravity: &[DVec3], fps: f64) -> Vec<DQuat> {
    const GRAVITY_NOISE: f64 = 3.0 * std::f64::consts::PI / 180.0;
    /// A priori « presque nul » (rad/s) : l'axe vertical est parfois impossible à mesurer.
    const PRIOR: f64 = 0.12 * std::f64::consts::PI / 180.0;
    const EPS: f64 = 1e-5;

    let steps: Vec<DVec3> = cam_from_world
        .windows(2)
        .map(|w| rotation_vector(w[1] * w[0].conjugate()))
        .collect();
    let integrate = |bias: DVec3| -> Vec<DQuat> {
        let mut q = cam_from_world[0];
        let mut out = vec![q];
        out.extend(steps.iter().map(|s| {
            q = (DQuat::from_scaled_axis(*s - bias / fps) * q).normalize();
            q
        }));
        out
    };
    // Un point toutes les 10 s environ : la gravité instantanée est noyée dans les accélérations.
    let blocks = (gravity.len() as f64 / (10.0 * fps)).round().max(1.0);
    let block = (gravity.len() as f64 / blocks).ceil() as usize;
    let residual = |bias: DVec3| -> Vec<DVec3> {
        let q = integrate(bias);
        let mut r: Vec<DVec3> = q
            .chunks(block)
            .zip(gravity.chunks(block))
            .map(|(q, g)| {
                let sum: DVec3 = q.iter().zip(g).map(|(q, g)| q.conjugate() * g).sum();
                sum.normalize_or_zero()
            })
            .collect();
        let mean = r.iter().sum::<DVec3>() / r.len() as f64;
        r.iter_mut().for_each(|v| *v = (*v - mean) / GRAVITY_NOISE);
        r.push(bias / PRIOR);
        r
    };
    let mut bias = DVec3::ZERO;
    for _ in 0..6 {
        let r = residual(bias);
        let jacobian = DMat3::IDENTITY.to_cols_array_2d().map(|axis| {
            let moved = residual(bias + DVec3::from(axis) * EPS);
            moved
                .iter()
                .zip(&r)
                .map(|(m, r)| (m - r) / EPS)
                .collect::<Vec<_>>()
        });
        let dot = |a: &[DVec3], b: &[DVec3]| a.iter().zip(b).map(|(a, b)| a.dot(*b)).sum::<f64>();
        let normal = DMat3::from_cols_array_2d(&std::array::from_fn(|i| {
            std::array::from_fn(|j| dot(&jacobian[i], &jacobian[j]))
        }));
        let slope = DVec3::from_array(std::array::from_fn(|i| dot(&jacobian[i], &r)));
        bias -= normal.inverse() * slope;
    }
    integrate(bias)
}

/// Repères horizontaux qui suivent les lents changements du bas sans jamais tourner autour de lui.
fn transported_level(down: &[DVec3], first_cam: DQuat) -> Vec<DQuat> {
    let flat = |v: DVec3, d: DVec3| (v - d * v.dot(d)).try_normalize();
    let steep = (first_cam * DVec3::Z).dot(down[0]).abs() > 0.97;
    let start = first_cam * if steep { DVec3::Y } else { DVec3::Z };
    let mut ahead = flat(start, down[0]).unwrap_or_else(|| down[0].any_orthonormal_vector());
    down.iter()
        .map(|&d| {
            ahead = flat(ahead, d).unwrap_or(ahead);
            DQuat::from_mat3(&DMat3::from_cols(d.cross(ahead), d, ahead))
        })
        .collect()
}

/// Cap de la caméra autour de la verticale, en radians et sans saut.
///
/// On intègre la seule rotation autour de la verticale, ce qui marche dans toutes les positions,
/// et on revient doucement vers la direction de l'objectif avant quand elle est assez horizontale.
fn heading(world_from_cam: &[DQuat], down: &[DVec3], level: &[DQuat], fps: f64) -> Vec<f64> {
    let front = |i: usize| {
        let f = level[i].conjugate() * (world_from_cam[i] * DVec3::Z);
        (f.x.atan2(f.z), f.x * f.x + f.z * f.z)
    };
    let mut h = 0.0;
    let mut out = vec![h];
    for i in 1..world_from_cam.len() {
        let step = rotation_vector(world_from_cam[i] * world_from_cam[i - 1].conjugate());
        h += step.dot(down[i]);
        let (target, flatness) = front(i);
        let gap = (target - h + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
            - std::f64::consts::PI;
        h += (gap * RECENTRE_RATE * flatness).clamp(-RECENTRE_MAX, RECENTRE_MAX) / fps;
        out.push(h);
    }
    out
}

fn rotation_vector(q: DQuat) -> DVec3 {
    if q.w < 0.0 { -q } else { q }.to_scaled_axis()
}

fn smooth_rotations(q: &[DQuat], sigma: f64) -> Vec<Quat> {
    // q et -q sont la même rotation : garder le même signe d'une image à l'autre avant de moyenner.
    let mut last = DVec4::from(q[0]);
    let aligned: Vec<DVec4> = q
        .iter()
        .map(|&q| {
            let v = DVec4::from(q);
            last = if v.dot(last) < 0.0 { -v } else { v };
            last
        })
        .collect();
    smooth(&aligned, sigma)
        .iter()
        .map(|v| DQuat::from_vec4(v.normalize_or(DVec4::W)).as_quat())
        .collect()
}

/// Gaussienne centrée ; les bords répètent la première et la dernière valeur.
fn smooth<T>(values: &[T], sigma: f64) -> Vec<T>
where
    T: Copy + Default + Add<Output = T> + Mul<f64, Output = T>,
{
    let radius = (3.0 * sigma).ceil() as isize;
    let mut kernel: Vec<f64> = (-radius..=radius)
        .map(|i| (-0.5 * (i as f64 / sigma).powi(2)).exp())
        .collect();
    let total: f64 = kernel.iter().sum();
    kernel.iter_mut().for_each(|k| *k /= total);
    let last = values.len() as isize - 1;
    (0..=last)
        .map(|i| {
            kernel
                .iter()
                .zip(-radius..)
                .fold(T::default(), |sum, (&k, o)| {
                    sum + values[(i + o).clamp(0, last) as usize] * k
                })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::f64::consts::PI;

    pub const FPS: f64 = 30000.0 / 1001.0;
    const ALL: Motion = Motion {
        horizon: true,
        stabilise: true,
        follow: true,
    };

    fn yaw(deg: f64) -> DQuat {
        DQuat::from_rotation_y(deg.to_radians())
    }
    fn pitch(deg: f64) -> DQuat {
        DQuat::from_rotation_x(deg.to_radians())
    }
    fn roll(deg: f64) -> DQuat {
        DQuat::from_rotation_z(deg.to_radians())
    }

    /// Enregistre une caméra fictive : `f(t)` donne monde <- caméra, le bas du monde est +y.
    /// `bias` (degrés/s) imite la dérive du gyroscope.
    fn record(seconds: f64, bias: DVec3, f: impl Fn(f64) -> DQuat) -> (RawOrientation, u32) {
        let n = (seconds * FPS) as u32;
        let mut raw = RawOrientation::default();
        let mut drifted = DQuat::IDENTITY;
        for i in 0..n {
            let cam = |i: u32| f(i as f64 / FPS).conjugate();
            if i == 0 {
                drifted = cam(0);
            } else {
                let step = cam(i) * cam(i - 1).conjugate();
                let b = DQuat::from_scaled_axis(bias * (PI / 180.0 / FPS));
                drifted = (b * step * drifted).normalize();
            }
            let (q, g) = (drifted.as_quat(), (cam(i) * DVec3::Y).as_vec3());
            raw.cori.push([q.w, q.x, q.y, q.z]);
            raw.grav.push(g.to_array());
        }
        (raw, n)
    }

    /// Comme la caméra : l'orientation est comptée à partir de la première image.
    pub fn track_from_first(seconds: f64, f: impl Fn(f64) -> DQuat) -> (Track, u32) {
        let (mut raw, n) = record(seconds, DVec3::ZERO, f);
        let read = |[w, x, y, z]: [f32; 4]| Quat::from_xyzw(x, y, z, w);
        let first = read(raw.cori[0]);
        for c in &mut raw.cori {
            let q = read(*c) * first.conjugate();
            *c = [q.w, q.x, q.y, q.z];
        }
        (Track::build(&raw, n, FPS).unwrap(), n)
    }
    pub fn track(seconds: f64, f: impl Fn(f64) -> DQuat) -> (Track, u32) {
        let (raw, n) = record(seconds, DVec3::ZERO, f);
        (Track::build(&raw, n, FPS).unwrap(), n)
    }

    fn at(seconds: f64) -> u32 {
        (seconds * FPS) as u32
    }
    fn ahead(q: Quat) -> Vec3 {
        q * Vec3::Z
    }
    fn down(q: Quat) -> Vec3 {
        q * Vec3::Y
    }
    fn deg(a: Vec3, b: Vec3) -> f32 {
        a.angle_between(b).to_degrees()
    }

    #[test]
    fn shake_is_removed() {
        let shake = |t: f64| 2.0 * (2.0 * PI * 5.0 * t).sin();
        let (t, _) = track(6.0, |t| yaw(shake(t)) * pitch(shake(t + 0.05)));
        for m in [
            ALL,
            Motion::UPRIGHT,
            Motion {
                horizon: false,
                ..ALL
            },
        ] {
            let centre = ahead(t.reference(at(3.0), m));
            for i in at(1.0)..at(5.0) {
                let d = deg(centre, ahead(t.reference(i, m)));
                assert!(d < 0.2, "{m:?} : {d}° à l'image {i}");
            }
        }
    }

    pub fn turn(t: f64) -> DQuat {
        yaw(90.0 * ((t - 2.0) / 3.0).clamp(0.0, 1.0))
    }

    #[test]
    fn turn_is_followed() {
        let (t, _) = track(8.0, turn);
        for s in [0.5, 6.0, 7.5] {
            let d = deg(
                ahead(t.reference(at(s), ALL)),
                ahead(t.world_from_cam(at(s))),
            );
            assert!(d < 5.0, "écart de {d}° à {s} s");
        }
    }

    #[test]
    fn fixed_direction_ignores_turn() {
        let (t, n) = track(8.0, turn);
        let start = ahead(t.reference(0, Motion::UPRIGHT));
        assert!((0..n).all(|i| deg(start, ahead(t.reference(i, Motion::UPRIGHT))) < 0.5));
    }

    #[test]
    fn upside_down_camera_is_levelled() {
        let (t, n) = track(10.0, |t| {
            yaw(20.0 * t) * pitch(10.0) * roll(175.0 + 5.0 * t.sin())
        });
        for i in (0..n).step_by(10) {
            for m in [
                ALL,
                Motion::UPRIGHT,
                Motion {
                    stabilise: false,
                    ..ALL
                },
            ] {
                let d = deg(down(t.reference(i, m)), Vec3::Y);
                assert!(d < 1.0, "{m:?} : horizon penché de {d}° à l'image {i}");
            }
        }
    }

    #[test]
    fn lens_to_the_sky_does_not_flip() {
        let (t, n) = track(12.0, |t| pitch(180.0 * ((t - 2.0) / 3.0).clamp(0.0, 1.0)));
        for i in 1..n {
            let (a, b) = (t.reference(i - 1, ALL), t.reference(i, ALL));
            let d = a.angle_between(b).to_degrees();
            assert!(d < 2.0, "saut de {d}° à l'image {i}");
        }
    }

    #[test]
    fn follow_comes_back_to_the_front_lens() {
        let (t, _) = track(25.0, |t| pitch(180.0 * ((t - 2.0) / 3.0).clamp(0.0, 1.0)));
        let d = deg(
            ahead(t.reference(at(20.0), ALL)),
            ahead(t.world_from_cam(at(20.0))),
        );
        assert!(d < 10.0, "encore {d}° d'écart 15 s après");
    }

    #[test]
    fn gyro_drift_is_corrected() {
        let bias = DVec3::new(0.1, -0.05, 0.2);
        let motion = |t: f64| {
            yaw(120.0 * (t / 9.0).sin())
                * pitch(35.0 * (t / 5.0).sin())
                * roll(40.0 * (t / 7.0).cos())
        };
        let (raw, n) = record(300.0, bias, motion);
        let t = Track::build(&raw, n, FPS).unwrap();
        for i in (0..n).step_by(100) {
            let g = Vec3::from(raw.grav[i as usize]);
            let seen = t.world_from_cam(i).conjugate() * down(t.reference(i, ALL));
            assert!(deg(seen, g) < 1.0, "{}° à l'image {i}", deg(seen, g));
        }
        // La direction fixe ne doit pas tourner avec le temps (0,2°/s donneraient 60°).
        let aim = |s: f64| {
            let i = at(s);
            let true_world_from_cam = motion(i as f64 / FPS).as_quat();
            true_world_from_cam
                * t.world_from_cam(i).conjugate()
                * ahead(t.reference(i, Motion::UPRIGHT))
        };
        assert!(
            deg(aim(1.0), aim(299.0)) < 5.0,
            "{}°",
            deg(aim(1.0), aim(299.0))
        );
    }

    #[test]
    fn without_horizon_the_tilt_is_kept() {
        let (t, _) = track(6.0, |_| roll(30.0) * pitch(15.0));
        let off = Motion {
            horizon: false,
            ..ALL
        };
        assert!(
            t.reference(at(3.0), off)
                .angle_between(t.world_from_cam(at(3.0)))
                < 0.01
        );
    }

    #[test]
    fn everything_off_is_the_raw_camera() {
        let (t, n) = track(4.0, |t| yaw(50.0 * t) * roll(20.0 * t));
        let off = Motion {
            horizon: false,
            stabilise: false,
            follow: false,
        };
        assert!((0..n).all(|i| t.reference(i, off) == t.world_from_cam(i)));
    }

    #[test]
    fn frame_is_clamped_to_the_last_one() {
        let (t, n) = track(2.0, turn);
        assert_eq!(t.world_from_cam(n + 1000), t.world_from_cam(n - 1));
        assert_eq!(t.reference(n + 1000, ALL), t.reference(n - 1, ALL));
    }

    #[test]
    fn missing_or_short_data_returns_none() {
        assert!(Track::build(&RawOrientation::default(), 100, FPS).is_none());
        let (raw, n) = record(2.0, DVec3::ZERO, turn);
        assert!(Track::build(&raw, n * 3, FPS).is_none());
        assert!(
            Track::build(&raw, n + 1, FPS).is_some(),
            "une image de plus est toléré"
        );
        let no_gravity = RawOrientation {
            grav: vec![],
            ..raw
        };
        assert!(Track::build(&no_gravity, n, FPS).is_none());
    }
}
