#!/bin/bash
# Builds jdrummer as VST3 and CLAP plug-ins and an app, for the system this runs on,
# into dist/jdrummer-<system>/ and a zip beside it.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION="$(grep -m1 '^version' crates/jdrummer/Cargo.toml | cut -d'"' -f2)"
case "$(uname -s)" in
  Darwin) SYS=macos-apple-silicon TRIPLE=aarch64-apple-darwin ;;
  MINGW* | MSYS* | CYGWIN*) SYS=windows-x86_64 TRIPLE=x86_64-pc-windows-msvc ;;
  *) SYS=linux-x86_64 TRIPLE=x86_64-unknown-linux-gnu ;;
esac
cargo build --release -p jdrummer
BIN="${CARGO_TARGET_DIR:-target}/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release"
OUT="dist/jdrummer-$SYS"
rm -rf "$OUT" "$OUT.zip"
mkdir -p "$OUT/licences"
cp LICENSE "$OUT/"
cp crates/session-ui/assets/fonts/sfera/OFL.txt "$OUT/licences/sfera-font.txt"
cp crates/session-ui/data/DejaVuSans-LICENSE.txt "$OUT/licences/dejavu-sans-font.txt"
cp crates/session-ui/assets/icons/LICENSE-phosphor.txt "$OUT/licences/phosphor-icons.txt"
cp crates/session-ui/assets/icons/LICENSE-tabler.txt "$OUT/licences/tabler-icons.txt"
cp crates/lg-sounds/LICENSES.md "$OUT/licences/sampled-kits.md"
cp crates/session-ui/data/soundfonts-licences.txt "$OUT/licences/soundfonts.txt"
cp crates/jdrummer/libs/minibpm/COPYING "$OUT/licences/minibpm.txt"
cp -a Grooves "$OUT/Grooves"
cp -a Soundfonts "$OUT/Soundfonts"
cat > "$OUT/README.txt" <<EOF
jdrummer $VERSION
Vendor: jmantra and Bramble Apps

Linux: copy jdrummer.clap to ~/.clap and jdrummer.vst3 to ~/.vst3.
The app is the jdrummer file in this folder.

Sampled kits read the library Echoes Pro Studio installed
(~/.local/share/bramble-studio/sounds, or BRAMBLE_SOUNDS). Without it, acoustic
characters play the synthesized kit. Set BRAMBLE_SOUNDS=off to force that.

The Grooves folder is the MIDI library. The plug-in already embeds those files.

The Soundfonts folder holds the SF2 drum kits. Keep it beside the app or
plug-in, or set JDRUMMER_SOUNDFONTS to that folder.

To add your own kits, copy .sf2 files into
~/.local/share/jdrummer/Soundfonts, or use Open SoundFont in the
Kit browser. A file with several presets lists its drum banks only.

A Linux build needs glibc 2.39 or newer. Windows and Mac are not built on the
machine this package came from.
EOF

mac_bundle() {
  local id="io.github.jmantra.jdrummer.${1##*.}"
  printf '%s????' "$3" > "$1/Contents/PkgInfo"
  cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>jdrummer</string>
  <key>CFBundleDisplayName</key><string>jdrummer</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleExecutable</key><string>$2</string>
  <key>CFBundlePackageType</key><string>$3</string>
  <key>CFBundleSignature</key><string>????</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
  codesign --force -s - "$1"
}

case "$SYS" in
  linux-*)
    mkdir -p "$OUT/jdrummer.vst3/Contents/x86_64-linux"
    install -m755 "$BIN/libjdrummer.so" "$OUT/jdrummer.vst3/Contents/x86_64-linux/jdrummer.so"
    install -m755 "$BIN/libjdrummer.so" "$OUT/jdrummer.clap"
    install -m755 "$BIN/jdrummer" "$OUT/jdrummer"
    strip --strip-unneeded "$OUT/jdrummer.vst3/Contents/x86_64-linux/jdrummer.so" "$OUT/jdrummer.clap" "$OUT/jdrummer"
    (cd dist && zip -qry "jdrummer-$SYS.zip" "jdrummer-$SYS")
    ;;
  windows-*)
    mkdir -p "$OUT/jdrummer.vst3/Contents/x86_64-win"
    cp "$BIN/jdrummer.dll" "$OUT/jdrummer.vst3/Contents/x86_64-win/jdrummer.vst3"
    cp "$BIN/jdrummer.dll" "$OUT/jdrummer.clap"
    cp "$BIN/jdrummer.exe" "$OUT/jdrummer.exe"
    (cd dist && 7z a -tzip -bso0 "jdrummer-$SYS.zip" "jdrummer-$SYS")
    ;;
  macos-*)
    for kind in vst3 clap; do
      mkdir -p "$OUT/jdrummer.$kind/Contents/MacOS"
      install -m755 "$BIN/libjdrummer.dylib" "$OUT/jdrummer.$kind/Contents/MacOS/jdrummer"
      strip -x "$OUT/jdrummer.$kind/Contents/MacOS/jdrummer"
      mac_bundle "$OUT/jdrummer.$kind" "jdrummer" BNDL
    done
    mkdir -p "$OUT/jdrummer.app/Contents/MacOS"
    install -m755 "$BIN/jdrummer" "$OUT/jdrummer.app/Contents/MacOS/jdrummer"
    strip "$OUT/jdrummer.app/Contents/MacOS/jdrummer"
    mac_bundle "$OUT/jdrummer.app" "jdrummer" APPL
    (cd dist && ditto -c -k --keepParent "jdrummer-$SYS" "jdrummer-$SYS.zip")
    ;;
esac
echo "unused triple $TRIPLE"
ls -l "$OUT" "$OUT.zip"
