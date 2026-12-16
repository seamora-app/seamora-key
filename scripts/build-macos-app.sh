#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"
APP_NAME="seamora-key"
APP_BUNDLE="$DIST/$APP_NAME.app"
VERSION="0.9.0"

MODE="dev"
MAKE_DMG="false"

for arg in "$@"; do
  case "$arg" in
    --dev) MODE="dev" ;;
    --universal) MODE="universal" ;;
    --dmg) MAKE_DMG="true" ;;
    *)
      echo "Unknown option: $arg" >&2
      echo "Usage: $0 [--dev | --universal] [--dmg]" >&2
      exit 1
      ;;
  esac
done

export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT"

echo "==> Building $APP_NAME ($MODE)..."
if [[ "$MODE" == "universal" ]]; then
  cargo build -p seamora-key --release --target aarch64-apple-darwin
  cargo build -p seamora-key --release --target x86_64-apple-darwin
  mkdir -p "$DIST"
  BIN_PATH="$DIST/$APP_NAME-universal"
  lipo -create \
    "$ROOT/target/aarch64-apple-darwin/release/$APP_NAME" \
    "$ROOT/target/x86_64-apple-darwin/release/$APP_NAME" \
    -output "$BIN_PATH"
else
  cargo build -p seamora-key --release
  BIN_PATH="$ROOT/target/release/$APP_NAME"
fi

echo "==> Generating $APP_NAME.icns..."
ICONSET="$(mktemp -d)/$APP_NAME.iconset"
mkdir -p "$ICONSET"
SRC_PNG="$ROOT/assets/icons/AppIcon_macos_1024.png"
sips -z 16   16   "$SRC_PNG" --out "$ICONSET/icon_16x16.png"      >/dev/null
sips -z 32   32   "$SRC_PNG" --out "$ICONSET/icon_16x16@2x.png"   >/dev/null
sips -z 32   32   "$SRC_PNG" --out "$ICONSET/icon_32x32.png"      >/dev/null
sips -z 64   64   "$SRC_PNG" --out "$ICONSET/icon_32x32@2x.png"   >/dev/null
sips -z 128  128  "$SRC_PNG" --out "$ICONSET/icon_128x128.png"    >/dev/null
sips -z 256  256  "$SRC_PNG" --out "$ICONSET/icon_128x128@2x.png" >/dev/null
sips -z 256  256  "$SRC_PNG" --out "$ICONSET/icon_256x256.png"    >/dev/null
sips -z 512  512  "$SRC_PNG" --out "$ICONSET/icon_256x256@2x.png" >/dev/null
sips -z 512  512  "$SRC_PNG" --out "$ICONSET/icon_512x512.png"    >/dev/null
cp "$SRC_PNG"                      "$ICONSET/icon_512x512@2x.png"

rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"
cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
chmod +x "$APP_BUNDLE/Contents/MacOS/$APP_NAME"
cp "$ROOT/assets/macos/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
iconutil -c icns "$ICONSET" -o "$APP_BUNDLE/Contents/Resources/$APP_NAME.icns"
rm -rf "$(dirname "$ICONSET")"
if [[ "$MODE" == "universal" ]]; then
  rm -f "$BIN_PATH"
fi

SIGN_ID="${CODESIGN_IDENTITY:--}"
echo "==> Signing $APP_BUNDLE (identity: $SIGN_ID)..."
codesign --force --deep --sign "$SIGN_ID" "$APP_BUNDLE"

echo "==> Built: $APP_BUNDLE"
shasum -a 256 "$APP_BUNDLE/Contents/MacOS/$APP_NAME"

if [[ "$MAKE_DMG" == "true" ]]; then
  SUFFIX="universal"
  if [[ "$MODE" == "dev" ]]; then
    SUFFIX="$(uname -m)"
  fi
  DMG_STAGE="$(mktemp -d)"
  cp -R "$APP_BUNDLE" "$DMG_STAGE/"
  ln -s /Applications "$DMG_STAGE/Applications"
  DMG_OUT="$DIST/$APP_NAME-$VERSION-$SUFFIX.dmg"
  rm -f "$DMG_OUT"
  hdiutil create -volname "$APP_NAME" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_OUT"
  rm -rf "$DMG_STAGE"
  echo "==> Built DMG: $DMG_OUT"
  shasum -a 256 "$DMG_OUT"
fi
