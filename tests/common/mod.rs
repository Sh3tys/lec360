//! Faux clips `.360` fabriqués avec ffmpeg : aucune vidéo personnelle dans les tests.
#![allow(dead_code)]

pub mod window;

use lec360::export::{Codec, Event, Export, Job, Quality, start};
use lec360::framing::Shot;
use lec360::probe::probe;
use std::ops::Range;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Une couleur par face : gauche, avant, droite (piste du haut), dessous, arrière, dessus (piste du bas).
pub const FACE_RGB: [[u8; 3]; 6] = [
    [200, 40, 40],
    [90, 90, 90],
    [40, 200, 40],
    [40, 40, 200],
    [200, 200, 40],
    [40, 200, 200],
];
pub const FPS: f64 = 30000.0 / 1001.0;

pub fn ffmpeg(args: &[&str]) {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-nostdin"])
        .args(args)
        .output()
        .expect("ffmpeg est nécessaire pour les tests");
    assert!(
        out.status.success(),
        "ffmpeg {args:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Une piste : trois faces unies, un carré blanc dans le coin haut gauche de chacune,
/// et sur celle du milieu le numéro d'image en 6 cases noires ou blanches de 80 px.
fn track_filter(first_face: usize) -> String {
    let (side, face, h) = (1376, 1344, 1344);
    let hex = |c: [u8; 3]| format!("0x{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let x = [0, side, side + face];
    let w = [side, face, side];
    let mut f = Vec::new();
    for i in 0..3 {
        let c = hex(FACE_RGB[first_face + i]);
        f.push(format!("drawbox={}:0:{}:{h}:{c}:fill", x[i], w[i]));
        f.push(format!("drawbox={}:80:160:160:white:fill", x[i] + 80));
    }
    for bit in 0..6 {
        let bx = side + 432 + bit * 80;
        f.push(format!("drawbox={bx}:900:80:80:black:fill"));
        f.push(format!(
            "drawbox={bx}:900:80:80:white:fill:enable='mod(floor(n/{}),2)'",
            1 << bit
        ));
    }
    f.join(",")
}

pub struct Fake {
    pub frames: [u32; 2],
    pub audio: bool,
}

/// Deux pistes HEVC 4096x1344 à 30000/1001, pleine plage, et un son AAC, comme la GoPro MAX.
pub fn fake_360_with(dir: &Path, name: &str, fake: &Fake) -> PathBuf {
    // Un seul encodage à la fois : les tests tournent en parallèle et partagent les fichiers.
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let out = dir.join(name);
    if out.exists() {
        return out;
    }
    std::fs::create_dir_all(dir).unwrap();
    let tmp = dir.join(format!("{}-{name}.tmp", std::process::id()));
    let src = |first| {
        format!(
            "color=black:s=4096x1344:r=30000/1001,format=rgb24,{},scale=out_range=pc:out_color_matrix=bt709,format=yuvj420p",
            track_filter(first)
        )
    };
    let longest = fake.frames[0].max(fake.frames[1]);
    // Silence jusqu'à l'image 15, puis un son : de quoi contrôler que le son reste calé.
    let sine = format!(
        "sine=440:r=48000:d={},volume=0:enable='lt(t,{})'",
        longest as f64 / FPS,
        15.0 / FPS
    );
    let (top, bottom) = (src(0), src(3));
    let (n0, n1) = (fake.frames[0].to_string(), fake.frames[1].to_string());
    let mut args = vec!["-f", "lavfi", "-i", &top, "-f", "lavfi", "-i", &bottom];
    if fake.audio {
        args.extend(["-f", "lavfi", "-i", &sine]);
    }
    args.extend(["-map", "0:v"]);
    if fake.audio {
        args.extend(["-map", "2:a", "-c:a", "aac", "-ac", "2"]);
    }
    args.extend(["-map", "1:v", "-frames:v:0", &n0, "-frames:v:1", &n1]);
    args.extend(["-c:v", "libx265", "-preset", "ultrafast", "-crf", "12"]);
    args.extend(["-x265-params", "log-level=error:keyint=30:range=full"]);
    args.extend(["-colorspace", "bt709", "-color_range", "pc"]);
    args.extend(["-tag:v", "hvc1", "-f", "mp4"]);
    args.push(tmp.to_str().unwrap());
    ffmpeg(&args);
    std::fs::rename(&tmp, &out).unwrap();
    out
}

pub fn fake_360(dir: &Path, name: &str, frames: u32) -> PathBuf {
    fake_360_with(
        dir,
        name,
        &Fake {
            frames: [frames; 2],
            audio: true,
        },
    )
}

fn mp4_box(name: &[u8; 4], content: &[&[u8]]) -> Vec<u8> {
    let content = content.concat();
    let mut b = (content.len() as u32 + 8).to_be_bytes().to_vec();
    b.extend(name);
    b.extend(content);
    b
}

fn be32(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// Ajoute une piste `gpmd` avec l'orientation de chaque image, comme la caméra (ffmpeg ne sait pas
/// la créer). `world_from_cam` : repère x droite, y bas, z devant.
pub fn add_motion(source: &Path, out: &Path, world_from_cam: &[glam::Quat]) {
    let block = |key: &[u8; 4], kind: u8, size: u8, data: Vec<u8>| {
        let mut b = key.to_vec();
        b.extend([kind, size]);
        b.extend(((data.len() / size as usize) as u16).to_be_bytes());
        b.extend(&data);
        b.resize(b.len().next_multiple_of(4), 0);
        b
    };
    let shorts = |v: &[f32]| -> Vec<u8> {
        v.iter()
            .flat_map(|x| ((x * 32767.0).round() as i16).to_be_bytes())
            .collect()
    };
    let (mut cori, mut grav) = (Vec::new(), Vec::new());
    for q in world_from_cam {
        let c = q.conjugate();
        cori.extend(shorts(&[c.w, c.x, c.y, c.z]));
        grav.extend(shorts(&(c * Vec3::Y).to_array()));
    }
    let strm = |b| block(b"STRM", 0, 1, b);
    let streams = [
        strm(block(b"CORI", b's', 8, cori)),
        strm(block(b"GRAV", b's', 6, grav)),
    ];
    let telemetry = block(b"DEVC", 0, 1, streams.concat());

    let mut file = std::fs::read(source).unwrap();
    let (mut at, mut moov) = (0, None);
    while at < file.len() {
        let size = u32::from_be_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        if &file[at + 4..at + 8] == b"moov" {
            moov = Some((at, size));
        }
        at += size;
    }
    // ffmpeg écrit l'index à la fin : on le reprend, et les données se glissent devant.
    let (start, size) = moov.expect("moov");
    assert_eq!(start + size, file.len());
    let mut index = file.split_off(start)[8..].to_vec();
    let offset = file.len() as u32 + 8;
    file.extend(mp4_box(b"mdat", &[&telemetry]));

    let (id, ms) = (99, 1000);
    let unity = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    let tkhd = [
        be32(&[3, 0, 0, id, 0, ms, 0, 0, 0, 0]),
        be32(&unity),
        be32(&[0, 0]),
    ]
    .concat();
    let entry = mp4_box(b"gpmd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &be32(&[0])]);
    let stbl = mp4_box(
        b"stbl",
        &[
            &mp4_box(b"stsd", &[&be32(&[0, 1]), &entry]),
            &mp4_box(b"stts", &[&be32(&[0, 1, 1, ms])]),
            &mp4_box(b"stsc", &[&be32(&[0, 1, 1, 1, 1])]),
            &mp4_box(b"stsz", &[&be32(&[0, 0, 1, telemetry.len() as u32])]),
            &mp4_box(b"stco", &[&be32(&[0, 1, offset])]),
        ],
    );
    let url = mp4_box(b"url ", &[&be32(&[1])]);
    let dinf = mp4_box(b"dinf", &[&mp4_box(b"dref", &[&be32(&[0, 1]), &url])]);
    let mdia = mp4_box(
        b"mdia",
        &[
            &mp4_box(b"mdhd", &[&be32(&[0, 0, 0, 1000, ms, 0x55c4_0000])]),
            &mp4_box(
                b"hdlr",
                &[&be32(&[0, 0]), b"meta", &be32(&[0, 0, 0]), b"GoPro MET\0"],
            ),
            &mp4_box(b"minf", &[&mp4_box(b"nmhd", &[&be32(&[0])]), &dinf, &stbl]),
        ],
    );
    index.extend(mp4_box(b"trak", &[&mp4_box(b"tkhd", &[&tkhd]), &mdia]));
    file.extend(mp4_box(b"moov", &[&index]));
    std::fs::write(out, file).unwrap();
}

pub fn add_mark(source: &Path, out: &Path, ms: u32) {
    let mark = mp4_box(b"udta", &[&mp4_box(b"HMMT", &[&be32(&[1, ms])])]);
    let mut file = std::fs::read(source).unwrap();
    // ffmpeg écrit l'index à la fin : il suffit de l'allonger.
    let at = file.windows(4).rposition(|w| w == b"moov").unwrap() - 4;
    let size = (file.len() - at + mark.len()) as u32;
    file[at..at + 4].copy_from_slice(&size.to_be_bytes());
    file.extend(mark);
    std::fs::write(out, file).unwrap();
}

/// Dossier conservé entre deux lancements : l'encodage des faux clips n'est fait qu'une fois.
pub fn shared_dir() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("clips-v3")
}

pub fn clip30() -> PathBuf {
    fake_360(&shared_dir(), "clip30.360", 30)
}

/// Trente secondes : un ordinateur lent a le temps d'agir avant la fin de la lecture.
pub fn long_clip() -> PathBuf {
    static LOCK: Mutex<()> = Mutex::new(());
    let short = fake_360(&shared_dir(), "clip90.360", 90);
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let out = shared_dir().join("long30.360");
    if !out.exists() {
        let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
        let (from, to) = (short.to_str().unwrap(), tmp.to_str().unwrap());
        let copy = ["-stream_loop", "9", "-i", from, "-map", "0", "-c", "copy"];
        ffmpeg(&[&copy[..], &["-tag:v", "hvc1", "-f", "mp4", to]].concat());
        std::fs::rename(&tmp, &out).unwrap();
    }
    out
}

/// Comme `clip30`, mais filmé caméra tête en bas : l'horizon doit la redresser.
pub fn upside_down30() -> PathBuf {
    static LOCK: Mutex<()> = Mutex::new(());
    let plain = clip30();
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let out = shared_dir().join("envers30.360");
    if !out.exists() {
        let tmp = out.with_extension(format!("{}.tmp", std::process::id()));
        let half_turn = glam::Quat::from_rotation_z(std::f32::consts::PI);
        add_motion(&plain, &tmp, &[half_turn; 30]);
        std::fs::rename(&tmp, &out).unwrap();
    }
    out
}

pub fn ffprobe(file: &Path, stream: &str, entry: &str) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", stream])
        .args(["-show_entries", entry, "-of", "csv=p=0"])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Copie de `clip` où ces images sont illisibles, comme après une erreur de la carte mémoire.
pub fn damaged(clip: &Path, name: &str, tracks: &[usize], frames: Range<usize>) -> PathBuf {
    let streams = probe(clip).unwrap().video_streams;
    let mut data = std::fs::read(clip).unwrap();
    for track in tracks {
        let packets = ffprobe(clip, &streams[*track].to_string(), "packet=size,pos");
        for packet in packets.lines().skip(frames.start).take(frames.len()) {
            let (size, at) = packet.trim_end_matches(',').split_once(',').unwrap();
            let (size, at): (usize, usize) = (size.parse().unwrap(), at.parse().unwrap());
            data[at..at + size].fill(0);
        }
    }
    let out = fresh_dir(&format!("abime-{name}")).join("clip.360");
    std::fs::write(&out, data).unwrap();
    out
}

pub const SMALL: (u32, u32) = (640, 360);

pub fn job(clip: &Path, dir: &Path, trim: (u32, u32)) -> Job {
    let clip = probe(clip).unwrap();
    Job {
        shot: Shot {
            trim,
            ..Shot::new(clip.frames)
        },
        clip,
        track: None,
        short_side: SMALL.1,
        codec: Codec::H264,
        quality: Quality::Standard,
        dir: dir.to_owned(),
        name: "sortie".into(),
    }
}

pub fn last_event(export: &Export) -> Event {
    loop {
        let event = export.events.recv_timeout(Duration::from_secs(60));
        match event.expect("export bloqué") {
            Event::Progress { .. } => {}
            end => return end,
        }
    }
}

pub fn finish(job: Job) -> Event {
    last_event(&start(job))
}

/// Met ce faux ffmpeg devant le vrai, et rend son dossier. Pour un test seul dans son programme.
pub fn fake_ffmpeg(name: &str, script: &str) -> PathBuf {
    let dir = fresh_dir(name);
    let file = dir.join("ffmpeg");
    std::fs::write(&file, script).unwrap();
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    // SAFETY : seul test de ce programme, personne d'autre ne lit l'environnement en même temps.
    unsafe { std::env::set_var("PATH", format!("{}:{path}", dir.display())) };
    dir
}

pub fn listing(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// Numéros d'image peints dans la piste du haut et dans celle du bas d'une image RGBA empilée.
pub fn burnt_numbers(image: &[u8], width: usize) -> [u32; 2] {
    [0, 1344].map(|top| {
        (0..6).fold(0, |n, bit| {
            let (x, y) = (1376 + 432 + bit * 80 + 40, top + 940);
            n | ((image[(y * width + x) * 4] > 127) as u32) << bit
        })
    })
}

/// Décoder du 5.6K occupe le PC : au plus quatre lecteurs à la fois, les autres tests attendent.
/// Un seul quand le processeur dessine aussi, comme sur GitHub.
pub struct Slot;
static BUSY: (Mutex<u32>, Condvar) = (Mutex::new(0), Condvar::new());

pub fn slot() -> Slot {
    let software = std::env::var_os("LIBGL_ALWAYS_SOFTWARE").is_some();
    let most = if software { 1 } else { 4 };
    let busy = BUSY.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut busy = BUSY
        .1
        .wait_while(busy, |n| *n >= most)
        .unwrap_or_else(|e| e.into_inner());
    *busy += 1;
    Slot
}

impl Drop for Slot {
    fn drop(&mut self) {
        *BUSY.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        BUSY.1.notify_one();
    }
}

pub fn fresh_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

use glam::Vec3;

pub const W: usize = 4096;
pub const H: usize = 2688;

/// Direction (x droite, y bas, z devant) vue par un pixel de l'image empilée. Écrit séparément du
/// shader : c'est la référence contre laquelle il est contrôlé.
pub fn px_to_dir(x: f32, y: f32) -> Vec3 {
    let (side, face, half) = (1376.0, 1344.0, 656.65);
    let bottom = y >= face;
    let v = ((if bottom { y - face } else { y }) / face * 2.0 - 1.0) * std::f32::consts::FRAC_PI_4;
    let (cell, lx) = match x {
        x if x < side => (0, x),
        x if x < side + face => (1, x - side),
        x => (2, x - side - face),
    };
    let u = match cell {
        1 => lx / face * 2.0 - 1.0,
        _ if lx < side / 2.0 => lx / half - 1.0,
        _ => 1.0 - (side - lx) / half,
    } * std::f32::consts::FRAC_PI_4;
    let (a, b) = (u.tan(), v.tan());
    match (bottom, cell) {
        (false, 0) => Vec3::new(-1.0, b, a),
        (false, 1) => Vec3::new(a, b, 1.0),
        (false, _) => Vec3::new(1.0, b, -a),
        (true, 0) => Vec3::new(-b, 1.0, -a),
        (true, 1) => Vec3::new(-b, -a, -1.0),
        (true, _) => Vec3::new(-b, -1.0, a),
    }
    .normalize()
}

/// Objectif qui a filmé ce pixel : `true` = avant.
fn is_front(x: usize, y: usize) -> bool {
    let first_half = |lx: usize| lx < 688;
    match (y >= 1344, x) {
        (false, x) if x < 1376 => !first_half(x),
        (false, x) if x < 2720 => true,
        (false, x) => first_half(x - 2720),
        (true, x) if x < 1376 => first_half(x),
        (true, x) if x < 2720 => false,
        (true, x) => !first_half(x - 2720),
    }
}

/// Image empilée 4096x2688 RGBA, peinte d'après la direction et l'objectif (vrai = avant).
pub fn paint(colour: impl Fn(Vec3, bool) -> [f32; 3] + Sync) -> Vec<u8> {
    let mut out = vec![255u8; W * H * 4];
    std::thread::scope(|s| {
        for (i, rows) in out.chunks_mut(W * 4 * 168).enumerate() {
            let colour = &colour;
            s.spawn(move || {
                for (j, px) in rows.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    let (x, y) = (j % W, i * 168 + j / W);
                    let c = colour(px_to_dir(x as f32 + 0.5, y as f32 + 0.5), is_front(x, y));
                    for k in 0..3 {
                        px[k] = (c[k] * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                }
            });
        }
    });
    out
}

/// Motif lisse, sans aucune symétrie : une face tournée, inversée ou décalée se voit tout de suite.
pub fn pattern(d: Vec3) -> [f32; 3] {
    [
        0.5 + 0.25 * (9.0 * d.x + 1.0).sin() + 0.15 * (5.0 * d.y).cos(),
        0.5 + 0.25 * (8.0 * d.y + 0.4).sin() + 0.15 * (7.0 * d.z - 0.7).sin(),
        0.5 + 0.25 * (7.0 * d.z + 2.0).sin() + 0.15 * (6.0 * d.x + d.y).cos(),
    ]
}

/// bt709 pleine plage 4:2:0, couleur prise à l'aplomb des colonnes paires, comme la caméra.
pub fn to_yuv420(rgba: &[u8]) -> Vec<u8> {
    let at = |x: usize, y: usize| {
        let i = (y * W + x) * 4;
        [rgba[i] as f32, rgba[i + 1] as f32, rgba[i + 2] as f32]
    };
    let luma = |[r, g, b]: [f32; 3]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let mut out = Vec::with_capacity(W * H * 3 / 2);
    for y in 0..H {
        out.extend((0..W).map(|x| luma(at(x, y)).round() as u8));
    }
    for (channel, scale) in [(2, 1.8556), (0, 1.5748)] {
        for y in (0..H).step_by(2) {
            out.extend((0..W).step_by(2).map(|x| {
                let c = |y| (at(x, y)[channel] - luma(at(x, y))) / scale;
                (128.0 + (c(y) + c(y + 1)) / 2.0).round() as u8
            }));
        }
    }
    out
}

/// Écart moyen et maximal entre deux images RGBA, sur R, V, B.
pub fn difference(a: &[u8], b: &[u8]) -> (f64, u8) {
    assert_eq!(a.len(), b.len());
    let gaps = a.iter().zip(b).enumerate().filter(|(i, _)| i % 4 != 3);
    let (mut sum, mut max, mut n) = (0u64, 0u8, 0u64);
    for (_, (a, b)) in gaps {
        let d = a.abs_diff(*b);
        sum += d as u64;
        max = max.max(d);
        n += 1;
    }
    (sum as f64 / n as f64, max)
}

pub fn ssim(a: &[u8], b: &[u8], (w, h): (u32, u32)) -> f64 {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = fresh_dir(&format!("ssim{n}"));
    let (pa, pb) = (dir.join("a"), dir.join("b"));
    std::fs::write(&pa, a).unwrap();
    std::fs::write(&pb, b).unwrap();
    let size = format!("{w}x{h}");
    let raw = ["-f", "rawvideo", "-pix_fmt", "rgba", "-s", &size, "-i"];
    let out = Command::new("ffmpeg")
        .args(["-v", "info", "-nostdin"])
        .args(raw)
        .arg(&pa)
        .args(raw)
        .arg(&pb)
        .args(["-lavfi", "ssim", "-f", "null", "-"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr).into_owned();
    let all = log.split("All:").nth(1).unwrap_or_else(|| panic!("{log}"));
    all.split_whitespace().next().unwrap().parse().unwrap()
}

use glam::{EulerRot, Quat, Vec2};

/// Couleurs de la veste et du pantalon.
pub type Clothes = [[f32; 3]; 2];
pub const RED: Clothes = [[0.75, 0.12, 0.10], [0.13, 0.16, 0.30]];
pub const YELLOW: Clothes = [[0.95, 0.80, 0.15], [0.35, 0.35, 0.38]];
pub const BLUE: Clothes = [[0.10, 0.35, 0.75], [0.10, 0.10, 0.12]];

#[derive(Clone, Copy)]
pub struct Someone {
    /// Cap et hauteur du milieu du corps, en degrés.
    pub at: [f32; 2],
    /// Taille apparente, en degrés.
    pub tall: f32,
    pub clothes: Clothes,
    /// Écart des jambes, de 0 à 1.
    pub stride: f32,
}

pub fn turned([yaw, pitch]: [f32; 2]) -> Quat {
    Quat::from_euler(EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), 0.0)
}

impl Someone {
    fn colour(&self, d: Vec3) -> Option<Vec3> {
        let d = turned(self.at).conjugate() * d;
        let p = d.truncate() / d.z / (self.tall / 2.0).to_radians().tan();
        (d.z > 0.0 && p.abs().max_element() < 1.0).then(|| figure(p, self))?
    }
}

/// Personnage debout, `p` de -1 à 1, y vers le bas.
fn figure(p: Vec2, who: &Someone) -> Option<Vec3> {
    let [jacket, trousers] = who.clothes.map(Vec3::from);
    let (v, s) = (Vec2::new, who.stride);
    let limb = |a: Vec2, b: Vec2, r0: f32, r1: f32| {
        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        let (axis, r) = (a.lerp(b, t), r0 + (r1 - r0) * t);
        let side = (p.x - axis.x) / r;
        (p.distance(axis) < r).then_some(1.0 - 0.35 * (side * 0.8 + 0.4).max(0.0))
    };
    let skin = Vec3::new(0.87, 0.67, 0.55);
    if let Some(k) = limb(v(0.0, -0.93), v(0.0, -0.90), 0.075, 0.085).filter(|_| p.y < -0.88) {
        return Some(Vec3::new(0.25, 0.16, 0.10) * k);
    }
    if let Some(k) = limb(v(0.0, -0.88), v(0.0, -0.80), 0.082, 0.062) {
        let eye = [-0.03, 0.03]
            .iter()
            .any(|x| p.distance(v(*x, -0.86)) < 0.011);
        return Some(if eye { Vec3::splat(0.1) } else { skin } * k);
    }
    if let Some(k) = limb(v(0.0, -0.78), v(0.0, -0.70), 0.035, 0.045) {
        return Some(skin * k * 0.85);
    }
    for side in [-1.0, 1.0] {
        let (elbow, hand) = (
            v(side * 0.215, -0.33),
            v(side * (0.23 + s * 0.05), -0.02 - s * 0.03),
        );
        if let Some(k) = limb(hand, hand + v(0.0, 0.05), 0.032, 0.028) {
            return Some(skin * k);
        }
        let upper = limb(v(side * 0.17, -0.62), elbow, 0.055, 0.045);
        if let Some(k) = upper.or(limb(elbow, hand, 0.045, 0.034)) {
            return Some(jacket * k * 0.88);
        }
    }
    let half = |side: f32| limb(v(side * 0.07, -0.62), v(side * 0.05, -0.15), 0.115, 0.095);
    if let Some(k) = half(-1.0).or(half(1.0)) {
        let zip = p.x.abs() < 0.007;
        return Some(if zip { Vec3::splat(0.2) } else { jacket } * k);
    }
    for side in [-1.0, 1.0] {
        let foot = v(side * (0.085 + 0.09 * s), 0.93);
        if let Some(k) = limb(foot, foot + v(side * 0.05, 0.02), 0.038, 0.034) {
            return Some(Vec3::new(0.13, 0.12, 0.12) * k);
        }
        let knee = v(side * (0.08 + 0.06 * s), 0.42);
        let thigh = limb(v(side * 0.065, -0.08), knee, 0.092, 0.066);
        if let Some(k) = thigh.or(limb(knee, foot - v(0.0, 0.04), 0.064, 0.045)) {
            return Some(trousers * k);
        }
    }
    None
}

fn meadow(d: Vec3, people: &[Someone], things: impl Fn(Vec3) -> Option<Vec3>) -> [f32; 3] {
    let back = || match d.y > 0.0 {
        true => {
            let (x, y) = (
                (d.x / (d.y + 0.05) * 9.0).sin(),
                (d.z / (d.y + 0.05) * 7.0).sin(),
            );
            Vec3::new(0.45, 0.52, 0.36) * (0.85 + 0.15 * x * y)
        }
        false => Vec3::new(0.62, 0.76, 0.92) * (1.0 + 0.3 * d.y),
    };
    let someone = || people.iter().find_map(|p| p.colour(d));
    things(d).or_else(someone).unwrap_or_else(back).to_array()
}

/// Image d'une prairie avec ces personnages, comme la caméra l'enregistre : plans Y, Cb, Cr.
pub fn scene(
    level_from_cam: Quat,
    people: &[Someone],
    things: impl Fn(Vec3) -> Option<Vec3> + Sync,
) -> Vec<u8> {
    let at = |x: usize, y: usize| {
        let d = level_from_cam * px_to_dir(x as f32 + 0.5, y as f32 + 0.5);
        Vec3::from(meadow(d, people, &things)).clamp(Vec3::ZERO, Vec3::ONE) * 255.0
    };
    let luma = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let mut out = vec![0; W * H * 3 / 2];
    let (light, colour) = out.split_at_mut(W * H);
    let (blue, red) = colour.split_at_mut(W * H / 4);
    // Seize bandes, chacune dans son fil ; la couleur est lue une fois pour quatre pixels.
    let rows = H / 16;
    std::thread::scope(|s| {
        let bands = light
            .chunks_mut(W * rows)
            .zip(blue.chunks_mut(W / 2 * rows / 2));
        for (i, ((light, blue), red)) in bands.zip(red.chunks_mut(W / 2 * rows / 2)).enumerate() {
            let at = &at;
            s.spawn(move || {
                for (j, y) in light.iter_mut().enumerate() {
                    let c = at(j % W, i * rows + j / W);
                    let l = luma(c);
                    *y = l.round() as u8;
                    if (j / W).is_multiple_of(2) && (j % W).is_multiple_of(2) {
                        let k = j / W / 2 * (W / 2) + j % W / 2;
                        blue[k] = (128.0 + (c.z - l) / 1.8556).round() as u8;
                        red[k] = (128.0 + (c.x - l) / 1.5748).round() as u8;
                    }
                }
            });
        }
    });
    out
}

/// Où se tient la personne en bleu du clip `walk`, dans le monde.
pub const STANDING: [f32; 2] = [15.0, -3.0];

/// Images du clip `walk` : trois secondes.
pub const WALK: u32 = 90;

/// Le marcheur en rouge du clip `walk`, à l'image `frame`, dans le monde.
pub fn walker(frame: u32) -> Someone {
    // Une image sur trois est différente : c'est le rythme du suivi, et bien plus vite dessiné.
    let step = (frame / 3) as f32;
    Someone {
        at: [step * 1.5 - 20.0, -4.0],
        tall: 26.0,
        clothes: RED,
        stride: (step * 0.8).sin().abs(),
    }
}

pub fn walk_turn(frame: u32) -> Quat {
    turned([(frame / 3) as f32 * -2.0, 0.0])
}

/// Quelqu'un en rouge passe devant une personne en bleu, pendant que la caméra tourne.
pub fn walk() -> PathBuf {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let out = shared_dir().join("marche.360");
    if out.exists() {
        return out;
    }
    std::fs::create_dir_all(shared_dir()).unwrap();
    let own = |name: &str| shared_dir().join(format!("{}-{name}", std::process::id()));
    let (plain, tmp) = (own("marche.mp4"), own("marche.tmp"));
    let split = "[0:v]split[a][b];[a]crop=4096:1344:0:0[t];[b]crop=4096:1344:0:1344[u]";
    let mut encoder = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "yuvj420p",
        ])
        .args(["-s", "4096x2688", "-r", "30000/1001", "-i", "pipe:0"])
        .args(["-f", "lavfi", "-i", "sine=440:r=48000:d=3"])
        .args([
            "-filter_complex",
            split,
            "-map",
            "[t]",
            "-map",
            "1:a",
            "-map",
            "[u]",
        ])
        .args([
            "-c:a",
            "aac",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-crf",
            "18",
        ])
        .args(["-x265-params", "log-level=error:keyint=30:range=full"])
        .args([
            "-colorspace",
            "bt709",
            "-color_range",
            "pc",
            "-tag:v",
            "hvc1",
        ])
        .arg(&plain)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = encoder.stdin.take().unwrap();
    for frame in (0..WALK).step_by(3) {
        let still = Someone {
            at: STANDING,
            tall: 20.0,
            clothes: BLUE,
            stride: 0.2,
        };
        let image = scene(walk_turn(frame), &[walker(frame), still], |_| None);
        for _ in 0..3 {
            std::io::Write::write_all(&mut input, &image).unwrap();
        }
    }
    drop(input);
    assert!(encoder.wait().unwrap().success());
    let turns: Vec<_> = (0..WALK).map(walk_turn).collect();
    add_motion(&plain, &tmp, &turns);
    std::fs::remove_file(&plain).unwrap();
    std::fs::rename(&tmp, &out).unwrap();
    out
}
