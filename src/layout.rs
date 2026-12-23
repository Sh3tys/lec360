//! Dimensions des modes d'enregistrement de la GoPro MAX.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Max5k6,
    /// Gabarit connu mais jamais essayé sur un vrai fichier : « expérimental ».
    Max3k,
}

/// Une piste contient trois faces EAC : côté, centre, côté.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub track_w: u32,
    pub track_h: u32,
    /// Largeur d'une face de côté, à cheval sur les deux objectifs.
    pub side_w: u32,
    pub face: u32,
    /// Largeur couvrant 45° dans une demi-face de côté. Le reste, au centre, est vu par les
    /// deux objectifs. Valeur mesurée : docs/fonctionnement.md.
    pub half: f32,
}

impl Mode {
    pub fn layout(self) -> Layout {
        match self {
            Mode::Max5k6 => Layout {
                track_w: 4096,
                track_h: 1344,
                side_w: 1376,
                face: 1344,
                half: 656.65,
            },
            Mode::Max3k => Layout {
                track_w: 2272,
                track_h: 736,
                side_w: 768,
                face: 736,
                half: 368.3,
            },
        }
    }

    pub fn from_size(w: u32, h: u32) -> Option<Mode> {
        [Mode::Max5k6, Mode::Max3k]
            .into_iter()
            .find(|m| (m.layout().track_w, m.layout().track_h) == (w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faces_fill_the_track() {
        for mode in [Mode::Max5k6, Mode::Max3k] {
            let l = mode.layout();
            assert_eq!(2 * l.side_w + l.face, l.track_w);
            assert_eq!(l.face, l.track_h);
            assert_eq!(Mode::from_size(l.track_w, l.track_h), Some(mode));
        }
        assert_eq!(Mode::from_size(1920, 1080), None);
    }
}
