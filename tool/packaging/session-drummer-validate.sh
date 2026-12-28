#!/bin/bash
# Checks a packaged Session Drummer with clap-validator and pluginval at strictness 10.
#   tool/packaging/session-drummer-validate.sh dist/SessionDrummer-linux-x86_64
set -euo pipefail
DIR="$(cd "$1" && pwd)"
cd "$(dirname "$0")/../.."
T="${CARGO_TARGET_DIR:-target}/validators"
mkdir -p "$T"
case "$(uname -s)" in
  Darwin) CV=macos-universal PV=macOS PVBIN=pluginval.app/Contents/MacOS/pluginval ;;
  MINGW* | MSYS* | CYGWIN*) CV=windows PV=Windows PVBIN=pluginval.exe ;;
  *) CV=ubuntu-22.04 PV=Linux PVBIN=pluginval ;;
esac
if [ ! -e "$T/ready" ]; then
  curl -fsSL --retry 5 -o "$T/cv.zip" "https://github.com/free-audio/clap-validator/releases/download/0.4.1/clap-validator-0.4.1-127-g152b982-$CV.zip"
  curl -fsSL --retry 5 -o "$T/pv.zip" "https://github.com/Tracktion/pluginval/releases/download/v1.0.4/pluginval_$PV.zip"
  unzip -qo "$T/cv.zip" -d "$T"
  unzip -qo "$T/pv.zip" -d "$T"
  for a in "$T"/clap-validator*.tar.gz; do [ -e "$a" ] && tar -C "$T" -xzf "$a"; done
  touch "$T/ready"
fi
CVBIN="$(find "$T" -type f \( -name clap-validator -o -name clap-validator.exe \) | head -1)"
chmod +x "$CVBIN" "$T/$PVBIN"
echo "== clap-validator"
"$CVBIN" validate --only-failed "$DIR/Session Drummer.clap"
echo "== pluginval"
VST="$DIR/Session Drummer.vst3"
command -v cygpath >/dev/null && VST="$(cygpath -w "$VST")"
"$T/$PVBIN" --strictness-level 10 --timeout-ms 300000 --validate "$VST"
