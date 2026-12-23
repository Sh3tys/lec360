//! Export vidéo : ffmpeg décode, notre rendu recadre chaque image, ffmpeg encode.

use crate::folder::numbered;
use crate::framing::Shot;
use crate::gl_offscreen::Offscreen;
use crate::orientation::Track;
use crate::probe::{ClipInfo, tool};
use crate::render::{Renderer, Source, Target};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Codec {
    H264,
    H265,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Light,
    Standard,
    High,
    Max,
}

/// Images remplacées au plus à la fin, deux secondes : au-delà, c'est la carte qui a été retirée.
const LOST_AT_END: u32 = 60;

pub struct Job {
    pub clip: ClipInfo,
    pub shot: Shot,
    pub track: Option<Arc<Track>>,
    /// Petit côté de l'image, en pixels : 1080 en 9:16 donne 1080x1920.
    pub short_side: u32,
    pub codec: Codec,
    pub quality: Quality,
    pub dir: PathBuf,
    /// Sans extension. Un numéro est ajouté plutôt que d'écraser un fichier.
    pub name: String,
}

#[derive(Debug)]
pub enum Event {
    Progress {
        done: u32,
        total: u32,
    },
    Finished {
        file: PathBuf,
        /// Des images illisibles ont été remplacées par leurs voisines.
        repaired: bool,
    },
    Failed(Problem),
    Cancelled,
}

#[derive(Debug)]
pub enum Problem {
    Folder(String),
    DiskFull,
    /// Une clé USB en FAT32 refuse les fichiers de plus de 4 Go.
    TooLarge,
    Source(String),
    NoEncoder,
    ToolMissing,
    Other(String),
}

/// Export en cours. L'abandonner l'annule et efface le fichier commencé.
pub struct Export {
    pub events: Receiver<Event>,
    tools: Arc<Tools>,
}

impl Export {
    pub fn cancel(&self) {
        self.tools.cancel();
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        self.cancel();
        // Le temps de tout arrêter, sans retenir longtemps la fenêtre.
        let limit = Instant::now() + Duration::from_secs(2);
        let left = || limit.saturating_duration_since(Instant::now());
        while let Ok(Event::Progress { .. }) = self.events.recv_timeout(left()) {}
        self.tools.discard();
    }
}

pub fn start(job: Job) -> Export {
    let (tx, events) = channel();
    let tools = Arc::new(Tools::default());
    let export = Export {
        events,
        tools: tools.clone(),
    };
    thread::spawn(move || {
        let end = match run(&job, &tx, &tools) {
            Ok((file, repaired)) => Event::Finished { file, repaired },
            Err(_) if tools.cancelled.load(Relaxed) => Event::Cancelled,
            Err(problem) => Event::Failed(problem),
        };
        let _ = tx.send(end);
    });
    export
}

#[derive(Default)]
struct Tools {
    cancelled: AtomicBool,
    running: Mutex<Vec<Child>>,
    /// Fichier commencé.
    part: Mutex<Option<PathBuf>>,
}

struct Tool {
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    log: JoinHandle<String>,
}

impl Tools {
    fn cancel(&self) {
        self.cancelled.store(true, Relaxed);
        self.kill();
    }

    /// Efface le fichier commencé, s'il existe encore. Une seule fois : l'export suivant peut porter
    /// le même nom.
    fn discard(&self) {
        if let Some(part) = self.part.lock().unwrap().take() {
            let _ = std::fs::remove_file(part);
        }
    }

    fn kill(&self) {
        for tool in self.running.lock().unwrap().iter_mut() {
            let _ = tool.kill();
        }
    }

    fn spawn(&self, mut command: Command) -> Result<Tool, Problem> {
        let mut running = self.running.lock().unwrap();
        // Sous le verrou : un programme lancé pendant l'annulation lui échapperait.
        if self.cancelled.load(Relaxed) {
            return Err(Problem::Other(String::new()));
        }
        let mut child = command
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| match e.kind() {
                ErrorKind::NotFound => Problem::ToolMissing,
                _ => Problem::Other(e.to_string()),
            })?;
        let stderr = child.stderr.take();
        let tool = Tool {
            stdin: child.stdin.take(),
            stdout: child.stdout.take(),
            log: thread::spawn(|| read_log(stderr)),
        };
        running.push(child);
        Ok(tool)
    }

    /// Attend la fin des programmes. Rend leurs messages, et si le dernier lancé a réussi.
    fn finish<const N: usize>(&self, tools: [Tool; N]) -> ([String; N], bool) {
        // D'abord les messages, qui finissent avec le programme : on peut l'arrêter jusque-là.
        let logs = tools.map(|tool| tool.log.join().unwrap_or_default());
        let ended = std::mem::take(&mut *self.running.lock().unwrap());
        let last_is_ok = ended.into_iter().fold(false, |_, mut child| {
            child.wait().is_ok_and(|status| status.success())
        });
        (logs, last_is_ok)
    }
}

