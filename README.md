<img src="packaging/lec360.png" width="96" align="right" alt="">

# lec360

Play, reframe and export the `.360` videos of the GoPro MAX, on Linux and macOS. [Version française](README.fr.md)

*Unofficial project, not affiliated with GoPro. Compatible with GoPro MAX files.*

- **Plays `.360` files directly**, with sound: drag to look around, zoom with the wheel or by pinching the trackpad.
- **Little planet**: zoom all the way out, then drag the picture up: the horizon wraps around the camera.
- **Follows a person or an object**: click on it and the view stays on it, even when the camera moves around it. A frame shows it
  while you edit, never in the exported video.
- **Level horizon and no shake**, using the motion data recorded by the camera.
- **Follow** turns the view with the camera in bends, and lets go as soon as you turn the view yourself.
- **Fisheye**: the picture gets rounder, and the line between the two lenses goes away.
- **Framing points**: place a few along the video, the view goes from one to the next smoothly, speeding up, slowing down
  or with a clean cut, as you choose.
- **Trim**, then **export** as 16:9, 9:16, 1:1 or 4:5, up to 4K, in H.264 or H.265, on the graphics card when possible.
- **Photos** as PNG or JPEG, or the whole sphere for 360 photo viewers.
- The original file is never modified, and your framing is saved for next time.
- In English and French. No account, no network access: everything is computed on your machine.

## Install

**Apple Silicon Mac**, with macOS 15 or later. Paste this line into the Terminal: it installs lec360 into Applications,
or updates it.

```sh
curl -fsSL https://raw.githubusercontent.com/Sh3tys/lec360/main/packaging/macos/install.sh | sh
```

You can also download `lec360-macos.zip` from the [releases page](https://github.com/Sh3tys/lec360/releases/latest).
lec360 is not signed with an Apple developer account, so macOS refuses to open it the first time. Go to System Settings,
Privacy & Security, then click "Open Anyway".

**Linux, AppImage.** Download `lec360-x86_64.AppImage` from the [releases page](https://github.com/Sh3tys/lec360/releases/latest),
make it executable and run it. mpv and ffmpeg are inside. It runs on distributions from 2024 onwards (glibc 2.39). The *Open* button uses the file
chooser of your desktop (xdg-desktop-portal), which every usual desktop provides.

**Linux, from source.** You need [Rust](https://rustup.rs) 1.95 or later, libmpv and ffmpeg:

| | |
|---|---|
| Arch | `sudo pacman -S mpv ffmpeg` |
| Debian 13, Ubuntu 24.04 and later | `sudo apt install build-essential libmpv-dev ffmpeg` |
| Fedora, with [RPM Fusion](https://rpmfusion.org/Configuration) | `sudo dnf install gcc mpv-devel ffmpeg --allowerasing` |

Then, in this folder:

```sh
packaging/install.sh            # into ~/.local, with the menu entry and the .360 file type
packaging/install.sh --remove   # to undo it
```

To try it without installing: `cargo run --release -- video.360`

Fedora's own ffmpeg cannot read H.265, the format of `.360` files: this is why RPM Fusion is needed.

## Shortcuts

| | |
|---|---|
| Drag, wheel, double-click | Rotate the view, zoom, look straight ahead |
| Click | Follow this person or object |
| `Q` `E` | Tilt |
| `P` | Fisheye |
| `Space` | Play or pause |
| `←` `→` | Back or forward 5 s |
| `,` `.` | Frame by frame |
| `K`, `Delete` | Place a framing point, remove the one shown |
| `S`, `Ctrl+E` | Photo, export |
| `Ctrl+Z`, `Ctrl+Shift+Z` | Undo, redo |
| `M`, `F`, `H` | Mute, full screen, help |

On a Mac, `Cmd` replaces `Ctrl` and `Backspace` removes. Every key can be changed in the settings (the gear). When the application is in French, the keys are `A` and `E` to tilt,
`,` and `;` frame by frame.

## Limits

- Made for the first GoPro MAX, in 5.6K. The 3K mode is recognised but was never tried on a real file.
  The MAX2 and other 360 cameras are not supported.
- Things very close to the camera (a hand, a helmet, the pole) can look cut where the two lenses meet. The fisheye joins the
  pieces, but cannot make up what neither lens has seen.
- Following can mix up two people dressed alike once they have been out of sight. A click on the right one corrects the rest.
- A 4K export keeps all the detail that was filmed and adds none: the camera films about 2000 points across a normal view.
- On Linux, pinching the trackpad works with Wayland. With X11, slide two fingers.
- On Linux, dropping a file on the window works with X11, not yet with Wayland. Use Open, or your file manager.
- One clip at a time: no joining, no music, no titles.
- No version for Intel Macs or Windows.
- Needs OpenGL 3.3. A `.360` file holds two H.265 videos 4096 pixels wide: smooth playback needs a graphics card,
  or a processor, able to decode both at once.

## Development

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

The tests make their own `.360` files and never open a window. To try the ones that need real videos:
`LEC360_CLIPS=/folder/of/clips cargo test --test reels -- --ignored`

On a Mac, with [Homebrew](https://brew.sh): `packaging/macos/app.sh mpv` prepares mpv, then
`export LIBRARY_PATH=$PWD/target/macos/mpv/lib` lets `cargo` find it.

`packaging/appimage.sh` builds the AppImage in a container, with podman or docker, and `packaging/macos/app.sh` the Mac app.
Pushing a `v…` tag publishes both.

[How lec360 works](docs/fonctionnement.md), in French: the file format, the fisheye, following.

## Licence

[GPL-3.0-or-later](LICENSE). The three neural networks used for following come from other projects, under the Apache 2.0
licence: see [models/NOTICE](models/NOTICE).

The AppImage also holds unmodified libraries from Ubuntu 24.04, mpv and ffmpeg among them: their licences are in its
`usr/share/doc` folder, their sources on [packages.ubuntu.com](https://packages.ubuntu.com). The Mac app holds
[mpv](https://github.com/mpv-player/mpv), and ffmpeg and its libraries as distributed by [Homebrew](https://formulae.brew.sh):
their licences are in `Contents/Resources/licences`.
