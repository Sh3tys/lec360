mod common;

use common::*;
use glam::{EulerRot, Quat, Vec2, Vec3};
use glow::HasContext;
use lec360::framing::{Aspect, View};
use lec360::gl_offscreen::Offscreen;
use lec360::layout::Mode;
use lec360::photo::{self, Format, Size};
use lec360::render::{Renderer, Source, Target};

struct Bench {
    renderer: Renderer,
    /// Garde en vie la texture que `renderer` affiche.
    _image: Option<Target>,
    off: Offscreen,
}

impl Bench {
    fn new() -> Bench {
        let off = Offscreen::new().unwrap();
        let renderer = Renderer::new(off.gl().clone(), Mode::Max5k6.layout()).unwrap();
        Bench {
            renderer,
            _image: None,
            off,
        }
    }

    fn rgba(image: Vec<u8>) -> Bench {
        let mut b = Bench::new();
        let mut image = image;
        image.resize(W * (H + 16) * 4, 255);
        // Même genre de texture que celle où le lecteur vidéo dessine.
        let size = (W as u32, H as u32 + 16);
        let gl = b.off.gl().clone();
        let target = Target::new(gl.clone(), size).unwrap();
        unsafe {
            gl.bind_texture(glow::TEXTURE_2D, Some(target.texture));
            gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                size.0 as i32,
                size.1 as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&image)),
            );
        }
        let (texture, height) = (target.texture, size.1);
        b.renderer.upload(Source::Rgba { texture, height }, 0);
        b._image = Some(target);
        b
    }

    fn view(&self, yaw: f32, pitch: f32, roll: f32, fov: f32, size: (u32, u32)) -> Vec<u8> {
        self.draw(&view(yaw, pitch, roll, fov, 0.0), size)
    }

    fn draw(&self, view: &View, size: (u32, u32)) -> Vec<u8> {
        let target = Target::new(self.off.gl().clone(), size).unwrap();
        target.bind();
        self.renderer.draw(view, size, false);
        target.read_rgba()
    }
}

fn rotation(yaw: f32, pitch: f32, roll: f32) -> Quat {
    let r = f32::to_radians;
    Quat::from_euler(EulerRot::YXZ, r(yaw), r(pitch), r(roll))
}

/// Sans carte graphique, macOS arrondit autrement son tout premier dessin : un niveau, par endroits.
fn assert_same(a: &[u8], b: &[u8]) {
    let (mean, max) = difference(a, b);
    assert!(mean < 1e-4 && max <= 1, "moyenne {mean}, max {max}");
}

fn view(yaw: f32, pitch: f32, roll: f32, fov: f32, fish: f32) -> View {
    View {
        cam_from_view: rotation(yaw, pitch, roll),
        fov,
        fish,
    }
}

fn pixel(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2]]
}

const FLAT: (u32, u32) = (960, 540);
const ANGLES: [(f32, f32, f32); 8] = [
    (0.0, 0.0, 0.0),
    (90.0, 0.0, 0.0),
    (180.0, 0.0, 0.0),
    (-90.0, 0.0, 0.0),
    (0.0, 90.0, 0.0),
    (0.0, -90.0, 0.0),
    (35.0, -20.0, 15.0),
    (-130.0, 40.0, -60.0),
];

fn expected_flat(yaw: f32, pitch: f32, roll: f32, fov: f32, (w, h): (u32, u32)) -> Vec<u8> {
    let t = (fov / 2.0).to_radians().tan() / (w.max(h) as f32 / 2.0);
    let q = rotation(yaw, pitch, roll);
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let p = Vec3::new(
                (x as f32 + 0.5 - w as f32 / 2.0) * t,
                (y as f32 + 0.5 - h as f32 / 2.0) * t,
                1.0,
            );
            let c = pattern((q * p).normalize());
            out.extend(c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8));
            out.push(255);
        }
    }
    out
}

