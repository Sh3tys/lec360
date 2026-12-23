//! Rendu 360 sur la carte graphique : un seul shader pour l'écran, la photo et l'export.

use crate::framing::View;
use crate::layout::Layout;
use crate::weld::{COLUMNS, ROWS, Weld};
use glam::{Mat3, Vec2, Vec3};
use glow::HasContext;
use std::cell::{Cell, RefCell};
use std::sync::Arc;

const SECTORS: u32 = 64;
/// Le long de la jonction, pour l'effet poisson : l'avant au-dessus de l'arrière.
const STRIP: (u32, u32) = (COLUMNS as u32, 2 * ROWS as u32);
const FISH: f32 = 1.5;
const VERTEX: &str = "#version 330 core
uniform vec2 u_extent;
out vec2 v_pos;
void main() {
    vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2) * 2.0 - 1.0;
    v_pos = p * u_extent;
    gl_Position = vec4(p, 0.0, 1.0);
}";

/// Projection choisie pour un champ de vision : recul du point de vue (0 : image plate,
/// 1 : stéréographique, plus : poisson) et rayon atteint au bord du grand côté. Au centre de
/// l'image, un écart d'un radian vaut toujours un rayon de 1. L'effet poisson garde ce rayon : le
/// centre ne change pas de taille, les bords s'arrondissent et montrent plus de décor.
pub fn projection(fov: f32, fish: f32) -> (f32, f32) {
    // Plate jusqu'à 100°, puis de plus en plus arrondie pour ne pas étirer les bords.
    let t = ((fov - 100.0) / 50.0).clamp(0.0, 1.0);
    let retreat = t * t * (3.0 - 2.0 * t);
    let (s, c) = (fov.to_radians() / 2.0).sin_cos();
    let rho = (retreat + 1.0) * s / (retreat + c);
    // Plus reculé, le bord de la sphère entrerait dans les coins d'une image carrée.
    let corner = 2.12 * rho * rho;
    let fullest = FISH.min((corner + 1.0) / (corner - 1.0).max(0.1));
    (retreat + (fullest - retreat) * fish, rho)
}

/// À quel point effacer la jonction des objectifs, de 0 à 1 : l'effet poisson le demande, et une vue
/// très large la montre forcément.
fn joined(view: &View) -> f32 {
    let t = ((view.fov - 150.0) / 15.0).clamp(0.0, 1.0);
    view.fish.max(t * t * (3.0 - 2.0 * t))
}

impl View {
    /// Direction vue à un endroit de l'image, dans le repère de la caméra. `p` part du centre, y
    /// vers le bas ; 1 = bord du grand côté.
    pub fn ray(&self, p: Vec2) -> Vec3 {
        let (retreat, rho) = projection(self.fov, self.fish);
        let r = p * rho / (retreat + 1.0);
        let k = r.length_squared();
        let c = ((1.0 + k * (1.0 - retreat * retreat)).max(0.0).sqrt() - k * retreat) / (1.0 + k);
        self.cam_from_view * (r * (retreat + c)).extend(c)
    }

    /// Endroit de l'image où se voit une direction ; très loin des bords si elle est derrière.
    pub fn point(&self, d: Vec3) -> Vec2 {
        let (retreat, rho) = projection(self.fov, self.fish);
        let v = self.cam_from_view.conjugate() * d;
        // Vu de loin, l'arrière de la sphère est caché par l'avant.
        let hidden = v.z * retreat < -1.0;
        let depth = if hidden { 0.0 } else { retreat + v.z };
        v.truncate() * (retreat + 1.0) / depth.max(1e-3) / rho
    }
}

/// Une image : les deux pistes complètes empilées, sans rognage.
pub enum Source<'a> {
    /// Image du lecteur, déjà sur la carte graphique. `height` compte la bande sous l'image.
    Rgba { texture: glow::Texture, height: u32 },
    /// Image décodée pour l'export : plans Y, Cb, Cr à la suite, bt709 pleine plage.
    Yuv420(&'a [u8]),
}