fn run(job: &Job, events: &Sender<Event>, tools: &Tools) -> Result<(PathBuf, bool), Problem> {
    let folder = |e: io::Error| Problem::Folder(e.to_string());
    let free = || numbered(&job.dir, &job.name, "mp4").filter(|p| !p.exists());
    // Créé ici, jamais repris : en cas d'échec, on n'efface que notre propre fichier.
    let part = free()
        .map(|out| out.with_extension("mp4.part"))
        .find_map(|part| match File::create_new(&part) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => None,
            created => Some(created.map(|_| part)),
        })
        .unwrap()
        .map_err(folder)?;
    *tools.part.lock().unwrap() = Some(part.clone());
    let result = encode(job, &part, events, tools).and_then(|repaired| {
        let out = free().next().unwrap();
        std::fs::rename(&part, &out).map_err(folder)?;
        Ok((out, repaired))
    });
    tools.discard();
    result
}

/// Un encodeur annoncé par ffmpeg ne marche pas forcément sur ce PC : on l'essaie vraiment. Et même
/// après cet essai, une carte graphique déjà prise peut refuser la vidéo : on passe au suivant.
fn encode(job: &Job, part: &Path, events: &Sender<Event>, tools: &Tools) -> Result<bool, Problem> {
    let size = job.shot.aspect.size(job.short_side as f32);
    let mut problem = Problem::NoEncoder;
    for encoder in encoders(job.codec, job.quality, size) {
        if !encoder.works(size, tools)? {
            continue;
        }
        match encode_with(&encoder, job, size, part, events, tools) {
            Err(Problem::Other(log)) => problem = Problem::Other(log),
            end => return end,
        }
    }
    Err(problem)
}

fn encode_with(
    encoder: &Encoder,
    job: &Job,
    size: (u32, u32),
    part: &Path,
    events: &Sender<Event>,
    tools: &Tools,
) -> Result<bool, Problem> {
    let (start, end) = job.shot.trim;
    let total = end - start + 1;
    let rate = job.clip.rate();
    let sound = job.clip.audio_stream.map(|stream| Sound {
        file: &job.clip.path,
        stream,
        start: start as f64 / rate,
        duration: total as f64 / rate,
    });
    let mut decoder = tools.spawn(decode_command(&job.clip, start, total, 1, false))?;
    let mut encoder = tools.spawn(encoder.command(size, job.clip.fps, sound, part))?;
    let input = decoder.stdout.take().unwrap();
    let output = encoder.stdin.take().unwrap();
    let result = render(job, size, input, output, events);
    if result.is_err() {
        tools.kill();
    }
    let ([decoder_log, encoder_log], finished) = tools.finish([decoder, encoder]);
    match result {
        // Sur un clip sain, le décodeur ne dit rien.
        Ok(()) if finished => Ok(!decoder_log.is_empty()),
        Err(Stop::Source) => Err(Problem::Source(decoder_log)),
        Err(Stop::Graphics(e)) => Err(Problem::Other(e)),
        _ => Err(unwritten(encoder_log)),
    }
}

fn unwritten(log: String) -> Problem {
    match log {
        _ if log.contains("No space left") => Problem::DiskFull,
        _ if log.contains("File too large") => Problem::TooLarge,
        _ => Problem::Other(log),
    }
}

enum Stop {
    Source,
    Encoder,
    Graphics(String),
}

