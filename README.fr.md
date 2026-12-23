<img src="packaging/lec360.png" width="96" align="right" alt="">

# lec360

Lire, recadrer et exporter les vidéos `.360` de la GoPro MAX, sous Linux et macOS. [English version](README.md)

*Projet non officiel, sans lien avec GoPro. Compatible avec les fichiers de la GoPro MAX.*

- **Lit directement les fichiers `.360`**, avec le son : glissez pour regarder autour, zoomez à la molette ou en pinçant le trackpad.
- **Petite planète** : dézoomez à fond, puis tirez l'image vers le haut : l'horizon s'enroule autour de la caméra.
- **Suit une personne ou un objet** : cliquez dessus, la vue ne le quitte plus, même si la caméra tourne autour. Un cadre le montre
  pendant le montage, jamais dans la vidéo exportée.
- **Horizon droit et secousses enlevées**, grâce aux mouvements enregistrés par la caméra.
- **Suivre** tourne la vue avec la caméra dans les virages, et s'arrête dès que vous tournez la vue vous-même.
- **Effet poisson** : l'image s'arrondit, et la séparation entre les deux objectifs s'efface.
- **Points de cadrage** : posez-en quelques-uns le long de la vidéo, la vue passe de l'un à l'autre en douceur, en accélérant,
  en ralentissant ou d'un coup, au choix.
- **Découpe**, puis **export** en 16:9, 9:16, 1:1 ou 4:5, jusqu'en 4K, en H.264 ou H.265, sur la carte graphique si possible.
- **Photos** en PNG ou JPEG, ou la sphère entière pour les visionneuses de photos 360.
- Le fichier d'origine n'est jamais modifié, et vos réglages sont gardés pour la prochaine fois.
- En français et en anglais. Aucun compte, aucun accès au réseau : tout se calcule sur votre ordinateur.

## Installer

**Mac Apple Silicon**, avec macOS 15 ou plus récent. Collez cette ligne dans le Terminal : elle installe lec360 dans les Applications,
ou le met à jour.

```sh
curl -fsSL https://raw.githubusercontent.com/Sh3tys/lec360/main/packaging/macos/install.sh | sh
```