pub struct Renderer {
    gl: Arc<glow::Context>,
    layout: Layout,
    view: glow::Program,
    seam: glow::Program,
    strip: glow::Program,
    vao: glow::VertexArray,
    /// Écart de teinte entre objectifs, par secteur autour de la jonction.
    ratio: Target,
    edges: Target,
    joined: glow::Texture,
    weld: RefCell<Weld>,
    /// Numéro de l'image en cours, et vrai tant qu'elle n'est pas raccordée.
    frame: u32,
    loose: Cell<bool>,
    planes: Option<[glow::Texture; 3]>,
    /// Textures de l'image en cours, et hauteur de la première.
    current: Option<(glow::Texture, u32)>,
}

impl Renderer {
    pub fn new(gl: Arc<glow::Context>, layout: Layout) -> Result<Renderer, String> {
        let eac = include_str!("shaders/eac.glsl");
        let program = |body: &str| link(&gl, VERTEX, &format!("{eac}\n{body}"));
        let view = program(include_str!("shaders/view.frag"))?;
        let seam = program(include_str!("shaders/seam.frag"))?;
        let strip = program(include_str!("shaders/strip.frag"))?;
        let ratio = Target::with_format(gl.clone(), (SECTORS, 1), glow::RGBA16F)?;
        let edges = Target::new(gl.clone(), STRIP)?;
        let joined = new_texture(&gl, (STRIP.0, 1), glow::RGBA16F);
        let vao = unsafe {
            for ring in [ratio.texture, joined] {
                gl.bind_texture(glow::TEXTURE_2D, Some(ring));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::REPEAT as i32);
            }
            gl.create_vertex_array()?
        };
        Ok(Renderer {
            gl,
            layout,
            view,
            seam,
            strip,
            vao,
            ratio,
            edges,
            joined,
            weld: RefCell::default(),
            frame: 0,
            loose: Cell::new(false),
            planes: None,
            current: None,
        })
    }

    /// À appeler une fois par nouvelle image, `frame` dans le clip. Mesure aussi l'écart de teinte à
    /// la jonction.
    pub fn upload(&mut self, src: Source, frame: u32) {
        match src {
            Source::Rgba { texture, height } => {
                mipmaps(&self.gl, texture);
                self.current = Some((texture, height));
            }
            Source::Yuv420(data) => self.upload_planes(data),
        }
        self.measure(self.seam, &self.ratio);
        self.frame = frame;
        self.loose.set(true);
    }

    fn upload_planes(&mut self, data: &[u8]) {
        let (w, h) = (self.layout.track_w, self.layout.track_h * 2);
        let sizes = [(w, h), (w / 2, h / 2), (w / 2, h / 2)];
        let gl = &self.gl;
        let planes = *self
            .planes
            .get_or_insert_with(|| sizes.map(|s| new_texture(gl, s, glow::R8)));
        let mut rest = data;
        for (texture, (w, h)) in planes.into_iter().zip(sizes) {
            let (plane, after) = rest.split_at((w * h) as usize);
            rest = after;
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
                gl.tex_sub_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    0,
                    0,
                    w as i32,
                    h as i32,
                    glow::RED,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(Some(plane)),
                );
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            }
            mipmaps(gl, texture);
        }
        self.current = Some((planes[0], h));
    }

    fn measure(&self, program: glow::Program, target: &Target) {
        let gl = &self.gl;
        unsafe {
            let before = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let scissor = gl.is_enabled(glow::SCISSOR_TEST);
            target.bind();
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            self.use_program(program, 0.0);
            let columns = target.size.0 as f32;
            gl.uniform_1_f32(self.uniform(program, "u_columns").as_ref(), columns);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            if scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            let [x, y, w, h] = viewport;
            gl.viewport(x, y, w, h);
        }
    }

    fn join(&self) {
        if !self.loose.replace(false) {
            return;
        }
        self.measure(self.strip, &self.edges);
        let mut strip = vec![0; (STRIP.0 * STRIP.1 * 4) as usize];
        self.edges.read_into(0, STRIP, &mut strip);
        let joined = self.weld.borrow_mut().join(&strip, self.frame);
        let bytes: Vec<u8> = (joined.iter().flatten().flat_map(|v| v.to_ne_bytes())).collect();
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.joined));
            self.gl.tex_sub_image_2d(
                glow::TEXTURE_2D,
                0,
                0,
                0,
                STRIP.0 as i32,
                1,
                glow::RGBA,
                glow::FLOAT,
                glow::PixelUnpackData::Slice(Some(&bytes)),
            );
        }
        mipmaps(&self.gl, self.joined);
    }

    /// Dessine dans le framebuffer et la fenêtre de rendu en place. `screen` : première ligne en
    /// haut, comme à l'écran ; sinon la première ligne relue par `read_rgba` est le haut de l'image.
    pub fn draw(&self, view: &View, size: (u32, u32), screen: bool) {
        let (retreat, rho) = projection(view.fov, view.fish);
        let long = size.0.max(size.1) as f32;
        let extent = (size.0 as f32 / long, size.1 as f32 / long);
        let density = long / 2.0 / rho;
        self.paint(
            view,
            joined(view),
            extent,
            density,
            screen,
            |gl, p| unsafe {
                gl.uniform_1_i32(self.uniform(p, "u_equirect").as_ref(), 0);
                gl.uniform_1_f32(self.uniform(p, "u_rho").as_ref(), rho);
                gl.uniform_1_f32(self.uniform(p, "u_retreat").as_ref(), retreat);
            },
        );
    }

    pub fn draw_equirect(&self, view: &View, size: (u32, u32), screen: bool) {
        let density = size.0 as f32 / std::f32::consts::TAU;
        self.paint(
            view,
            view.fish,
            (1.0, 0.5),
            density,
            screen,
            |gl, p| unsafe {
                gl.uniform_1_i32(self.uniform(p, "u_equirect").as_ref(), 1);
            },
        );
    }

    fn paint(
        &self,
        view: &View,
        joined: f32,
        extent: (f32, f32),
        pixels_per_radian: f32,
        screen: bool,
        mode: impl Fn(&glow::Context, glow::Program),
    ) {
        if self.current.is_none() {
            return;
        }
        let source = self.layout.face as f32 / std::f32::consts::FRAC_PI_2;
        // Un demi-niveau de moins que la théorie : plus net, sans scintillement gênant.
        let lod = (source / pixels_per_radian).log2() - 0.5;
        if joined > 0.0 {
            self.join();
        }
        let (gl, p) = (&self.gl, self.view);
        unsafe {
            gl.disable(glow::BLEND);
            self.use_program(p, lod);
            gl.uniform_1_f32(self.uniform(p, "u_joined").as_ref(), joined);
            let flip = if screen { -1.0 } else { 1.0 };
            gl.uniform_2_f32(
                self.uniform(p, "u_extent").as_ref(),
                extent.0,
                flip * extent.1,
            );
            let m = Mat3::from_quat(view.cam_from_view).to_cols_array();
            gl.uniform_matrix_3_f32_slice(self.uniform(p, "u_cam_from_view").as_ref(), false, &m);
            mode(gl, p);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }

    unsafe fn use_program(&self, p: glow::Program, lod: f32) {
        let Some((first, height)) = self.current else {
            return;
        };
        let gl = &self.gl;
        let l = &self.layout;
        let yuv = self.planes.filter(|planes| planes[0] == first);
        let [y, cb, cr] = yuv.unwrap_or([first; 3]);
        let textures = [
            ("u_tex", y),
            ("u_cb", cb),
            ("u_cr", cr),
            ("u_ratio", self.ratio.texture),
            ("u_weld", self.joined),
        ];
        unsafe {
            gl.use_program(Some(p));
            gl.bind_vertex_array(Some(self.vao));
            // La première en dernier : les autres dessins s'attendent à la trouver active.
            for (unit, (name, texture)) in textures.into_iter().enumerate().rev() {
                gl.active_texture(glow::TEXTURE0 + unit as u32);
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                gl.uniform_1_i32(self.uniform(p, name).as_ref(), unit as i32);
            }
            gl.uniform_1_i32(self.uniform(p, "u_yuv").as_ref(), yuv.is_some() as i32);
            gl.uniform_2_f32(
                self.uniform(p, "u_size").as_ref(),
                l.track_w as f32,
                height as f32,
            );
            gl.uniform_1_f32(self.uniform(p, "u_side").as_ref(), l.side_w as f32);
            gl.uniform_1_f32(self.uniform(p, "u_face").as_ref(), l.face as f32);
            gl.uniform_1_f32(self.uniform(p, "u_half").as_ref(), l.half);
            gl.uniform_1_f32(self.uniform(p, "u_lod").as_ref(), lod);
        }
    }

    fn uniform(&self, p: glow::Program, name: &str) -> Option<glow::UniformLocation> {
        unsafe { self.gl.get_uniform_location(p, name) }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_program(self.view);
            self.gl.delete_program(self.seam);
            self.gl.delete_program(self.strip);
            self.gl.delete_texture(self.joined);
            self.gl.delete_vertex_array(self.vao);
            for t in self.planes.into_iter().flatten() {
                self.gl.delete_texture(t);
            }
        }
    }
}

