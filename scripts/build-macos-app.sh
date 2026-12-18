#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST="$ROOT/dist"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"

MODE="dev"
EDITION="lite"
MAKE_DMG="false"
DO_NOTARIZE="false"
NOTARY_PROFILE="${NOTARY_PROFILE:-seamora-notary}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --dev) MODE="dev" ;;
    --arm64|--silicon) MODE="arm64" ;;
    --x86_64|--intel) MODE="x86_64" ;;
    --universal) MODE="universal" ;;
    --edition)
      shift
      if [[ $# -eq 0 ]]; then
        echo "ERROR: --edition requires a value (lite | pro | both)" >&2
        exit 1
      fi
      EDITION="$1"
      ;;
    --edition=*)
      EDITION="${1#*=}"
      ;;
    --dmg) MAKE_DMG="true" ;;
    --notarize) DO_NOTARIZE="true" ;;
    *)
      echo "Unknown option: $1" >&2
      echo "Usage: $0 [--dev | --arm64 | --x86_64 | --universal] [--edition lite|pro|both] [--dmg] [--notarize]" >&2
      exit 1
      ;;
  esac
  shift
done

case "$EDITION" in
  lite|pro|both) ;;
  *)
    echo "Unknown edition: $EDITION (expected lite, pro, or both)" >&2
    exit 1
    ;;
esac

export PATH="$HOME/.cargo/bin:$PATH"
cd "$ROOT"

SIGN_ID="${CODESIGN_IDENTITY:-}"
if [[ -z "$SIGN_ID" ]]; then
  if [[ "$DO_NOTARIZE" == "true" ]]; then
    SIGN_ID="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -n 1 || true)"
    if [[ -z "$SIGN_ID" ]]; then
      echo "ERROR: --notarize requires a 'Developer ID Application' certificate in Keychain (or set CODESIGN_IDENTITY)." >&2
      exit 1
    fi
  else
    SIGN_ID="-"
  fi
fi

