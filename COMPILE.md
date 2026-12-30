# Compiling jdrummer on Windows and macOS

These instructions build the VST3 plug-in, the CLAP plug-in, and the standalone app from this repository.

The Linux build is documented in `README.md`. This file covers Windows and macOS only.

## What you need on every machine

- Rust 1.88 or newer, from [https://rustup.rs](https://rustup.rs). The crates use edition 2024, and `nice-plug` 0.4.2 requires 1.88.
- A C++14 compiler. The matcher compiles MiniBPM from `crates/jdrummer/libs/minibpm`.
- The full source tree, including:
  - `vendor/baseview` (`Cargo.toml` patches crates.io `baseview` to this folder)
  - `Grooves`
  - `Soundfonts`
  - `LICENSE`
- Network access on the first build, so Cargo can download crates.

Check the toolchain:

```
rustc --version
cargo --version
```

`rustc` must report 1.88 or newer.

The first `cargo` command downloads dependencies. Later builds can use `--offline` if those crates are already in the Cargo cache.

## Windows

### 1. Install the tools

1. Install [Rust](https://rustup.rs) with the default `x86_64-pc-windows-msvc` toolchain.
2. Install [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) or Visual Studio with the **Desktop development with C++** workload. That provides the MSVC compiler and linker MiniBPM and the Rust MSVC target need.
3. Install [Git for Windows](https://git-scm.com/download/win) if you want to run the packaging script. The script is bash.
4. Optional: install [7-Zip](https://www.7-zip.org/) and add its folder to `PATH` if you want the packaging script to write a zip.

Open a new terminal after installing so `rustc`, `cargo`, and the MSVC tools are on `PATH`. In a Visual Studio developer prompt, or any prompt where `rustc` works:

```
rustc --version
cargo --version
```

### 2. Build

From the repository root, in PowerShell or Command Prompt:

```
cargo build --release -p jdrummer
```

That writes:

| File | Role |
|---|---|
| `target\release\jdrummer.dll` | the plug-in library |
| `target\release\jdrummer.exe` | the standalone app |

To run the app from the source tree:

```
cargo run --release -p jdrummer
```

### 3. Make the plug-in bundles

A DAW loads a VST3 as a folder and a CLAP as a `.clap` file. From the repository root, in PowerShell:

```
New-Item -ItemType Directory -Force -Path dist\jdrummer-windows-x86_64\jdrummer.vst3\Contents\x86_64-win | Out-Null
Copy-Item target\release\jdrummer.dll dist\jdrummer-windows-x86_64\jdrummer.vst3\Contents\x86_64-win\jdrummer.vst3
Copy-Item target\release\jdrummer.dll dist\jdrummer-windows-x86_64\jdrummer.clap
Copy-Item target\release\jdrummer.exe dist\jdrummer-windows-x86_64\jdrummer.exe
New-Item -ItemType Directory -Force -Path dist\jdrummer-windows-x86_64\jdrummer.vst3\Contents\Resources\Soundfonts | Out-Null
Copy-Item -Recurse Soundfonts\* dist\jdrummer-windows-x86_64\jdrummer.vst3\Contents\Resources\Soundfonts
Copy-Item -Recurse Soundfonts dist\jdrummer-windows-x86_64\Soundfonts
Copy-Item -Recurse Grooves dist\jdrummer-windows-x86_64\Grooves
```

The same layout is produced by the packaging script, from Git Bash, MSYS2, or Cygwin, in the repository root:

```
bash tool/packaging/jdrummer.sh
```

That writes `dist/jdrummer-windows-x86_64/` and, if `7z` is on `PATH`, `dist/jdrummer-windows-x86_64.zip`.

### 4. Install the plug-ins

Copy the bundles to the folders hosts scan:

| Plug-in | Per-user folder | Machine-wide folder |
|---|---|---|
| CLAP | `%LOCALAPPDATA%\Programs\Common\CLAP\jdrummer.clap` | `%COMMONPROGRAMFILES%\CLAP\jdrummer.clap` |
| VST3 | `%LOCALAPPDATA%\Programs\Common\VST3\jdrummer.vst3` | `%COMMONPROGRAMFILES%\VST3\jdrummer.vst3` |

The VST3 carries its kits in `jdrummer.vst3\Contents\Resources\Soundfonts`. Keep a `Soundfonts` folder beside `jdrummer.clap` and `jdrummer.exe`, or set `JDRUMMER_SOUNDFONTS`. Kits you add later go in `%LOCALAPPDATA%\jdrummer\Soundfonts`, which the plug-in creates on first load. The standalone app can also be run from `dist\jdrummer-windows-x86_64\jdrummer.exe`.

Rescan plug-ins in the DAW after copying.

### 5. Windows notes

- Use the MSVC toolchain. The packaging script names the VST3 folder `x86_64-win`, which matches an MSVC build of this project.
- JACK does not need to be installed to compile. The standalone app uses WASAPI by default.
- Dragging the phrase strip out of the plug-in is implemented on Linux only. On Windows the export still writes a MIDI file.

## macOS

### 1. Install the tools

1. Install the Xcode Command Line Tools, which provide `clang++`, the macOS SDK, `codesign`, and `ditto`:

```
xcode-select --install
```

2. Install [Rust](https://rustup.rs). On Apple Silicon the default target is `aarch64-apple-darwin`. On an Intel Mac it is `x86_64-apple-darwin`.

```
rustc --version
cargo --version
xcode-select -p
```

### 2. Build

From the repository root:

```
cargo build --release -p jdrummer
```

That writes:

| File | Role |
|---|---|
| `target/release/libjdrummer.dylib` | the plug-in library |
| `target/release/jdrummer` | the standalone app |

To run the app from the source tree:

```
cargo run --release -p jdrummer
```

### 3. Make the plug-in bundles

macOS hosts load VST3 and CLAP as bundles. The packaging script builds those bundles, ad-hoc signs them, and writes a zip:

```
bash tool/packaging/jdrummer.sh
```

That writes `dist/jdrummer-macos-apple-silicon/` and `dist/jdrummer-macos-apple-silicon.zip`.

The script currently uses that folder name on every Mac. The binaries themselves match the machine you compile on: Apple Silicon or Intel.

To assemble the same bundles by hand on Apple Silicon or Intel:

```
VERSION=0.1.0
OUT=dist/jdrummer-macos
mkdir -p "$OUT/jdrummer.vst3/Contents/MacOS" "$OUT/jdrummer.clap/Contents/MacOS" "$OUT/jdrummer.app/Contents/MacOS"
install -m755 target/release/libjdrummer.dylib "$OUT/jdrummer.vst3/Contents/MacOS/jdrummer"
install -m755 target/release/libjdrummer.dylib "$OUT/jdrummer.clap/Contents/MacOS/jdrummer"
install -m755 target/release/jdrummer "$OUT/jdrummer.app/Contents/MacOS/jdrummer"
mkdir -p "$OUT/jdrummer.vst3/Contents/Resources/Soundfonts" "$OUT/jdrummer.clap/Contents/Resources/Soundfonts" "$OUT/jdrummer.app/Contents/Resources/Soundfonts"
cp -a Soundfonts/. "$OUT/jdrummer.vst3/Contents/Resources/Soundfonts/"
cp -a Soundfonts/. "$OUT/jdrummer.clap/Contents/Resources/Soundfonts/"
cp -a Soundfonts/. "$OUT/jdrummer.app/Contents/Resources/Soundfonts/"
```

Then give each bundle an `Info.plist` and an ad-hoc signature. The packaging script does this in `mac_bundle()`. For a local build, ad-hoc signing is enough:

```
codesign --force -s - dist/jdrummer-macos/jdrummer.vst3
codesign --force -s - dist/jdrummer-macos/jdrummer.clap
codesign --force -s - dist/jdrummer-macos/jdrummer.app
```

Copy the kits into each bundle's `Contents/Resources/Soundfonts` before signing, if you assemble the folders by hand.

A distributable build for other people's Macs needs a Developer ID signature and notarization. The packaging script only ad-hoc signs.

### 4. Install the plug-ins

| Plug-in | Per-user folder | Machine-wide folder |
|---|---|---|
| CLAP | `~/Library/Audio/Plug-Ins/CLAP/jdrummer.clap` | `/Library/Audio/Plug-Ins/CLAP/jdrummer.clap` |
| VST3 | `~/Library/Audio/Plug-Ins/VST3/jdrummer.vst3` | `/Library/Audio/Plug-Ins/VST3/jdrummer.vst3` |

The app bundle can be opened from the dist folder or copied to `/Applications`.

Each macOS bundle carries its kits in `Contents/Resources/Soundfonts`. Kits you add later go in `~/Library/Application Support/jdrummer/Soundfonts`, which the plug-in creates on first load. `JDRUMMER_SOUNDFONTS` can point at another folder.

If Gatekeeper blocks an ad-hoc signed build you compiled yourself, allow it in System Settings, or run:

```
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/CLAP/jdrummer.clap
xattr -dr com.apple.quarantine ~/Library/Audio/Plug-Ins/VST3/jdrummer.vst3
```

Rescan plug-ins in the DAW after copying.

### 5. macOS notes

- The standalone app uses CoreAudio by default. JACK does not need to be installed to compile.
- Dragging the phrase strip out of the plug-in is implemented on Linux only. On macOS the export still writes a MIDI file.
- `LSMinimumSystemVersion` in the packaging script is 11.0.

## After the build

Sampled kits read the Echoes Pro Studio library when it is present:

| System | Default library folder |
|---|---|
| Windows | `%LOCALAPPDATA%\bramble-studio\sounds` |
| macOS | `~/Library/Application Support/bramble-studio/sounds` |

`BRAMBLE_SOUNDS` can point at another copy. `BRAMBLE_SOUNDS=off` forces the synthesized kits.

The Grooves MIDI files are embedded in the plug-in. The `Grooves` folder in a package is the same library as files.

The packaged VST3 carries its SF2 kits in `Contents/Resources/Soundfonts`. A bare Linux or Windows CLAP looks for `Soundfonts` beside the `.clap` file. Kits added later go in the user folder:

| System | User Soundfonts folder |
|---|---|
| Linux | `~/.local/share/jdrummer/Soundfonts` |
| macOS | `~/Library/Application Support/jdrummer/Soundfonts` |
| Windows | `%LOCALAPPDATA%\jdrummer\Soundfonts` |

## Tests

From the repository root:

```
cargo test --workspace
```

`lg-host` and the GUI host test are written for Linux. The rest of the workspace tests can run on Windows and macOS.

`tool/packaging/jdrummer-validate.sh` runs clap-validator and pluginval. It expects bash, `curl`, and `unzip`, and it downloads those validators on first use.

## If the build fails

- `rustc` older than 1.88: update with `rustup update`.
- `vendor/baseview` missing: restore that folder. The workspace will not resolve `baseview` without it.
- Windows cannot find `link.exe` or a C++ compiler: install the Visual Studio C++ workload and open a new terminal.
- macOS cannot find `clang` or the SDK: run `xcode-select --install`.
- The packaging script cannot write the Windows zip: install 7-Zip and put `7z` on `PATH`, or copy the files by hand as shown above.