fn render(
    job: &Job,
    size: (u32, u32),
    mut input: ChildStdout,
    mut output: ChildStdin,
    events: &Sender<Event>,
) -> Result<(), Stop> {
    let (start, end) = job.shot.trim;
    let total = end - start + 1;
    let layout = job.clip.mode.layout();
    let source_len = (layout.track_w * layout.track_h * 3) as usize;
    let output_len = (size.0 * size.1 * 4) as usize;

    // Les tampons usagés reviennent par le second canal : pas de mémoire neuve à chaque image.
    let (full, decoded) = sync_channel::<Option<Vec<u8>>>(2);
    let (used, empty) = channel::<Vec<u8>>();
    thread::spawn(move || {
        for _ in 0..total {
            let mut image = empty.try_recv().unwrap_or_else(|_| vec![0; source_len]);
            let image = input.read_exact(&mut image).is_ok().then_some(image);
            let last = image.is_none();
            if full.send(image).is_err() || last {
                break;
            }
        }
    });
    let (rendered, to_write) = sync_channel::<Vec<u8>>(2);
    let (written, blank) = channel::<Vec<u8>>();
    thread::spawn(move || {
        for image in to_write {
            if output.write_all(&image).is_err() {
                break;
            }
            let _ = written.send(image);
        }
    });

    let off = Offscreen::new().map_err(Stop::Graphics)?;
    let mut renderer = Renderer::new(off.gl().clone(), layout).map_err(Stop::Graphics)?;
    let target = Target::new(off.gl().clone(), size).map_err(Stop::Graphics)?;
    target.bind();
    for i in 0..total {
        let image = decoded.recv().ok().flatten().ok_or(Stop::Source)?;
        renderer.upload(Source::Yuv420(&image), start + i);
        let _ = used.send(image);
        let view = job.shot.view(job.track.as_deref(), start + i, None);
        renderer.draw(&view, size, false);
        let mut out = blank.try_recv().unwrap_or_else(|_| vec![0; output_len]);
        target.read_into(0, size, &mut out);
        rendered.send(out).map_err(|_| Stop::Encoder)?;
        let _ = events.send(Event::Progress { done: i + 1, total });
    }
    Ok(())
}

/// Début des messages d'un programme. Le reste est lu quand même : sinon il finirait par bloquer.
fn read_log(stderr: Option<impl Read>) -> String {
    let Some(mut stderr) = stderr else {
        return String::new();
    };
    let mut start = Vec::new();
    let _ = stderr.by_ref().take(4096).read_to_end(&mut start);
    let _ = io::copy(&mut stderr, &mut io::sink());
    String::from_utf8_lossy(&start).trim().to_owned()
}

/// Les deux pistes empilées : `count` images à partir de `start`, une sur `every`. `card` : décodées
/// par la carte graphique si possible.
pub(crate) fn decode_command(
    clip: &ClipInfo,
    start: u32,
    count: u32,
    every: u32,
    card: bool,
) -> Command {
    // Un quart d'image avant : l'arrondi des horodatages ne peut pas en sauter une.
    let at = (start as f64 - 0.25).max(0.0) / clip.rate();
    let [top, bottom] = clip.video_streams;
    let (num, den) = clip.fps;
    // Chaque image prend la place que donne son horodatage. Une image illisible est remplacée par la
    // précédente, sinon une seule ferait perdre tout l'export. Avant `vstack` : ensuite, ffmpeg 6
    // ne sait plus quand finit la dernière image, et la perd.
    let place = format!("fps={num}/{den}:start_time=0:round=near,select=not(mod(n\\,{every}))");
    let graph = format!(
        "[0:{top}]{place}[t];[0:{bottom}]{place}[b];[t][b]vstack,\
         tpad=stop_mode=clone:stop={LOST_AT_END},format=yuvj420p[v]"
    );
    let mut c = tool("ffmpeg");
    if card {
        c.args(["-hwaccel", "auto"]);
    }
    c.args(["-ss", &format!("{at:.6}"), "-i"])
        .arg(&clip.path)
        .args(["-filter_complex", &graph])
        .args(["-map", "[v]", "-fps_mode", "passthrough"])
        .args(["-frames:v", &count.to_string(), "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped());
    c
}

struct Sound<'a> {
    file: &'a Path,
    stream: usize,
    start: f64,
    duration: f64,
}

struct Encoder {
    device: Vec<String>,
    format: &'static str,
    args: Vec<String>,
}

fn encoders(codec: Codec, quality: Quality, (w, h): (u32, u32)) -> Vec<Encoder> {
    let level = match (codec, quality) {
        (Codec::H264, Quality::Light) => "26",
        (Codec::H264, Quality::Standard) => "21",
        (Codec::H264, Quality::High) => "17",
        (Codec::H265, Quality::Light) => "28",
        (Codec::H265, Quality::Standard) => "24",
        (Codec::H265, Quality::High) => "20",
        (_, Quality::Max) => "14",
    };
    let (nvidia, vaapi, apple, software) = match codec {
        Codec::H264 => ("h264_nvenc", "h264_vaapi", "h264_videotoolbox", "libx264"),
        Codec::H265 => ("hevc_nvenc", "hevc_vaapi", "hevc_videotoolbox", "libx265"),
    };
    let make = |device: Vec<String>, format, args: &[&str]| {
        let mut args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        if codec == Codec::H265 {
            args.extend(["-tag:v".into(), "hvc1".into()]);
        }
        Encoder {
            device,
            format,
            args,
        }
    };
    let software = ["-c:v", software, "-preset", "fast", "-crf", level];
    let software = make(vec![], "format=yuv420p", &software);
    if cfg!(target_os = "macos") {
        // Ici, 100 est la meilleure image.
        let level = match quality {
            Quality::Light => "45",
            Quality::Standard => "58",
            Quality::High => "70",
            Quality::Max => "85",
        };
        let apple = make(vec![], "format=nv12", &["-c:v", apple, "-q:v", level]);
        return vec![apple, software];
    }
    // Sans limite donnée, NVENC se bride si bas que toutes les qualités se valent. Celle-ci est large,
    // et le fichier reste d'un niveau que les appareils courants acceptent : 4.1 en 1080p, 5.1 en 4K.
    let bits = match codec {
        Codec::H264 => 30,
        Codec::H265 => 18,
    };
    let limit = (w * h * bits).to_string();
    let nvidia = [
        &["-c:v", nvidia, "-preset", "p5", "-tune", "hq", "-rc", "vbr"][..],
        &["-b:v", "0", "-maxrate", &limit, "-bufsize", &limit],
        &["-cq", level],
    ]
    .concat();
    let mut list = vec![make(vec![], "format=yuv420p", &nvidia)];
    let mut cards: Vec<PathBuf> = std::fs::read_dir("/dev/dri")
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.to_string_lossy().contains("renderD"))
        .collect();
    cards.sort();
    for card in cards {
        let device = vec!["-vaapi_device".into(), card.to_string_lossy().into_owned()];
        let args = ["-c:v", vaapi, "-rc_mode", "CQP", "-qp", level];
        list.push(make(device, "format=nv12,hwupload", &args));
    }
    list.push(software);
    list
}