#[test]
fn flat_views_match_the_scene_in_every_direction() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    for (yaw, pitch, roll) in ANGLES {
        let got = b.view(yaw, pitch, roll, 90.0, FLAT);
        let (mean, max) = difference(&got, &expected_flat(yaw, pitch, roll, 90.0, FLAT));
        assert!(
            mean < 0.6 && max <= 4,
            "{yaw}/{pitch}/{roll} : moyenne {mean}, max {max}"
        );
    }
}

#[test]
fn portrait_views_use_the_long_side_for_the_field_of_view() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    let size = (540, 960);
    let (mean, _) = difference(
        &b.view(20.0, 5.0, 0.0, 80.0, size),
        &expected_flat(20.0, 5.0, 0.0, 80.0, size),
    );
    assert!(mean < 0.6, "{mean}");
}

/// Contrôle indépendant de nos conventions : le filtre v360 de ffmpeg, avec les demi-faces
/// découpées et recollées comme il les attend.
#[test]
fn flat_view_matches_ffmpeg_v360() {
    let image = paint(|d, _| pattern(d));
    let dir = fresh_dir("v360");
    let raw = dir.join("eac.rgba");
    std::fs::write(&raw, &image).unwrap();
    let b = Bench::rgba(image);
    let row = |y: u32, n: &str| {
        let part = |x: u32, w: u32, name: &str| {
            format!(
                "[{n}{name}]crop={w}:1344:{x}:{y},scale={}:1344[{n}{name}o]",
                w.max(672)
            )
        };
        format!(
            "[s{n}]split=5[{n}a][{n}b][{n}c][{n}d][{n}e];{};{};{};{};{};[{n}ao][{n}bo][{n}co][{n}do][{n}eo]hstack=5[r{n}]",
            part(0, 656, "a"),
            part(720, 656, "b"),
            part(1376, 1344, "c"),
            part(2720, 656, "d"),
            part(3440, 656, "e"),
        )
    };
    for (yaw, pitch, roll) in &ANGLES[..7] {
        let out = dir.join("vue.rgba");
        let graph = format!(
            "split[s0][s1];{};{};[r0][r1]vstack,v360=eac:flat:w=960:h=540:h_fov=90:v_fov=58.7155:yaw={yaw}:pitch={pitch}:roll={roll}",
            row(0, "0"),
            row(1344, "1"),
        );
        ffmpeg(&[
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            "4096x2688",
            "-i",
            raw.to_str().unwrap(),
            "-filter_complex",
            &graph,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            out.to_str().unwrap(),
        ]);
        let s = ssim(
            &b.view(*yaw, *pitch, *roll, 90.0, FLAT),
            &std::fs::read(&out).unwrap(),
            FLAT,
        );
        assert!(s > 0.95, "{yaw}/{pitch}/{roll} : SSIM {s}");
    }
}

#[test]
fn wide_view_has_no_hole() {
    let b = Bench::rgba(paint(|_, _| [0.5; 3]));
    for fov in [100.0, 120.0, 150.0, 200.0, 320.0] {
        for (yaw, pitch, roll) in ANGLES {
            let img = b.view(yaw, pitch, roll, fov, FLAT);
            for px in img.as_chunks::<4>().0 {
                assert!(
                    px[..3].iter().all(|c| c.abs_diff(128) <= 2),
                    "{fov}° : {px:?}"
                );
            }
        }
    }
}

/// À 150° la projection est stéréographique : rayon = 2·tan(angle / 2).
#[test]
fn wide_view_is_stereographic() {
    let b = Bench::rgba(paint(|d, _| {
        [0.5 + 0.5 * d.x, 0.5 + 0.5 * d.y, 0.5 + 0.5 * d.z]
    }));
    let img = b.view(0.0, 0.0, 0.0, 150.0, FLAT);
    for x in [480, 600, 800, 940] {
        let rho = (x as f32 + 0.5 - 480.0) / 480.0 * 2.0 * 37.5_f32.to_radians().tan();
        let angle = 2.0 * (rho / 2.0).atan();
        let want = ((0.5 + 0.5 * angle.sin()) * 255.0) as i32;
        let got = pixel(&img, 960, x, 270)[0] as i32;
        assert!((got - want).abs() <= 2, "x = {x} : {got} au lieu de {want}");
    }
}

