#!/bin/bash
# Builds Session Drummer as VST3 and CLAP plug-ins and an app, for the system this runs on,
# into dist/SessionDrummer-<system>/ and a zip beside it.
set -euo pipefail
cd "$(dirname "$0")/../.."
VERSION="$(grep -m1 '^version' crates/session-drummer/Cargo.toml | cut -d'"' -f2)"
case "$(uname -s)" in
  Darwin) SYS=macos-apple-silicon TRIPLE=aarch64-apple-darwin ;;
  MINGW* | MSYS* | CYGWIN*) SYS=windows-x86_64 TRIPLE=x86_64-pc-windows-msvc ;;
  *) SYS=linux-x86_64 TRIPLE=x86_64-unknown-linux-gnu ;;
esac
cargo build --release -p session-drummer
BIN="${CARGO_TARGET_DIR:-target}/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}release"
OUT="dist/SessionDrummer-$SYS"
rm -rf "$OUT" "$OUT.zip"
mkdir -p "$OUT/licences"
cp LICENSE "$OUT/"
cp crates/session-ui/assets/fonts/sfera/OFL.txt "$OUT/licences/sfera-font.txt"
cp crates/session-ui/data/DejaVuSans-LICENSE.txt "$OUT/licences/dejavu-sans-font.txt"
cp crates/session-ui/assets/icons/LICENSE-phosphor.txt "$OUT/licences/phosphor-icons.txt"
cp crates/session-ui/assets/icons/LICENSE-tabler.txt "$OUT/licences/tabler-icons.txt"
cp crates/lg-sounds/LICENSES.md "$OUT/licences/sampled-kits.md"
cat > "$OUT/README.txt" <<EOF
Session Drummer $VERSION
Vendor: Bramble Apps

Linux: copy Session Drummer.clap to ~/.clap and Session Drummer.vst3 to ~/.vst3.
The app is the Session Drummer file in this folder.

Sampled kits read the library Echoes Pro Studio installed
(~/.local/share/bramble-studio/sounds, or BRAMBLE_SOUNDS). Without it, acoustic
characters play the synthesized kit. Set BRAMBLE_SOUNDS=off to force that.

A Linux build needs glibc 2.39 or newer. Windows and Mac are not built on the
machine this package came from.
EOF

mac_bundle() {
  local id="io.github.bramble-apps.SessionDrummer.${1##*.}"
  printf '%s????' "$3" > "$1/Contents/PkgInfo"
  cat > "$1/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Session Drummer</string>
  <key>CFBundleDisplayName</key><string>Session Drummer</string>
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
    mkdir -p "$OUT/Session Drummer.vst3/Contents/x86_64-linux"
    install -m755 "$BIN/libsession_drummer.so" "$OUT/Session Drummer.vst3/Contents/x86_64-linux/Session Drummer.so"
    install -m755 "$BIN/libsession_drummer.so" "$OUT/Session Drummer.clap"
    install -m755 "$BIN/session-drummer" "$OUT/Session Drummer"
    strip --strip-unneeded "$OUT/Session Drummer.vst3/Contents/x86_64-linux/Session Drummer.so" "$OUT/Session Drummer.clap" "$OUT/Session Drummer"
    (cd dist && zip -qry "SessionDrummer-$SYS.zip" "SessionDrummer-$SYS")
    ;;
  windows-*)
    mkdir -p "$OUT/Session Drummer.vst3/Contents/x86_64-win"
    cp "$BIN/session_drummer.dll" "$OUT/Session Drummer.vst3/Contents/x86_64-win/Session Drummer.vst3"
    cp "$BIN/session_drummer.dll" "$OUT/Session Drummer.clap"
    cp "$BIN/session-drummer.exe" "$OUT/Session Drummer.exe"
    (cd dist && 7z a -tzip -bso0 "SessionDrummer-$SYS.zip" "SessionDrummer-$SYS")
    ;;
  macos-*)
    for kind in vst3 clap; do
      mkdir -p "$OUT/Session Drummer.$kind/Contents/MacOS"
      install -m755 "$BIN/libsession_drummer.dylib" "$OUT/Session Drummer.$kind/Contents/MacOS/Session Drummer"
      strip -x "$OUT/Session Drummer.$kind/Contents/MacOS/Session Drummer"
      mac_bundle "$OUT/Session Drummer.$kind" "Session Drummer" BNDL
    done
    mkdir -p "$OUT/Session Drummer.app/Contents/MacOS"
    install -m755 "$BIN/session-drummer" "$OUT/Session Drummer.app/Contents/MacOS/Session Drummer"
    strip "$OUT/Session Drummer.app/Contents/MacOS/Session Drummer"
    mac_bundle "$OUT/Session Drummer.app" "Session Drummer" APPL
    (cd dist && ditto -c -k --keepParent "SessionDrummer-$SYS" "SessionDrummer-$SYS.zip")
    ;;
esac
echo "unused triple $TRIPLE"
ls -l "$OUT" "$OUT.zip"
