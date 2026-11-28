#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

TARGET_TRIPLE=""
NO_INSTALL=0
PACKAGE_DIST=0

while [ $# -gt 0 ]; do
    case "$1" in
        --target)
            TARGET_TRIPLE="$2"
            shift 2
            ;;
        --no-install)
            NO_INSTALL=1
            PACKAGE_DIST=1
            shift
            ;;
        --package)
            PACKAGE_DIST=1
            shift
            ;;
        *)
            echo "Unknown argument: $1" >&2
            exit 1
            ;;
    esac
done

echo "Building Imagine (release${TARGET_TRIPLE:+ for $TARGET_TRIPLE})..."
if [ -n "$TARGET_TRIPLE" ]; then
    cargo build --release --locked --target "$TARGET_TRIPLE" --manifest-path "$ROOT_DIR/Cargo.toml"
    RELEASE_DIR="$ROOT_DIR/target/$TARGET_TRIPLE/release"
else
    cargo build --release --manifest-path "$ROOT_DIR/Cargo.toml"
    RELEASE_DIR="$ROOT_DIR/target/release"
fi

BUNDLE_DIR="$RELEASE_DIR/bundle"
APP_BUNDLE="$BUNDLE_DIR/Imagine.app"
CONTENTS="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RESOURCES_DIR="$CONTENTS/Resources"

rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$RELEASE_DIR/imagine" "$MACOS_DIR/imagine"
chmod +x "$MACOS_DIR/imagine"

# Generate AppIcon.icns using Python (pure stdlib PNG) + sips + iconutil
ICONSET_DIR="$BUNDLE_DIR/AppIcon.iconset"
rm -rf "$ICONSET_DIR"
mkdir -p "$ICONSET_DIR"
BASE_ICON="$BUNDLE_DIR/icon_1024.png"

python3 - "$BASE_ICON" <<'PYEOF'
import math, struct, sys, zlib

size = 512
out_path = sys.argv[1]
raw = bytearray()

cx = cy = (size - 1) / 2.0
corner_r = size * 0.22
half = size * 0.44

for y in range(size):
    raw.append(0)  # filter type 0
    for x in range(size):
        dx = abs(x - cx) - (half - corner_r)
        dy = abs(y - cy) - (half - corner_r)
        ox = max(dx, 0.0)
        oy = max(dy, 0.0)
        dist = math.hypot(ox, oy) + min(max(dx, dy), 0.0) - corner_r

        if dist > 1.5:
            raw.extend((0, 0, 0, 0))
            continue

        alpha = max(0.0, min(1.0, 1.0 - max(0.0, dist)))
        nx = x / size
        ny = y / size

        # Deep indigo-to-teal modern background gradient
        r = int(24 + 34 * nx + 18 * (1.0 - ny))
        g = int(28 + 85 * ny + 45 * nx)
        b = int(68 + 135 * (1.0 - ny) + 40 * nx)

        # Inner luminous aperture / mountain & sun glyph
        px = (x - cx) / size
        py = (y - cy) / size

        # Circular lens ring
        ring_d = abs(math.hypot(px, py) - 0.23)
        if ring_d < 0.024:
            blend = max(0.0, 1.0 - ring_d / 0.024)
            r = int(r * (1 - blend) + 235 * blend)
            g = int(g * (1 - blend) + 245 * blend)
            b = int(b * (1 - blend) + 255 * blend)

        # Sun dot
        sun_d = math.hypot(px - 0.08, py + 0.08)
        if sun_d < 0.045:
            r, g, b = 255, 210, 95

        # Stylized mountain peaks inside circle
        if math.hypot(px, py) < 0.205:
            peak1 = 0.14 - abs(px + 0.04) * 0.95
            peak2 = 0.10 - abs(px - 0.08) * 1.1
            if py > -peak1 + 0.06 or py > -peak2 + 0.09:
                r, g, b = 120, 220, 245

        raw.extend((min(255, r), min(255, g), min(255, b), int(alpha * 255)))

def chunk(tag, data):
    return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
idat = zlib.compress(bytes(raw), 6)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", idat) + chunk(b"IEND", b"")
with open(out_path, "wb") as f:
    f.write(png)
PYEOF