#[test]
fn looking_down_from_afar_wraps_the_horizon_around() {
    let b = Bench::rgba(paint(|d, _| if d.y > 0.0 { [0.2; 3] } else { [0.8; 3] }));
    for fish in [0.0, 1.0] {
        let view = view(70.0, -90.0, 0.0, 300.0, fish);
        let img = b.draw(&view, FLAT);
        let radii: Vec<f32> = (0..24)
            .map(|i| {
                let (s, c) = (i as f32 * std::f32::consts::TAU / 24.0).sin_cos();
                let sky = |r: &i32| {
                    let (x, y) = (480.0 + c * *r as f32, 270.0 + s * *r as f32);
                    pixel(&img, FLAT.0, x as u32, y as u32)[0] > 128
                };
                (0..269).find(sky).expect("horizon") as f32
            })
            .collect();
        for r in &radii {
            assert!((r - radii[0]).abs() <= 2.0 && *r > 60.0, "{radii:?}");
        }
    }
}

/// Le centre d'une petite planète est très réduit et ses bords sont agrandis : chaque endroit doit
/// être lu avec la finesse qui lui convient.
#[test]
fn a_little_planet_is_sharp_at_the_edges_and_calm_at_the_centre() {
    let stripes = |d: Vec3, _| {
        let turns = d.x.atan2(d.z) / std::f32::consts::TAU * 5376.0;
        [0.5 + 0.4 * (turns * std::f32::consts::TAU / 8.0).sin(); 3]
    };
    let image = paint(stripes);
    let yuv = to_yuv420(&image);
    let mut b = Bench::rgba(image);
    for fish in [0.0, 1.0] {
        let view = view(0.0, 0.0, 0.0, 300.0, fish);
        for source in ["écran", "export"] {
            let img = b.draw(&view, FLAT);
            let contrast = |xs: std::ops::Range<u32>| {
                let row: Vec<f32> = xs.map(|x| pixel(&img, FLAT.0, x, 270)[0] as f32).collect();
                let (low, high) = (
                    row.iter().copied().fold(255.0, f32::min),
                    row.iter().copied().fold(0.0, f32::max),
                );
                (high - low) / 204.0
            };
            let (edge, centre) = (contrast(900..960), contrast(440..520));
            assert!(edge > 0.8, "{source}, bord flou : {edge}");
            assert!(centre < 0.1, "{source}, centre qui scintille : {centre}");
            b.renderer.upload(Source::Yuv420(&yuv), 0);
        }
    }
}

#[test]
fn overlap_is_continuous_and_far_colours_are_kept() {
    let b = Bench::rgba(paint(|_, front| if front { [0.40; 3] } else { [0.50; 3] }));
    let img = b.view(90.0, 0.0, 0.0, 100.0, FLAT);
    let row: Vec<i32> = (0..960)
        .map(|x| pixel(&img, 960, x, 270)[0] as i32)
        .collect();
    let step = row.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
    assert!(step <= 1, "marche de {step} niveaux : {:?}", &row[440..520]);
    assert!(
        (row[0] - 102).abs() <= 2,
        "loin devant, la couleur est intacte : {}",
        row[0]
    );
    assert!(
        (row[959] - 128).abs() <= 2,
        "loin derrière aussi : {}",
        row[959]
    );
    assert!(
        (row[480] - 114).abs() <= 3,
        "à mi-chemin à la jonction : {}",
        row[480]
    );
}

#[test]
fn unrelated_content_does_not_change_the_tint() {
    let b = Bench::rgba(paint(|_, front| if front { [0.8; 3] } else { [0.02; 3] }));
    let img = b.view(90.0, 0.0, 0.0, 60.0, FLAT);
    let near = pixel(&img, 960, 380, 270)[0];
    assert!(
        near.abs_diff(204) <= 4,
        "{near} au lieu de 204 juste avant la jonction"
    );
}