Vous pouvez aussi télécharger `lec360-macos.zip` depuis la [page des versions](https://github.com/Sh3tys/lec360/releases/latest).
lec360 n'est pas signé par un compte développeur Apple : macOS refuse alors la première ouverture. Allez dans Réglages Système,
Confidentialité et sécurité, puis cliquez sur « Ouvrir quand même ».

**Linux, AppImage.** Téléchargez `lec360-x86_64.AppImage` depuis la [page des versions](https://github.com/Sh3tys/lec360/releases/latest),
rendez-le exécutable et lancez-le. mpv et ffmpeg sont dedans. Il marche sur les distributions sorties depuis 2024 (glibc 2.39). Le bouton *Ouvrir* utilise
le sélecteur de fichiers du bureau (xdg-desktop-portal), présent sur tous les bureaux courants.

**Linux, depuis les sources.** Il faut [Rust](https://rustup.rs) 1.95 ou plus récent, libmpv et ffmpeg :

| | |
|---|---|
| Arch | `sudo pacman -S mpv ffmpeg` |
| Debian 13, Ubuntu 24.04 et suivants | `sudo apt install build-essential libmpv-dev ffmpeg` |
| Fedora, avec [RPM Fusion](https://rpmfusion.org/Configuration) | `sudo dnf install gcc mpv-devel ffmpeg --allowerasing` |

Puis, dans ce dossier :

```sh
packaging/install.sh            # dans ~/.local, avec l'entrée de menu et le type de fichier .360
packaging/install.sh --remove   # pour tout retirer
```

Pour essayer sans installer : `cargo run --release -- video.360`

Le ffmpeg fourni par Fedora ne sait pas lire le H.265, le format des fichiers `.360` : c'est pour cela qu'il faut RPM Fusion.

## Raccourcis

| | |
|---|---|
| Glisser, molette, double-clic | Tourner la vue, zoomer, revenir face à la caméra |
| Clic | Suivre cette personne ou cet objet |
| `A` `E` | Pencher |
| `P` | Effet poisson |
| `Espace` | Lire ou mettre en pause |
| `←` `→` | Reculer ou avancer de 5 s |
| `,` `;` | Image par image |
| `K`, `Suppr` | Poser un point de cadrage, effacer celui affiché |
| `S`, `Ctrl+E` | Photo, export |
| `Ctrl+Z`, `Ctrl+Maj+Z` | Annuler, rétablir |
| `M`, `F`, `H` | Couper le son, plein écran, aide |

Sur un Mac, `Cmd` remplace `Ctrl`, et `Retour arrière` efface. Toutes les touches se changent dans les paramètres (l'engrenage). Quand l'application est en anglais, ce sont `Q` et `E` pour pencher,
`,` et `.` image par image.

## Limites

- Fait pour la première GoPro MAX, en 5.6K. Le mode 3K est reconnu mais n'a jamais été essayé sur un vrai fichier.
  La MAX2 et les autres caméras 360 ne sont pas prises en charge.
- Ce qui est très près de la caméra (main, casque, perche) peut sembler coupé à la jonction des deux objectifs. L'effet poisson
  recolle les morceaux, mais ne peut pas inventer ce qu'aucun objectif n'a vu.
- Le suivi peut confondre deux personnes habillées pareil après un passage caché. Un clic sur la bonne corrige la suite.
- Un export en 4K garde tout le détail filmé, il n'en ajoute pas : la caméra filme environ 2000 points de large pour une vue normale.
- Sous Linux, le pincement du trackpad marche avec Wayland. Avec X11, glissez deux doigts.
- Sous Linux, déposer un fichier sur la fenêtre marche avec X11, pas encore avec Wayland. Passez par Ouvrir ou par votre gestionnaire de fichiers.
- Un clip à la fois : pas d'assemblage, de musique ni de titres.
- Pas de version pour les Mac Intel ni pour Windows.
- Il faut OpenGL 3.3. Un fichier `.360` contient deux vidéos H.265 larges de 4096 pixels : pour une lecture fluide,
  il faut une carte graphique, ou un processeur, capable de décoder les deux à la fois.

## Développement

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Les tests fabriquent leurs propres fichiers `.360` et n'ouvrent aucune fenêtre. Pour essayer ceux qui ont besoin de vraies vidéos :
`LEC360_CLIPS=/dossier/des/clips cargo test --test reels -- --ignored`

Sur un Mac, avec [Homebrew](https://brew.sh) : `packaging/macos/app.sh mpv` prépare mpv, puis
`export LIBRARY_PATH=$PWD/target/macos/mpv/lib` pour que `cargo` le trouve.

`packaging/appimage.sh` fabrique l'AppImage dans un conteneur, avec podman ou docker, et `packaging/macos/app.sh` l'application Mac.
Pousser une étiquette `v…` publie les deux.

[Comment lec360 fonctionne](docs/fonctionnement.md) : le format des fichiers, l'effet poisson, le suivi.

## Licence

[GPL-3.0-or-later](LICENSE). Les trois réseaux de neurones du suivi viennent d'autres projets, sous licence Apache 2.0 :
voir [models/NOTICE](models/NOTICE).

L'AppImage contient aussi des bibliothèques d'Ubuntu 24.04 non modifiées, dont mpv et ffmpeg : leurs licences sont dans son dossier
`usr/share/doc`, leurs sources sur [packages.ubuntu.com](https://packages.ubuntu.com). L'application Mac contient
[mpv](https://github.com/mpv-player/mpv), et ffmpeg et ses bibliothèques tels que [Homebrew](https://formulae.brew.sh) les distribue :
leurs licences sont dans `Contents/Resources/licences`.
