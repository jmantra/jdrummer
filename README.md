# jdrummer

A drummer as a VST3 plug-in, a CLAP plug-in and an app that plays without a DAW. It follows the
host's tempo and playhead, loops one phrase, and plays it through the same kits as Echoes Pro
Studio's session drummer.

The 33 characters and their kits have original names and original values. The controls and the
generated grooves are the same ones Studio's drummer uses.

## Build

You need Rust (https://rustup.rs). On Debian or Ubuntu, also:

```
sudo apt install libasound2-dev libjack-jackd2-dev libdbus-1-dev libx11-dev libx11-xcb-dev libxcb1-dev \
  libxcb-icccm4-dev libxcb-dri2-0-dev libxcursor-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libgl1-mesa-dev zip
```

Then:

```
tool/packaging/jdrummer.sh
```

It writes `dist/jdrummer-<system>/` and a zip of it. The `README.txt` inside says where the
plug-ins go. To run the app from the source: `cargo run --release -p jdrummer`.

A Linux package built here needs glibc 2.39 or newer. Windows and Mac are not built on this computer.

Sampled kits read the library Studio already installed (`~/.local/share/bramble-studio/sounds`, or
`BRAMBLE_SOUNDS`). Without it, acoustic characters play the synthesized kit.

The packaged VST3 carries its SF2 kits in `Contents/Resources/Soundfonts`. A bare CLAP or the
standalone app looks for a `Soundfonts` folder beside it. Kits you add later go in the user folder,
which the plug-in creates on first load: `~/.local/share/jdrummer/Soundfonts` on Linux,
`~/Library/Application Support/jdrummer/Soundfonts` on macOS, and
`%LOCALAPPDATA%\jdrummer\Soundfonts` on Windows.

## Test

```
cargo test --workspace
```

`LG_HOST_GUI_TEST=1` also opens the plug-in's window from a host, on Linux with an X display.

`tool/packaging/jdrummer-validate.sh dist/jdrummer-<system>` runs clap-validator and
pluginval at strictness 10.

`reference/phrases.txt` is every character's default phrase, and `reference/kit-*.f32` is a few bars
of each synthesized kit. The tests match both.

## What's where

| Folder | |
|---|---|
| `crates/jdrummer` | the plug-ins, the app, MIDI export and the Linux file drag |
| `crates/session-ui` | the window |
| `crates/lg-players` | the groove generator and the characters |
| `crates/lg-synth` | the kits |
| `crates/lg-sounds` | the three SFZ maps |
| `crates/lg-dsp`, `crates/lg-audio` | shared signal processing and audio files |
| `crates/lg-host` | loads plug-ins, for the tests only |

These must stay as they are, or DAW projects stop loading: the plug-in ids in
`crates/jdrummer/src/lib.rs`, the parameter ids, and the `jdrummer 1` state written by
`crates/session-ui/src/session.rs`.

## Echoes Pro Studio

The generator, the kits and the panel began in Echoes Pro Studio, which keeps its own copy. A fix
in one does not reach the other by itself. Carry one across as a patch.

From Studio to here, for a commit `C` (swap the two folders for the other direction). Paths differ
where the panel moved from `lg-app` into `session-ui` and the plug-in is new, so those two are
applied by hand; the engine paths match:

```
cd session-drummer
git -C ../echoes-pro-studio diff C~ C -- \
  crates/lg-players/src/drummer.rs \
  crates/lg-players/src/character.rs \
  crates/lg-players/src/kit.rs \
  crates/lg-synth/src/drums.rs \
  crates/lg-synth/src/drums_dkd.rs \
  crates/lg-synth/src/dmd.rs \
  crates/lg-dsp crates/lg-audio > /tmp/fix.patch
git apply --check /tmp/fix.patch
git apply /tmp/fix.patch
```

A panel change in Studio's `crates/lg-app/src/spdrum.rs` is copied into `crates/session-ui` by hand:
the plug-in panel takes a host trait instead of Studio's `App`.

Dragging the phrase strip writes the current notes as a MIDI file and starts a file drag. On Linux
that drag runs on its own thread and its own X connection, because answering it on the host's GUI
thread freezes Qt hosts.