#[test]
fn faces_do_not_bleed_into_each_other() {
    let b = Bench::rgba(paint(|d, _| {
        let down = d.y > d.x.abs() && d.y > d.z.abs();
        if down { [0.0; 3] } else { [1.0; 3] }
    }));
    for size in [FLAT, (240, 136)] {
        let img = b.view(0.0, -90.0, 0.0, 80.0, size);
        assert!(
            img.as_chunks::<4>().0.iter().all(|p| p[0] <= 1),
            "fuite en {size:?}"
        );
    }
}

#[test]
fn equirect_shows_the_whole_scene() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    let size = (720, 360);
    let target = Target::new(b.off.gl().clone(), size).unwrap();
    target.bind();
    b.renderer
        .draw_equirect(&view(0.0, 0.0, 0.0, 100.0, 0.0), size, false);
    let mut want = Vec::new();
    for y in 0..360 {
        for x in 0..720 {
            let lon = ((x as f32 + 0.5) / 720.0 - 0.5) * std::f32::consts::TAU;
            let lat = ((y as f32 + 0.5) / 360.0 - 0.5) * std::f32::consts::PI;
            let d = Vec3::new(lon.sin() * lat.cos(), lat.sin(), lon.cos() * lat.cos());
            want.extend(pattern(d).map(|v| (v * 255.0).round() as u8));
            want.push(255);
        }
    }
    let (mean, max) = difference(&target.read_rgba(), &want);
    assert!(mean < 0.6 && max <= 5, "moyenne {mean}, max {max}");
}

#[test]
fn yuv_and_rgba_agree() {
    let image = paint(|d, _| pattern(d));
    let yuv = to_yuv420(&image);
    // Le même banc sert deux fois : un seul contexte OpenGL peut être actif par fil.
    let mut b = Bench::rgba(image);
    let views = |b: &Bench| ANGLES.map(|(y, p, r)| b.view(y, p, r, 100.0, FLAT));
    let from_rgba = views(&b);
    b.renderer.upload(Source::Yuv420(&yuv), 0);
    for (i, (a, b)) in from_rgba.iter().zip(views(&b)).enumerate() {
        let (mean, max) = difference(a, &b);
        assert!(
            mean < 0.6 && max <= 4,
            "vue {i} : moyenne {mean}, max {max}"
        );
    }
}

/// Des raies de 4 pixels de large dans la source, vues agrandies six fois : une simple moyenne
/// entre voisins en effacerait un cinquième.
#[test]
fn enlarged_views_keep_fine_detail() {
    let stripes = |d: Vec3, _| {
        let x = (d.x.atan2(d.z) * 4.0 / std::f32::consts::PI + 1.0) / 2.0 * 1344.0;
        [0.5 + 0.3 * (x * std::f32::consts::FRAC_PI_2).sin(); 3]
    };
    let image = paint(stripes);
    let yuv = to_yuv420(&image);
    let mut b = Bench::rgba(image);
    let contrast = |b: &Bench| {
        let img = b.view(0.0, 0.0, 0.0, 10.0, FLAT);
        let row = (0..960).map(|x| pixel(&img, 960, x, 270)[0] as f32 / 255.0 - 0.5);
        (row.map(|v| v * v).sum::<f32>() / 960.0 * 2.0).sqrt() / 0.3
    };
    let shown = contrast(&b);
    b.renderer.upload(Source::Yuv420(&yuv), 0);
    let exported = contrast(&b);
    assert!(
        (0.9..1.05).contains(&shown) && (0.9..1.05).contains(&exported),
        "contraste gardé : {shown} à l'écran, {exported} à l'export"
    );
}

#[test]
fn enlarged_edges_have_no_visible_halo() {
    let b = Bench::rgba(paint(|d, _| if d.x > 0.0 { [0.7; 3] } else { [0.3; 3] }));
    let img = b.view(0.0, 0.0, 0.0, 10.0, FLAT);
    for x in 0..960 {
        let v = pixel(&img, 960, x, 270)[0] as f32 / 255.0;
        assert!((0.3 - 0.04..0.7 + 0.04).contains(&v), "{v} en x = {x}");
    }
}

fn angle(view: &View, x: f32) -> f32 {
    view.ray(Vec2::new(x, 0.0)).angle_between(Vec3::Z)
}

