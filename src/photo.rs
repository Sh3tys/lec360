//! Photo de l'image affichée.

use crate::folder::numbered;
use crate::framing::{Aspect, View};
use crate::layout::Layout;
use crate::render::{Renderer, Target, projection};
use glow::HasContext;
use image::buffer::ConvertBuffer;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, RgbaImage};
use std::fs::OpenOptions;
use std::io::{Cursor, Error, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Natural,
    Large4k,
    Full360,
}

impl Size {
    pub fn pixels(self, fov: f32, aspect: Aspect, layout: &Layout) -> (u32, u32) {
        match self {
            Size::Natural => {
                let pixels_per_radian = layout.face as f32 / std::f32::consts::FRAC_PI_2;
                let long = 2.0 * projection(fov, 0.0).1 * pixels_per_radian;
                let long = long.min(4.0 * layout.face as f32);
                let (w, h) = aspect.ratio();
                aspect.size(long * w.min(h) as f32 / w.max(h) as f32)
            }
            Size::Large4k => aspect.size(2160.0),
            Size::Full360 => (layout.face * 4, layout.face * 2),
        }
    }
}

/// Dessine la photo. Pour une image 360 entière, `view` donne son centre et son horizon.
pub fn render(
    r: &Renderer,
    gl: &Arc<glow::Context>,
    view: &View,
    size: (u32, u32),
    kind: Size,
) -> Result<RgbaImage, String> {
    let before = unsafe { gl.get_parameter_framebuffer(glow::DRAW_FRAMEBUFFER_BINDING) };
    let target = Target::new(gl.clone(), size)?;
    target.bind();
    match kind {
        Size::Full360 => r.draw_equirect(view, size, false),
        _ => r.draw(view, size, false),
    }
    let pixels = target.read_rgba();
    unsafe { gl.bind_framebuffer(glow::FRAMEBUFFER, before) };
    RgbaImage::from_raw(size.0, size.1, pixels).ok_or_else(|| format!("photo {size:?}"))
}

pub fn save(
    picture: &RgbaImage,
    format: Format,
    kind: Size,
    dir: &Path,
    clip: &str,
) -> std::io::Result<PathBuf> {
    let rgb: RgbImage = picture.convert();
    let mut bytes = Vec::new();
    let png = format == Format::Png && kind != Size::Full360;
    if png {
        rgb.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
    } else {
        JpegEncoder::new_with_quality(&mut bytes, 95).encode_image(&rgb)
    }
    .map_err(Error::other)?;
    if kind == Size::Full360 {
        bytes = with_gpano(bytes, rgb.dimensions());
    }
    let (name, extension) = (format!("{clip}_lec360"), if png { "png" } else { "jpg" });
    let mut names = numbered(dir, &name, extension);
    loop {
        let path = names.next().unwrap();
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&path) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            opened => opened?,
        };
        return match file.write_all(&bytes).and_then(|_| file.sync_all()) {
            Ok(()) => Ok(path),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        };
    }
}

fn with_gpano(mut jpeg: Vec<u8>, (w, h): (u32, u32)) -> Vec<u8> {
    let xmp = format!(
        "http://ns.adobe.com/xap/1.0/\0<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" \
         GPano:ProjectionType=\"equirectangular\" GPano:UsePanoramaViewer=\"True\" \
         GPano:FullPanoWidthPixels=\"{w}\" GPano:FullPanoHeightPixels=\"{h}\" \
         GPano:CroppedAreaImageWidthPixels=\"{w}\" GPano:CroppedAreaImageHeightPixels=\"{h}\" \
         GPano:CroppedAreaLeftPixels=\"0\" GPano:CroppedAreaTopPixels=\"0\"/>\
         </rdf:RDF></x:xmpmeta>"
    );
    let mut segment = vec![0xFF, 0xE1];
    segment.extend((xmp.len() as u16 + 2).to_be_bytes());
    segment.extend(xmp.bytes());
    // Après la marque de début (2 octets) et le bloc JFIF, qui donne sa propre taille.
    let at = 4 + u16::from_be_bytes([jpeg[4], jpeg[5]]) as usize;
    jpeg.splice(at..at, segment);
    jpeg
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Mode;

    #[test]
    fn natural_width_at_100_deg_is_about_2040() {
        let size = |fov, a| Size::Natural.pixels(fov, a, &Mode::Max5k6.layout());
        assert_eq!(size(100.0, Aspect::Wide16x9), (2040, 1148));
        assert_eq!(size(100.0, Aspect::Tall9x16), (1148, 2040));
        assert!(size(40.0, Aspect::Wide16x9).0 < 640);
        assert_eq!(size(320.0, Aspect::Wide16x9), (5376, 3024));
        assert_eq!(size(320.0, Aspect::Tall9x16), (3024, 5376));
    }
}