pub struct Target {
    gl: Arc<glow::Context>,
    fbo: glow::Framebuffer,
    pub texture: glow::Texture,
    size: (u32, u32),
}

impl Target {
    pub fn new(gl: Arc<glow::Context>, size: (u32, u32)) -> Result<Target, String> {
        Target::with_format(gl, size, glow::RGBA8)
    }

    fn with_format(
        gl: Arc<glow::Context>,
        size: (u32, u32),
        format: u32,
    ) -> Result<Target, String> {
        let texture = new_texture(&gl, size, format);
        unsafe {
            let before = gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
            gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            let target = Target {
                gl,
                fbo,
                texture,
                size,
            };
            match status {
                glow::FRAMEBUFFER_COMPLETE => Ok(target),
                s => Err(format!("framebuffer {size:?} : 0x{s:x}")),
            }
        }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn fbo(&self) -> glow::Framebuffer {
        self.fbo
    }

    pub fn bind(&self) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl
                .viewport(0, 0, self.size.0 as i32, self.size.1 as i32);
        }
    }

    pub fn read_rgba(&self) -> Vec<u8> {
        let mut out = vec![0; (self.size.0 * self.size.1 * 4) as usize];
        self.read_into(0, self.size, &mut out);
        out
    }

    pub fn read_into(&self, y: u32, (w, h): (u32, u32), out: &mut [u8]) {
        unsafe {
            let before = self
                .gl
                .get_parameter_framebuffer(glow::READ_FRAMEBUFFER_BINDING);
            self.gl
                .bind_framebuffer(glow::READ_FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(
                0,
                y as i32,
                w as i32,
                h as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(out)),
            );
            self.gl.bind_framebuffer(glow::READ_FRAMEBUFFER, before);
        }
    }
}