#[test]
fn the_fish_keeps_the_centre_and_opens_the_edges() {
    for (fov, wider) in [(40.0, 1.02), (100.0, 1.25), (150.0, 1.1)] {
        let [flat, fish] = [0.0, 1.0].map(|fish| view(0.0, 0.0, 0.0, fov, fish));
        let centre = angle(&fish, 0.05) / angle(&flat, 0.05);
        assert!((centre - 1.0).abs() < 0.01, "{fov}° : centre x {centre}");
        let edge = angle(&fish, 1.0) / angle(&flat, 1.0);
        assert!(edge > wider, "{fov}° : bord x {edge}");
    }
}

#[test]
fn the_fish_fills_every_picture_shape() {
    for (w, h) in Aspect::ALL.map(Aspect::ratio) {
        let corner = Vec2::new(w as f32, h as f32) / w.max(h) as f32;
        for fov in [40.0, 100.0, 125.0, 150.0, 170.0, 220.0, 280.0, 320.0] {
            for fish in [0.0, 0.5, 1.0] {
                let view = view(30.0, 20.0, 10.0, fov, fish);
                for i in 0..=10 {
                    let p = corner * (i as f32 / 10.0);
                    let d = view.ray(p);
                    assert!((d.length() - 1.0).abs() < 1e-3, "trou en {p}, {fov}°");
                    let back = view.point(d);
                    assert!(back.distance(p) < 1e-3, "{p} revient en {back}");
                }
                let behind = view.cam_from_view * Vec3::new(0.05, 0.02, -1.0).normalize();
                assert!(view.point(behind).length() > 5.0);
            }
        }
    }
}

#[test]
fn the_fish_is_drawn_as_announced() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    for (yaw, pitch, roll) in ANGLES {
        let view = view(yaw, pitch, roll, 110.0, 1.0);
        let mut want = Vec::new();
        for y in 0..FLAT.1 {
            for x in 0..FLAT.0 {
                let p = Vec2::new(x as f32 + 0.5 - 480.0, y as f32 + 0.5 - 270.0) / 480.0;
                want.extend(pattern(view.ray(p)).map(|v| (v * 255.0).round() as u8));
                want.push(255);
            }
        }
        let (mean, max) = difference(&b.draw(&view, FLAT), &want);
        assert!(
            mean < 0.8 && max <= 8,
            "{yaw}/{pitch}/{roll} : moyenne {mean}, max {max}"
        );
    }
}

fn split_arm(d: Vec3, front: bool) -> [f32; 3] {
    split_arm_at(1.0, d, front)
}

/// À droite de la caméra si `side` vaut 1, à gauche s'il vaut -1.
fn split_arm_at(side: f32, d: Vec3, front: bool) -> [f32; 3] {
    let around = d.y.atan2(d.x * side).to_degrees();
    let arm = if front { 4.0 } else { -4.0 };
    let grain = 0.06 * (90.0 * d.x + 70.0 * d.y).sin() * (80.0 * d.y - 60.0 * d.z).cos();
    match (around - arm).abs() < 9.0 {
        true => [0.8, 0.6, 0.45],
        false => [0.6 + grain, 0.7 + grain, 0.85 + grain],
    }
}

fn top_of_arm(img: &[u8], x: u32) -> i32 {
    let skin = |y: &u32| {
        let [r, _, b] = pixel(img, FLAT.0, x, *y);
        r > b
    };
    let height = (img.len() / 4) as u32 / FLAT.0;
    (0..height).find(skin).expect("bras") as i32
}

#[test]
fn the_fish_joins_the_outlines_of_a_near_object() {
    for side in [1.0, -1.0] {
        let b = Bench::rgba(paint(|d, front| split_arm_at(side, d, front)));
        // La jonction est la colonne du milieu.
        let cut = b.view(90.0 * side, 0.0, 0.0, 60.0, FLAT);
        let gap = (top_of_arm(&cut, 430) - top_of_arm(&cut, 530)).abs();
        assert!(gap > 80, "sans l'effet, le bras est coupé : {gap} pixels");
        let whole = b.draw(&view(90.0 * side, 0.0, 0.0, 60.0, 1.0), FLAT);
        let tops: Vec<i32> = (380..580).map(|x| top_of_arm(&whole, x)).collect();
        let step = tops.windows(2).map(|w| (w[0] - w[1]).abs()).max().unwrap();
        assert!(step <= 4, "marche de {step} pixels : {tops:?}");
    }
}

