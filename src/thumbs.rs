//! Miniatures de la barre de temps : une seule image large par clip, gardée en cache.

use crate::folder::write_atomic;
use crate::framing::Shot;
use crate::gl_offscreen::Offscreen;
use crate::orientation::Track;
use crate::probe::{ClipInfo, tool};
use crate::project::key;
use crate::render::{Renderer, Source, Target};
use glow::HasContext;
use image::buffer::ConvertBuffer;
use image::codecs::jpeg::JpegEncoder;
use image::{RgbImage, RgbaImage};
use std::path::Path;

pub const COUNT: u32 = 12;
pub const SIZE: (u32, u32) = (240, 135);

/// Les miniatures côte à côte. `alive` dit si le clip est encore ouvert : sinon on s'arrête.
pub fn strip(
    cache: &Path,
    clip: &ClipInfo,
    track: Option<&Track>,
    alive: impl Fn() -> bool,
) -> Option<RgbaImage> {
    let file = cache.join(key(clip) + ".jpg");
    if let Ok(image) = image::open(&file) {
        return Some(image.to_rgba8());
    }
    let strip = draw(clip, track, alive)?;
    let (rgb, mut bytes): (RgbImage, _) = (strip.convert(), Vec::new());
    // Sans cache, on recommencera la prochaine fois : rien de grave.
    if JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode_image(&rgb)
        .is_ok()
    {
        let _ = write_atomic(&file, &bytes);
    }
    Some(strip)
}

fn draw(clip: &ClipInfo, track: Option<&Track>, alive: impl Fn() -> bool) -> Option<RgbaImage> {
    let off = Offscreen::new().ok()?;
    let gl = off.gl();
    let mut renderer = Renderer::new(gl.clone(), clip.mode.layout()).ok()?;
    let (w, h) = SIZE;
    let target = Target::new(gl.clone(), (w * COUNT, h)).ok()?;
    let shot = Shot::new(clip.frames);
    for i in 0..COUNT {
        if !alive() {
            return None;
        }
        let middle = (2 * i + 1) as f64 / (2 * COUNT) as f64;
        let (image, frame) = keyframe(clip, (middle * clip.frames as f64) as u32)?;
        renderer.upload(Source::Yuv420(&image), frame);
        target.bind();
        unsafe { gl.viewport((i * w) as i32, 0, w as i32, h as i32) };
        renderer.draw(&shot.view(track, frame, None), SIZE, false);
    }
    RgbaImage::from_raw(w * COUNT, h, target.read_rgba())
}

/// Image clé juste avant `frame`, et son vrai numéro : bien plus rapide que l'image exacte.
fn keyframe(clip: &ClipInfo, frame: u32) -> Option<(Vec<u8>, u32)> {
    let [top, bottom] = clip.video_streams;
    let graph = format!("[0:{top}][0:{bottom}]vstack,format=yuvj420p,showinfo=checksum=0[v]");
    let at = format!("{:.3}", frame as f64 / clip.rate());
    let out = tool("ffmpeg")
        .args(["-v", "info", "-noaccurate_seek", "-skip_frame", "nokey"])
        .args(["-copyts", "-ss", &at, "-i"])
        .arg(&clip.path)
        .args(["-filter_complex", &graph, "-map", "[v]", "-frames:v", "1"])
        .args(["-fps_mode", "passthrough", "-f", "rawvideo", "pipe:1"])
        .output()
        .ok()?;
    let layout = clip.mode.layout();
    if out.stdout.len() != (layout.track_w * layout.track_h * 3) as usize {
        return None;
    }
    let log = String::from_utf8_lossy(&out.stderr);
    let time = log.split("pts_time:").nth(1)?.split_whitespace().next()?;
    let time: f64 = time.parse().ok()?;
    Some((out.stdout, (time * clip.rate()).round() as u32))
}
