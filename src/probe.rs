//! Reconnaît un `.360` avec ffprobe.

use crate::layout::Mode;
use serde_json::Value;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub struct ClipInfo {
    pub path: PathBuf,
    pub mode: Mode,
    pub fps: (u32, u32),
    /// Nombre d'images de la piste la plus courte : les deux peuvent différer d'une image.
    pub frames: u32,
    pub video_streams: [usize; 2],
    pub audio_stream: Option<usize>,
    pub gpmf_stream: Option<usize>,
    pub size: u64,
    pub mtime: i64,
}

impl ClipInfo {
    pub fn rate(&self) -> f64 {
        self.fps.0 as f64 / self.fps.1 as f64
    }
}

#[derive(Debug)]
pub enum ClipError {
    NotFound,
    /// Copie pas terminée ou fichier abîmé : l'index, écrit à la fin, manque.
    Incomplete,
    NotThreeSixty,
    UnsupportedMode {
        w: u32,
        h: u32,
    },
    ToolMissing(&'static str),
    Other(String),
}

/// Prépare un programme ffmpeg qui ne lit pas notre entrée standard et n'affiche que ses erreurs.
/// Celui livré à côté de lec360 passe avant celui du système.
pub fn tool(name: &'static str) -> Command {
    let ours = std::env::current_exe().ok().map(|p| p.with_file_name(name));
    let ours = ours.filter(|p| p.is_file());
    let mut c = Command::new(ours.unwrap_or_else(|| name.into()));
    c.args(["-v", "error"]).stdin(Stdio::null());
    c
}

pub fn spawn_error(name: &'static str, e: std::io::Error) -> ClipError {
    match e.kind() {
        ErrorKind::NotFound => ClipError::ToolMissing(name),
        _ => ClipError::Other(e.to_string()),
    }
}

pub fn probe(path: &Path) -> Result<ClipInfo, ClipError> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound => ClipError::NotFound,
        _ => ClipError::Other(e.to_string()),
    })?;
    let out = tool("ffprobe")
        .args(["-of", "json", "-show_streams", "-i"])
        .arg(path)
        .output()
        .map_err(|e| spawn_error("ffprobe", e))?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("moov atom not found") {
        return Err(ClipError::Incomplete);
    }
    if stderr.contains("Invalid data found") {
        return Err(ClipError::NotThreeSixty);
    }
    if !out.status.success() {
        return Err(ClipError::Other(stderr.trim().to_owned()));
    }
    let json: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| ClipError::Other(e.to_string()))?;
    let streams = json["streams"].as_array().map_or(&[][..], |v| v);

    let kind = |s: &Value, k: &str| s["codec_type"] == k;
    let index = |s: &Value| s["index"].as_u64().unwrap_or(0) as usize;
    let videos: Vec<&Value> = streams
        .iter()
        .filter(|s| kind(s, "video") && s["disposition"]["attached_pic"] != 1)
        .collect();
    let [top, bottom] = videos[..] else {
        return Err(ClipError::NotThreeSixty);
    };
    let size = |s: &Value, k: &str| s[k].as_u64().unwrap_or(0) as u32;
    let (w, h) = (size(top, "width"), size(top, "height"));
    if (w, h) != (size(bottom, "width"), size(bottom, "height")) {
        return Err(ClipError::NotThreeSixty);
    }
    let mode = Mode::from_size(w, h).ok_or(ClipError::UnsupportedMode { w, h })?;
    let fps = top["r_frame_rate"]
        .as_str()
        .and_then(|s| s.split_once('/'))
        .and_then(|(n, d)| Some((n.parse().ok()?, d.parse().ok()?)))
        .filter(|&(n, d): &(u32, u32)| n > 0 && d > 0)
        .ok_or_else(|| ClipError::Other("r_frame_rate".into()))?;
    let count = |s: &Value| s["nb_frames"].as_str().and_then(|n| n.parse::<u32>().ok());
    let frames = match (count(top), count(bottom)) {
        (Some(a), Some(b)) if a.min(b) > 0 => a.min(b),
        _ => return Err(ClipError::Incomplete),
    };
    Ok(ClipInfo {
        path: path.to_owned(),
        mode,
        fps,
        frames,
        video_streams: [index(top), index(bottom)],
        audio_stream: streams.iter().find(|s| kind(s, "audio")).map(index),
        gpmf_stream: streams
            .iter()
            .find(|s| s["codec_tag_string"] == "gpmd")
            .map(index),
        size: meta.len(),
        mtime: meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64),
    })
}