for sz in 16 32 128 256 512; do
    sips -z "$sz" "$sz" "$BASE_ICON" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    if [ "$sz2" -le 512 ]; then
        sips -z "$sz2" "$sz2" "$BASE_ICON" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null
    else
        cp "$BASE_ICON" "$ICONSET_DIR/icon_${sz}x${sz}@2x.png"
    fi
done

iconutil -c icns "$ICONSET_DIR" -o "$RESOURCES_DIR/AppIcon.icns"
rm -rf "$ICONSET_DIR" "$BASE_ICON"

cat > "$CONTENTS/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>Imagine</string>
    <key>CFBundleExecutable</key>
    <string>imagine</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.imagine.viewer</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>Imagine</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>CFBundleDocumentTypes</key>
    <array>
        <dict>
            <key>CFBundleTypeName</key>
            <string>Image</string>
            <key>CFBundleTypeRole</key>
            <string>Editor</string>
            <key>LSHandlerRank</key>
            <string>Alternate</string>
            <key>LSItemContentTypes</key>
            <array>
                <string>public.image</string>
                <string>public.png</string>
                <string>public.jpeg</string>
                <string>com.compuserve.gif</string>
                <string>org.webmproject.webp</string>
                <string>public.tiff</string>
                <string>com.microsoft.bmp</string>
                <string>com.truevision.tga-image</string>
                <string>com.microsoft.ico</string>
                <string>public.pbm</string>
                <string>com.ilm.openexr-image</string>
                <string>public.radiance</string>
                <string>public.heic</string>
                <string>public.avif</string>
            </array>
            <key>CFBundleTypeExtensions</key>
            <array>
                <string>png</string>
                <string>jpg</string>
                <string>jpeg</string>
                <string>gif</string>
                <string>webp</string>
                <string>bmp</string>
                <string>tif</string>
                <string>tiff</string>
                <string>tga</string>
                <string>ico</string>
                <string>pnm</string>
                <string>pbm</string>
                <string>pgm</string>
                <string>ppm</string>
                <string>qoi</string>
                <string>hdr</string>
                <string>exr</string>
                <string>dds</string>
            </array>
        </dict>
    </array>
</dict>
</plist>
PLIST

# Ad-hoc sign so macOS Gatekeeper/LaunchServices accepts the bundle cleanly
codesign --force --deep --sign - "$APP_BUNDLE" >/dev/null 2>&1 || true

if [ "$PACKAGE_DIST" -eq 1 ]; then
    DIST_DIR="$ROOT_DIR/target/dist"
    mkdir -p "$DIST_DIR"
    case "${TARGET_TRIPLE:-$(uname -m)}" in
        aarch64-apple-darwin|arm64) ARCH_LABEL="macos-arm64" ;;
        x86_64-apple-darwin|x86_64) ARCH_LABEL="macos-intel-x86_64" ;;
        *) ARCH_LABEL="macos-${TARGET_TRIPLE:-unknown}" ;;
    esac

    ZIP_OUT="$DIST_DIR/Imagine-$ARCH_LABEL.zip"
    rm -f "$ZIP_OUT"
    ditto -c -k --sequesterRsrc --keepParent "$APP_BUNDLE" "$ZIP_OUT"
    echo "Packaged: $ZIP_OUT"

    DMG_STAGE="$BUNDLE_DIR/dmg_stage"
    DMG_OUT="$DIST_DIR/Imagine-$ARCH_LABEL.dmg"
    rm -rf "$DMG_STAGE" "$DMG_OUT"
    mkdir -p "$DMG_STAGE"
    ditto "$APP_BUNDLE" "$DMG_STAGE/Imagine.app"
    ln -s /Applications "$DMG_STAGE/Applications"
    hdiutil create -volname "Imagine" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG_OUT" >/dev/null
    rm -rf "$DMG_STAGE"
    echo "Packaged: $DMG_OUT"
fi

if [ "$NO_INSTALL" -eq 0 ]; then
    echo "Installing to /Applications/Imagine.app..."
    rm -rf "/Applications/Imagine.app"
    ditto "$APP_BUNDLE" "/Applications/Imagine.app"

    LSREGISTER="/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
    if [ -x "$LSREGISTER" ]; then
        "$LSREGISTER" -f "/Applications/Imagine.app"
    fi

    echo "Done: /Applications/Imagine.app"
    echo "Note: On first launch of Imagine.app, it will automatically set itself as the default image viewer."
fi