#[test]
fn the_widest_views_join_the_outlines_by_themselves() {
    let b = Bench::rgba(paint(split_arm));
    let step = |fov: f32| {
        // La jonction est la colonne du milieu.
        let img = b.view(90.0, 0.0, 0.0, fov, (FLAT.0, FLAT.0));
        let tops: Vec<i32> = (440..520).map(|x| top_of_arm(&img, x)).collect();
        tops.windows(2).map(|w| (w[0] - w[1]).abs()).max().unwrap()
    };
    let (cut, joined) = (step(150.0), step(170.0));
    assert!(cut >= 10 && joined <= 3, "{cut} puis {joined} pixels");
}

#[test]
fn the_fish_looks_at_every_new_frame() {
    let mut b = Bench::rgba(paint(split_arm));
    let view = view(90.0, 0.0, 0.0, 60.0, 1.0);
    b.draw(&view, FLAT);
    let calm = to_yuv420(&paint(|d, _| pattern(d)));
    b.renderer.upload(Source::Yuv420(&calm), 500);
    let after = b.draw(&view, FLAT);
    // Un seul contexte OpenGL peut être actif par fil.
    drop(b);
    let mut fresh = Bench::new();
    fresh.renderer.upload(Source::Yuv420(&calm), 500);
    assert_same(&after, &fresh.draw(&view, FLAT));
}

#[test]
fn the_fish_melts_what_only_one_lens_sees() {
    let b = Bench::rgba(paint(|d, front| {
        let around = d.y.atan2(d.x).to_degrees();
        let drop = front && around.abs() < 12.0 && d.z < 0.35;
        [if drop { 0.3 } else { 0.7 }; 3]
    }));
    let across = |fish: f32| {
        let img = b.draw(&view(90.0, 0.0, 0.0, 60.0, fish), FLAT);
        let [front, back] = [456, 504].map(|x| pixel(&img, 960, x, 270)[0] as i32);
        (back - front).abs()
    };
    let (cut, melted) = (across(0.0), across(1.0));
    assert!(cut > 60, "sans l'effet, l'ombre s'arrête net : {cut}");
    assert!(melted < 15, "encore {melted} niveaux d'écart");
}

#[test]
fn a_small_stain_leaves_no_long_streak() {
    let b = Bench::rgba(paint(|d, front| {
        let around = d.y.atan2(d.x).to_degrees();
        let stain = front && around.abs() < 1.5 && d.z < 0.1;
        [if stain { 0.2 } else { 0.7 }; 3]
    }));
    let img = b.draw(&view(90.0, 0.0, 0.0, 60.0, 1.0), FLAT);
    // Une colonne à une douzaine de degrés de la jonction, du côté propre.
    let column: Vec<u8> = (170..370).map(|y| pixel(&img, 960, 650, y)[0]).collect();
    let spread = column.iter().max().unwrap() - column.iter().min().unwrap();
    assert!(spread <= 5, "trait de {spread} niveaux");
}

#[test]
fn without_the_fish_the_picture_is_untouched() {
    let b = Bench::rgba(paint(split_arm));
    let before = b.view(90.0, 0.0, 0.0, 60.0, FLAT);
    let fish = b.draw(&view(90.0, 0.0, 0.0, 60.0, 1.0), FLAT);
    assert!(difference(&before, &fish).0 > 1.0);
    assert_same(&b.view(90.0, 0.0, 0.0, 60.0, FLAT), &before);
}

