//! Lit l'orientation de la caméra dans la piste GPMF.
//!
//! Format : clé (4 octets), type, taille d'un élément, nombre (gros-boutiste), puis les données
//! complétées à 4 octets. Le type 0 est un conteneur.

use crate::probe::{ClipError, ClipInfo, spawn_error, tool};

#[derive(Debug, Default)]
pub struct RawOrientation {
    /// Quaternions w, x, y, z.
    pub cori: Vec<[f32; 4]>,
    pub grav: Vec<[f32; 3]>,
}

/// Ne panique jamais : des données coupées ou abîmées donnent ce qui a pu être lu.
pub fn parse(data: &[u8]) -> RawOrientation {
    let mut raw = RawOrientation::default();
    walk(data, 0, &mut raw);
    raw
}

fn walk(mut data: &[u8], depth: u8, raw: &mut RawOrientation) {
    while let Some((head, rest)) = data.split_first_chunk::<8>() {
        let [k0, k1, k2, k3, kind, size, n0, n1] = *head;
        let len = size as usize * u16::from_be_bytes([n0, n1]) as usize;
        let body = &rest[..len.min(rest.len())];
        match (&[k0, k1, k2, k3], kind) {
            // La GoPro n'emboîte que 2 conteneurs ; la borne protège la pile d'un fichier piégé.
            (_, 0) if depth < 8 => walk(body, depth + 1, raw),
            (b"CORI", b's') => raw.cori.extend(samples::<4>(body)),
            (b"GRAV", b's') => raw.grav.extend(samples::<3>(body)),
            _ => {}
        }
        data = rest.get(len.next_multiple_of(4)..).unwrap_or_default();
    }
}

fn samples<const N: usize>(body: &[u8]) -> impl Iterator<Item = [f32; N]> {
    body.chunks_exact(2 * N).map(|c| {
        std::array::from_fn(|i| i16::from_be_bytes([c[2 * i], c[2 * i + 1]]) as f32 / 32767.0)
    })
}

pub fn load(clip: &ClipInfo) -> Result<Option<RawOrientation>, ClipError> {
    let Some(stream) = clip.gpmf_stream else {
        return Ok(None);
    };
    let out = tool("ffmpeg")
        .arg("-i")
        .arg(&clip.path)
        .args([
            "-map",
            &format!("0:{stream}"),
            "-c",
            "copy",
            "-f",
            "data",
            "-",
        ])
        .output()
        .map_err(|e| spawn_error("ffmpeg", e))?;
    let raw = parse(&out.stdout);
    Ok((!raw.cori.is_empty()).then_some(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(key: &[u8; 4], kind: u8, size: u8, data: &[u8]) -> Vec<u8> {
        let count = data.len() / size as usize;
        let mut b = key.to_vec();
        b.extend([kind, size]);
        b.extend((count as u16).to_be_bytes());
        b.extend(data);
        b.resize(b.len().next_multiple_of(4), 0);
        b
    }

    fn shorts(v: &[i16]) -> Vec<u8> {
        v.iter().flat_map(|x| x.to_be_bytes()).collect()
    }

    fn sample() -> Vec<u8> {
        let cori = block(
            b"CORI",
            b's',
            8,
            &shorts(&[32767, 0, 0, 0, 0, 32767, 0, -32767]),
        );
        let grav = block(b"GRAV", b's', 6, &shorts(&[0, 32767, 0]));
        let name = block(b"STNM", b'c', 1, b"CameraOrientation");
        let strm = |body: Vec<u8>| block(b"STRM", 0, 1, &body);
        block(
            b"DEVC",
            0,
            1,
            &[strm([name, cori].concat()), strm(grav)].concat(),
        )
    }

    #[test]
    fn parses_nested_cori_and_scales_to_unit() {
        let raw = parse(&sample());
        assert_eq!(raw.cori, [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, -1.0]]);
        assert_eq!(raw.grav, [[0.0, 1.0, 0.0]]);
    }

    #[test]
    fn payloads_follow_each_other() {
        let raw = parse(&[sample(), sample()].concat());
        assert_eq!((raw.cori.len(), raw.grav.len()), (4, 2));
    }

    #[test]
    fn truncated_data_keeps_what_was_read() {
        let whole = sample();
        let two = [whole.clone(), whole.clone()].concat();
        let raw = parse(&two[..whole.len() + 20]);
        assert_eq!((raw.cori.len(), raw.grav.len()), (2, 1));
    }

    #[test]
    fn garbage_does_not_panic() {
        assert!(parse(&[]).cori.is_empty());
        assert!(parse(&[0xff; 1000]).cori.is_empty());
        let good = sample();
        for i in 0..good.len() {
            for v in [0, 1, 0x7f, 0xff] {
                let mut bad = good.clone();
                bad[i] = v;
                parse(&bad);
                parse(&bad[..i]);
            }
        }
    }

    #[test]
    fn endless_nesting_does_not_overflow_the_stack() {
        let bomb: Vec<u8> = [b'D', b'E', b'V', b'C', 0, 255, 255, 255].repeat(400_000);
        assert!(parse(&bomb).cori.is_empty());
    }
}