impl Encoder {
    fn works(&self, (w, h): (u32, u32), tools: &Tools) -> Result<bool, Problem> {
        let mut c = tool("ffmpeg");
        c.args(&self.device)
            .args(["-f", "lavfi", "-i", &format!("color=gray:s={w}x{h}:r=30")])
            .args(["-frames:v", "3", "-vf", self.format])
            .args(&self.args)
            .args(["-f", "null", "-"]);
        Ok(tools.finish([tools.spawn(c)?]).1)
    }

    fn command(
        &self,
        (w, h): (u32, u32),
        fps: (u32, u32),
        sound: Option<Sound>,
        out: &Path,
    ) -> Command {
        let mut c = tool("ffmpeg");
        c.stdin(Stdio::piped())
            .args(&self.device)
            .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
            .args(["-s", &format!("{w}x{h}")])
            .args(["-framerate", &format!("{}/{}", fps.0, fps.1)])
            .args(["-i", "pipe:0"]);
        if let Some(s) = &sound {
            c.args(["-ss", &format!("{:.6}", s.start)])
                .args(["-t", &format!("{:.6}", s.duration), "-i"])
                .arg(s.file)
                .args(["-map", "0:v", "-map", &format!("1:{}", s.stream)])
                // Les repères posés avec la caméra seraient recopiés au mauvais endroit.
                .args(["-map_chapters", "-1"])
                .args(["-c:a", "aac", "-b:a", "192k"]);
        }
        // Les lecteurs vidéo attendent du bt709 en plage limitée.
        let convert = "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd,\
                       setparams=range=tv:colorspace=bt709:color_primaries=bt709:color_trc=bt709";
        c.args(["-vf", &format!("{convert},{}", self.format)])
            .args(&self.args)
            .args(["-g", "30", "-movflags", "+faststart", "-f", "mp4", "-y"])
            .arg(out);
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_usable_encoder_keeps_colours() {
        let (w, h) = (640, 360);
        let colours = [[90, 90, 90], [200, 40, 40], [40, 200, 40], [40, 40, 200]];
        let image: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let [r, g, b] = colours[(i % w * 4 / w) as usize];
                [r, g, b, 255]
            })
            .collect();
        let dir = std::env::temp_dir().join(format!("lec360-encodeurs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tools, mut tested) = (Tools::default(), Vec::new());
        for codec in [Codec::H264, Codec::H265] {
            for encoder in encoders(codec, Quality::Standard, (w, h)) {
                if !encoder.works((w, h), &tools).unwrap() {
                    continue;
                }
                let name = format!("{} {}", encoder.args[1], encoder.device.join(" "));
                let out = dir.join("essai.mp4");
                let command = encoder.command((w, h), (30, 1), None, &out);
                let mut started = tools.spawn(command).unwrap();
                let mut stdin = started.stdin.take().unwrap();
                for _ in 0..5 {
                    stdin.write_all(&image).unwrap();
                }
                drop(stdin);
                let ([log], finished) = tools.finish([started]);
                assert!(finished, "{name} : {log}");
                let info = Command::new("ffprobe")
                    .args(["-v", "error", "-count_frames", "-of", "csv=p=0"])
                    .args(["-show_entries", "stream=pix_fmt,color_range,color_space"])
                    .args(["-show_entries", "stream=color_transfer,color_primaries"])
                    .args(["-show_entries", "stream=nb_read_frames"])
                    .arg(&out)
                    .output()
                    .unwrap();
                let info = String::from_utf8(info.stdout).unwrap();
                assert_eq!(info.trim(), "yuv420p,tv,bt709,bt709,bt709,5", "{name}");
                let back = tool("ffmpeg")
                    .arg("-i")
                    .arg(&out)
                    .args(["-frames:v", "1", "-vf", "scale=flags=accurate_rnd"])
                    .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
                    .output()
                    .unwrap();
                for (k, want) in colours.iter().enumerate() {
                    let x = (k as u32 * 2 + 1) * w / 8;
                    let i = ((180 * w + x) * 4) as usize;
                    let got = &back.stdout[i..i + 3];
                    let gap = got
                        .iter()
                        .zip(want)
                        .map(|(a, b): (&u8, &u8)| a.abs_diff(*b));
                    assert!(gap.max().unwrap() <= 4, "{name} : {got:?} / {want:?}");
                }
                tested.push(name);
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        println!("encodeurs contrôlés : {tested:#?}");
        assert!(!tested.is_empty());
    }

    const QUALITIES: [Quality; 4] = [
        Quality::Light,
        Quality::Standard,
        Quality::High,
        Quality::Max,
    ];

    /// Sans limite donnée, NVENC bride le débit : toutes les qualités rendaient le même fichier.
    #[test]
    fn a_better_quality_keeps_more_detail() {
        let size = (1280, 720);
        // Un grain fin qui change à chaque image, comme de la neige : difficile à compresser.
        let mut seed = 1_u32;
        let mut grain = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = (120 + (seed >> 24) / 16) as u8;
            [v, v, v, 255]
        };
        let images: Vec<u8> = (0..size.0 * size.1 * 6).flat_map(|_| grain()).collect();
        let dir = std::env::temp_dir().join(format!("lec360-niveaux-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("essai.mp4");
        let (tools, mut tested) = (Tools::default(), 0);
        for codec in [Codec::H264, Codec::H265] {
            let lists = QUALITIES.map(|q| encoders(codec, q, size));
            for n in 0..lists[0].len() {
                if !lists[0][n].works(size, &tools).unwrap() {
                    continue;
                }
                let weights = lists.each_ref().map(|list| {
                    let command = list[n].command(size, (30, 1), None, &out);
                    let mut started = tools.spawn(command).unwrap();
                    let mut stdin = started.stdin.take().unwrap();
                    stdin.write_all(&images).unwrap();
                    drop(stdin);
                    let ([log], finished) = tools.finish([started]);
                    assert!(finished, "{log}");
                    std::fs::metadata(&out).unwrap().len() as f64
                });
                let name = &lists[0][n].args[1];
                println!("{name} : {weights:?}");
                for w in weights.windows(2) {
                    assert!(w[1] > w[0] * 1.15, "{name} : {weights:?}");
                }
                tested += 1;
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(tested > 0);
    }

    #[test]
    fn refused_files_are_explained() {
        let cause =
            |log: &str| unwritten(format!("[out#0/mp4 @ 0x55] Error writing trailer: {log}"));
        assert!(matches!(
            cause("No space left on device"),
            Problem::DiskFull
        ));
        assert!(matches!(cause("File too large"), Problem::TooLarge));
        assert!(matches!(cause("Input/output error"), Problem::Other(_)));
    }

    #[test]
    fn every_quality_gives_every_encoder_a_level() {
        for codec in [Codec::H264, Codec::H265] {
            let levels = QUALITIES.map(|q| {
                let list = encoders(codec, q, (1920, 1080));
                assert!(list.len() >= 2, "matériel et logiciel");
                // Celui d'Apple compte à l'envers des autres.
                let level = |e: &Encoder| -> Option<u32> {
                    let at = |a: &String| ["-cq", "-qp", "-crf"].contains(&a.as_str());
                    e.args[e.args.iter().position(at)? + 1].parse().ok()
                };
                list.iter().filter_map(level).collect::<Vec<_>>()
            });
            assert!(levels.windows(2).all(|w| w[0][0] > w[1][0]));
            assert!(levels.iter().all(|l| l.iter().all(|n| *n == l[0])));
        }
    }
}
