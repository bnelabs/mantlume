#!/bin/bash
# Assemble and locally sign a macOS bundle from already built executables.
set -euo pipefail

if [[ $# != 2 && $# != 4 ]]; then
    echo 'Usage: package_macos.sh PALIKOI NEW.app [PALIKOI_PAPER CRAFT_LIBS_SOURCE]' >&2
    exit 2
fi
binary="$1"
destination="$2"
[[ "$destination" == *.app && ! -e "$destination" && ! -L "$destination" ]] || {
    echo 'Choose a new .app bundle path.' >&2
    exit 2
}
workspace="$(cd "$(dirname "$0")/.." && pwd)"
version="$("$binary" --version)"
version="${version#Palikoi }"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][a-zA-Z0-9.-]+)?$ ]] || {
    echo 'Expected a versioned Palikoi executable.' >&2
    exit 2
}

staging="$(mktemp -d "$(dirname "$destination")/.palikoi-package.XXXXXX")"
trap 'find "$staging" -xdev -depth -delete' EXIT
app="$staging/Palikoi.app"
macos="$app/Contents/MacOS"
resources="$app/Contents/Resources"
icons="$staging/Palikoi.iconset"
mkdir -p "$macos" "$resources" "$icons"
install -m 755 "$binary" "$macos/palikoi"
ln -s palikoi "$macos/mantlume"

install -m 644 "$workspace/LICENSE" "$workspace/NOTICE" "$resources/"
install -m 644 "$workspace/docs/release-data-sources.json" "$resources/ReleaseData.json"
install -m 644 "$workspace/docs/wiki/Downloads.md" "$resources/Downloads.md"

for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$workspace/assets/palikoi-icon.png" \
        --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -z "$((size * 2))" "$((size * 2))" "$workspace/assets/palikoi-icon.png" \
        --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$resources/Palikoi.icns"

if [[ $# == 4 ]]; then
    install -m 755 "$3" "$macos/palikoi-paper"
    ln -s palikoi-paper "$macos/mantlume-paper"

    editor="$app/Contents/Helpers/Palikoi Manuscript.app"
    mkdir -p "$editor/Contents/MacOS" "$editor/Contents/Resources"
    MACOSX_DEPLOYMENT_TARGET=13.0 xcrun swiftc -swift-version 5 -parse-as-library -O -framework AppKit \
        "$workspace/tools/palikoi-paper/macos/Editor.swift" -o "$editor/Contents/MacOS/palikoi-paper-editor"
    cp "$resources/Palikoi.icns" "$editor/Contents/Resources/Palikoi.icns"
    cat > "$editor/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
    <key>CFBundleIdentifier</key><string>com.bnelabs.palikoi.manuscript</string>
    <key>CFBundleExecutable</key><string>palikoi-paper-editor</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleName</key><string>Palikoi Manuscript</string>
    <key>CFBundleDisplayName</key><string>Palikoi Manuscript</string>
    <key>CFBundleIconFile</key><string>Palikoi.icns</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
EOF
    mkdir "$resources/CraftLibs"
    install -m 644 "$4/LICENSE-MIT" "$4/LICENSE-APACHE" "$4/NOTICE" "$4/ATTRIBUTION.md" "$resources/CraftLibs/"
    codesign --force --sign - "$macos/palikoi-paper"
    codesign --force --sign - "$editor"
fi

cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>palikoi</string>
    <key>CFBundleName</key><string>Palikoi</string>
    <key>CFBundleDisplayName</key><string>Palikoi</string>
    <key>CFBundleIdentifier</key><string>com.bnelabs.palikoi</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleIconFile</key><string>Palikoi</string>
    <key>CFBundleVersion</key><string>${version%%-*}</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>13.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$app/Contents/Info.plist"
codesign --sign - "$app"
codesign --verify --strict --deep "$app"
mv -n "$app" "$destination"
[[ ! -e "$app" ]] || {
    echo 'The destination was created while packaging.' >&2
    exit 1
}