impl Drop for Target {
    fn drop(&mut self) {
        unsafe {
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.texture);
        }
    }
}

fn new_texture(gl: &glow::Context, (w, h): (u32, u32), format: u32) -> glow::Texture {
    unsafe {
        // Ne peut échouer que si le contexte est perdu, auquel cas plus rien ne marche.
        let t = gl.create_texture().expect("glGenTextures");
        gl.bind_texture(glow::TEXTURE_2D, Some(t));
        let (layout, kind) = match format {
            glow::R8 => (glow::RED, glow::UNSIGNED_BYTE),
            glow::RGBA16F => (glow::RGBA, glow::HALF_FLOAT),
            _ => (glow::RGBA, glow::UNSIGNED_BYTE),
        };
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            format as i32,
            w as i32,
            h as i32,
            0,
            layout,
            kind,
            glow::PixelUnpackData::Slice(None),
        );
        let set = |k, v: u32| gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
        set(glow::TEXTURE_MIN_FILTER, glow::LINEAR);
        set(glow::TEXTURE_MAG_FILTER, glow::LINEAR);
        set(glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE);
        set(glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE);
        t
    }
}

fn mipmaps(gl: &glow::Context, texture: glow::Texture) {
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.generate_mipmap(glow::TEXTURE_2D);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR_MIPMAP_LINEAR as i32,
        );
    }
}

fn link(gl: &glow::Context, vertex: &str, fragment: &str) -> Result<glow::Program, String> {
    unsafe {
        let program = gl.create_program()?;
        for (kind, source) in [
            (glow::VERTEX_SHADER, vertex),
            (glow::FRAGMENT_SHADER, fragment),
        ] {
            let shader = gl.create_shader(kind)?;
            gl.shader_source(shader, source);
            gl.compile_shader(shader);
            if !gl.get_shader_compile_status(shader) {
                return Err(gl.get_shader_info_log(shader));
            }
            gl.attach_shader(program, shader);
            gl.delete_shader(shader);
        }
        gl.link_program(program);
        match gl.get_program_link_status(program) {
            true => Ok(program),
            false => Err(gl.get_program_info_log(program)),
        }
    }
}
