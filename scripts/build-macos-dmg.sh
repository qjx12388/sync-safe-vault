#!/usr/bin/env bash
set -euo pipefail

# Builds a compressed UDZO macOS .dmg from the compiled SyncSafeVault release
# binaries, verifies zero network entitlements, and enforces the <= 15 MiB gate.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
MAX_DMG_BYTES=$((15 * 1024 * 1024))

VERSION="1.1.0"
TARGET=""
SKIP_BUILD=0
OUTPUT_DMG=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      VERSION="$2"
      shift 2
      ;;
    --target)
      TARGET="$2"
      shift 2
      ;;
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --output)
      OUTPUT_DMG="$2"
      shift 2
      ;;
    -h|--help)
      echo "Usage: $0 [--version 0.3.0] [--target triple] [--skip-build] [--output path.dmg]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

ARCH="$(uname -m)"
if [[ -z "$OUTPUT_DMG" ]]; then
  OUTPUT_DMG="$REPO_ROOT/SyncSafeVault-${VERSION}-${ARCH}.dmg"
fi

ENTITLEMENTS="$REPO_ROOT/apps/tray-ui/src-tauri/entitlements.plist"
if grep -qE "com\.apple\.security\.network\.(client|server)" "$ENTITLEMENTS"; then
  echo "ERROR: Forbidden network entitlement found in $ENTITLEMENTS" >&2
  exit 1
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  if [[ -n "$TARGET" ]]; then
    (cd "$REPO_ROOT/apps/tray-ui" && npm run check-i18n && npm run build)
    cargo build --release --workspace --manifest-path "$REPO_ROOT/Cargo.toml" --target "$TARGET"
    cargo build --release --manifest-path "$REPO_ROOT/apps/tray-ui/src-tauri/Cargo.toml" --target "$TARGET"
  else
    (cd "$REPO_ROOT/apps/tray-ui" && npm run check-i18n && npm run build)
    cargo build --release --workspace --manifest-path "$REPO_ROOT/Cargo.toml"
    cargo build --release --manifest-path "$REPO_ROOT/apps/tray-ui/src-tauri/Cargo.toml"
  fi
fi

if [[ -n "$TARGET" ]]; then
  WS_OUT="$REPO_ROOT/target/$TARGET/release"
  TAURI_OUT="$REPO_ROOT/apps/tray-ui/src-tauri/target/$TARGET/release"
else
  WS_OUT="$REPO_ROOT/target/release"
  TAURI_OUT="$REPO_ROOT/apps/tray-ui/src-tauri/target/release"
fi

for bin in "$TAURI_OUT/sync-safe-vault-tray" "$WS_OUT/ssvd" "$WS_OUT/ssv"; do
  if [[ ! -f "$bin" ]]; then
    echo "ERROR: Missing compiled binary: $bin" >&2
    exit 1
  fi
done
if strings "$TAURI_OUT/sync-safe-vault-tray" | grep -q "http://localhost:5173"; then
  echo "ERROR: sync-safe-vault-tray was built in dev mode (missing tauri/custom-protocol)!" >&2
  exit 1
fi

STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/ssv-dmg-stage.XXXXXX")"
trap 'rm -rf "$STAGE_DIR"' EXIT

APP_DIR="$STAGE_DIR/SyncSafeVault.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$TAURI_OUT/sync-safe-vault-tray" "$APP_DIR/Contents/MacOS/SyncSafeVault"
cp "$WS_OUT/ssvd" "$APP_DIR/Contents/MacOS/ssvd"
cp "$WS_OUT/ssv" "$APP_DIR/Contents/MacOS/ssv"
chmod +x "$APP_DIR/Contents/MacOS/SyncSafeVault" "$APP_DIR/Contents/MacOS/ssvd" "$APP_DIR/Contents/MacOS/ssv"

if [[ -f "$REPO_ROOT/apps/tray-ui/src-tauri/icons/icon.icns" ]]; then
  cp "$REPO_ROOT/apps/tray-ui/src-tauri/icons/icon.icns" "$APP_DIR/Contents/Resources/icon.icns"
fi

cat > "$APP_DIR/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>SyncSafeVault</string>
  <key>CFBundleDisplayName</key>
  <string>SyncSafeVault</string>
  <key>CFBundleIdentifier</key>
  <string>dev.syncsafevault.app</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleExecutable</key>
  <string>SyncSafeVault</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>LSMinimumSystemVersion</key>
  <string>13.0</string>
  <key>LSUIElement</key>
  <false/>
</dict>
</plist>
EOF

# Ad-hoc sign with hardened runtime & zero-network entitlements when no Developer ID is set.
SIGN_ID="${APPLE_DEVELOPER_ID:--}"
codesign --force --options runtime --entitlements "$ENTITLEMENTS" --sign "$SIGN_ID" \
  "$APP_DIR/Contents/MacOS/ssv" \
  "$APP_DIR/Contents/MacOS/ssvd" \
  "$APP_DIR/Contents/MacOS/SyncSafeVault"
codesign --force --options runtime --entitlements "$ENTITLEMENTS" --sign "$SIGN_ID" "$APP_DIR"

ln -s /Applications "$STAGE_DIR/Applications"

rm -f "$OUTPUT_DMG"
mkdir -p "$(dirname "$OUTPUT_DMG")"
hdiutil create \
  -volname "SyncSafeVault" \
  -srcfolder "$STAGE_DIR" \
  -ov \
  -format UDZO \
  -imagekey zlib-level=9 \
  "$OUTPUT_DMG" >/dev/null

DMG_BYTES=$(stat -f%z "$OUTPUT_DMG")
DMG_MIB=$(awk "BEGIN { printf \"%.2f\", $DMG_BYTES / 1048576 }")
echo "Built $OUTPUT_DMG: ${DMG_BYTES} bytes (${DMG_MIB} MiB)"

if [[ "$DMG_BYTES" -gt "$MAX_DMG_BYTES" ]]; then
  echo "ERROR: DMG exceeds 15 MiB budget (${DMG_BYTES} > ${MAX_DMG_BYTES})!" >&2
  exit 1
fi
echo "OK: DMG is within <= 15 MiB budget."