build_one_edition() {
  local ed="$1"
  local PKG_NAME PROFILE PLIST ENTITLEMENTS VOL_PREFIX

  if [[ "$ed" == "pro" ]]; then
    PKG_NAME="seamora-key-pro"
    PROFILE="release-pro"
    PLIST="$ROOT/assets/macos/Info.pro.plist"
    ENTITLEMENTS="$ROOT/assets/macos/entitlements.pro.plist"
    VOL_PREFIX="Seamora Key Pro"
  else
    PKG_NAME="seamora-key"
    PROFILE="release-lite"
    PLIST="$ROOT/assets/macos/Info.plist"
    ENTITLEMENTS="$ROOT/assets/macos/entitlements.plist"
    VOL_PREFIX="Seamora Key"
  fi

  local APP_BUNDLE="$DIST/$PKG_NAME.app"
  local VERSION BUILD_NUMBER
  VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$PLIST")"
  BUILD_NUMBER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$PLIST")"

  echo "==> Building $PKG_NAME v$VERSION (build $BUILD_NUMBER, edition: $ed, profile: $PROFILE, mode: $MODE)..."
  local BIN_PATH
  if [[ "$MODE" == "universal" ]]; then
    cargo build -p "$PKG_NAME" --profile "$PROFILE" --target aarch64-apple-darwin
    cargo build -p "$PKG_NAME" --profile "$PROFILE" --target x86_64-apple-darwin
    mkdir -p "$DIST"
    BIN_PATH="$DIST/$PKG_NAME-universal"
    lipo -create \
      "$TARGET_DIR/aarch64-apple-darwin/$PROFILE/$PKG_NAME" \
      "$TARGET_DIR/x86_64-apple-darwin/$PROFILE/$PKG_NAME" \
      -output "$BIN_PATH"
  elif [[ "$MODE" == "arm64" ]]; then
    cargo build -p "$PKG_NAME" --profile "$PROFILE" --target aarch64-apple-darwin
    BIN_PATH="$TARGET_DIR/aarch64-apple-darwin/$PROFILE/$PKG_NAME"
  elif [[ "$MODE" == "x86_64" ]]; then
    cargo build -p "$PKG_NAME" --profile "$PROFILE" --target x86_64-apple-darwin
    BIN_PATH="$TARGET_DIR/x86_64-apple-darwin/$PROFILE/$PKG_NAME"
  else
    cargo build -p "$PKG_NAME" --profile "$PROFILE"
    BIN_PATH="$TARGET_DIR/$PROFILE/$PKG_NAME"
  fi

  echo "==> Generating $PKG_NAME.icns..."
  local ICONSET SRC_PNG
  ICONSET="$(mktemp -d)/$PKG_NAME.iconset"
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
  cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/$PKG_NAME"
  chmod +x "$APP_BUNDLE/Contents/MacOS/$PKG_NAME"
  cp "$PLIST" "$APP_BUNDLE/Contents/Info.plist"
  cp "$ROOT/LICENSE" "$APP_BUNDLE/Contents/Resources/LICENSE"
  iconutil -c icns "$ICONSET" -o "$APP_BUNDLE/Contents/Resources/$PKG_NAME.icns"
  rm -rf "$(dirname "$ICONSET")"
  if [[ "$MODE" == "universal" ]]; then
    rm -f "$BIN_PATH"
  fi

  echo "==> Signing $APP_BUNDLE (identity: $SIGN_ID)..."
  if [[ "$SIGN_ID" == "-" ]]; then
    codesign --force --deep --sign - "$APP_BUNDLE"
  else
    codesign --force --deep --options runtime --timestamp \
      --entitlements "$ENTITLEMENTS" \
      --sign "$SIGN_ID" "$APP_BUNDLE"
  fi
  codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"

  echo "==> Built: $APP_BUNDLE"
  shasum -a 256 "$APP_BUNDLE/Contents/MacOS/$PKG_NAME"

  local DMG_OUT=""
  if [[ "$MAKE_DMG" == "true" ]]; then
    local SUFFIX="universal"
    case "$MODE" in
      dev) SUFFIX="$(uname -m)" ;;
      arm64) SUFFIX="macos-arm64" ;;
      x86_64) SUFFIX="macos-x86_64" ;;
      universal) SUFFIX="universal" ;;
    esac
    local DMG_STAGE
    DMG_STAGE="$(mktemp -d)"
    cp -R "$APP_BUNDLE" "$DMG_STAGE/"
    cp "$ROOT/LICENSE" "$DMG_STAGE/LICENSE"
    ln -s /Applications "$DMG_STAGE/Applications"
    DMG_OUT="$DIST/$PKG_NAME-$VERSION-$SUFFIX.dmg"
    rm -f "$DMG_OUT" "$DMG_OUT.sha256"
    hdiutil create -volname "$VOL_PREFIX $VERSION" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_OUT"
    rm -rf "$DMG_STAGE"
    if [[ "$SIGN_ID" != "-" ]]; then
      echo "==> Signing DMG..."
      codesign --force --timestamp --sign "$SIGN_ID" "$DMG_OUT"
      codesign --verify --verbose=2 "$DMG_OUT"
    fi
    echo "==> Built DMG: $DMG_OUT"
  fi

  if [[ "$DO_NOTARIZE" == "true" ]]; then
    if [[ -n "$DMG_OUT" ]]; then
      echo "==> Submitting DMG to Apple Notary Service (profile: $NOTARY_PROFILE)..."
      xcrun notarytool submit "$DMG_OUT" --keychain-profile "$NOTARY_PROFILE" --wait
      echo "==> Stapling notarization ticket to DMG and .app..."
      xcrun stapler staple "$DMG_OUT"
      xcrun stapler validate "$DMG_OUT"
      xcrun stapler staple "$APP_BUNDLE"
      xcrun stapler validate "$APP_BUNDLE"
      spctl --assess -vv --type execute "$APP_BUNDLE"
      spctl --assess -vv --type open --context context:primary-signature "$DMG_OUT"
    else
      local ZIP_TMP
      ZIP_TMP="$(mktemp -d)/$PKG_NAME.zip"
      ditto -c -k --keepParent "$APP_BUNDLE" "$ZIP_TMP"
      echo "==> Submitting ZIP to Apple Notary Service (profile: $NOTARY_PROFILE)..."
      xcrun notarytool submit "$ZIP_TMP" --keychain-profile "$NOTARY_PROFILE" --wait
      rm -rf "$(dirname "$ZIP_TMP")"
      xcrun stapler staple "$APP_BUNDLE"
      xcrun stapler validate "$APP_BUNDLE"
      spctl --assess -vv --type execute "$APP_BUNDLE"
    fi
  fi

  if [[ -n "$DMG_OUT" ]]; then
    (cd "$DIST" && shasum -a 256 "$(basename "$DMG_OUT")" | tee "$(basename "$DMG_OUT").sha256")
  fi
}

if [[ "$EDITION" == "both" ]]; then
  build_one_edition "lite"
  build_one_edition "pro"
else
  build_one_edition "$EDITION"
fi