#[test]
fn the_fish_joins_the_whole_sphere_too() {
    let b = Bench::rgba(paint(split_arm));
    let sphere = |fish: f32| {
        let size = (FLAT.0, FLAT.0 / 2);
        let target = Target::new(b.off.gl().clone(), size).unwrap();
        target.bind();
        let view = view(90.0, 0.0, 0.0, 100.0, fish);
        b.renderer.draw_equirect(&view, size, false);
        target.read_rgba()
    };
    let gap = |img: &[u8]| (top_of_arm(img, 465) - top_of_arm(img, 495)).abs();
    let (cut, whole) = (gap(&sphere(0.0)), gap(&sphere(1.0)));
    assert!(cut >= 15 && whole <= 9, "{cut} puis {whole} pixels");
}

#[test]
fn png_pixels_match_render() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    let view = view(20.0, -10.0, 5.0, 100.0, 0.0);
    let size = Size::Natural.pixels(100.0, Aspect::Wide16x9, &Mode::Max5k6.layout());
    let picture = photo::render(&b.renderer, b.off.gl(), &view, size, Size::Natural).unwrap();
    let file = photo::save(&picture, Format::Png, Size::Natural, &fresh_dir("png"), "a").unwrap();
    let saved = image::open(file).unwrap().to_rgba8();
    assert_eq!(saved.dimensions(), size);
    assert_same(&saved.into_raw(), &b.view(20.0, -10.0, 5.0, 100.0, size));
}

#[test]
fn jpeg_looks_like_the_render() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    let view = view(0.0, 0.0, 0.0, 90.0, 0.0);
    let picture = photo::render(&b.renderer, b.off.gl(), &view, FLAT, Size::Natural).unwrap();
    let file = photo::save(
        &picture,
        Format::Jpeg,
        Size::Natural,
        &fresh_dir("jpg"),
        "a",
    )
    .unwrap();
    assert_eq!(file.extension().unwrap(), "jpg");
    let saved = image::open(file).unwrap().to_rgba8().into_raw();
    let (mean, _) = difference(&saved, &b.view(0.0, 0.0, 0.0, 90.0, FLAT));
    assert!(mean < 1.0, "{mean}");
}

#[test]
fn full360_has_gpano() {
    let b = Bench::rgba(paint(|d, _| pattern(d)));
    let view = view(0.0, 0.0, 0.0, 70.0, 0.0);
    let size = Size::Full360.pixels(70.0, Aspect::Tall9x16, &Mode::Max5k6.layout());
    assert_eq!(size, (5376, 2688));
    let picture = photo::render(&b.renderer, b.off.gl(), &view, size, Size::Full360).unwrap();
    // Une image 360 entière est toujours en JPEG : les visionneuses ne lisent GPano que là.
    let file = photo::save(&picture, Format::Png, Size::Full360, &fresh_dir("360"), "a").unwrap();
    let bytes = std::fs::read(&file).unwrap();
    let text = String::from_utf8_lossy(&bytes[..2000]);
    assert!(text.contains(r#"GPano:ProjectionType="equirectangular""#));
    assert!(text.contains(r#"GPano:FullPanoWidthPixels="5376""#));
    let saved = image::open(&file).unwrap().to_rgba8();
    assert_eq!(saved.dimensions(), (5376, 2688));
    let middle = saved.get_pixel(2688, 1344).0;
    let want = pattern(Vec3::Z).map(|v| (v * 255.0) as u8);
    for k in 0..3 {
        assert!(middle[k].abs_diff(want[k]) < 6, "{middle:?} / {want:?}");
    }
}

#[test]
fn existing_file_is_not_overwritten() {
    let dir = fresh_dir("deja");
    std::fs::write(dir.join("GS01_lec360.png"), "à garder").unwrap();
    let picture = image::RgbaImage::new(8, 8);
    let names: Vec<_> = (0..2)
        .map(|_| {
            let f = photo::save(&picture, Format::Png, Size::Natural, &dir, "GS01").unwrap();
            f.file_name().unwrap().to_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(names, ["GS01_lec360_2.png", "GS01_lec360_3.png"]);
    let kept = std::fs::read_to_string(dir.join("GS01_lec360.png")).unwrap();
    assert_eq!(kept, "à garder");
    assert!(photo::save(&picture, Format::Png, Size::Natural, "/proc".as_ref(), "a").is_err());
}
