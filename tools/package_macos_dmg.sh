#!/bin/bash
# Package an already signed macOS .app bundle into a compressed .dmg with an Applications link.
set -euo pipefail

if [[ $# != 2 ]]; then
    echo 'Usage: package_macos_dmg.sh APP_PATH NEW.dmg' >&2
    exit 2
fi

app="$1"
destination="$2"

[[ -d "$app" && "$app" == *.app ]] || {
    echo 'Expected an existing .app bundle.' >&2
    exit 2
}
[[ "$destination" == *.dmg && ! -e "$destination" && ! -L "$destination" ]] || {
    echo 'Choose a new .dmg destination path.' >&2
    exit 2
}

codesign --verify --deep --strict "$app"

staging="$(mktemp -d /tmp/palikoi-dmg.XXXXXX)"
trap 'rm -rf "$staging"' EXIT

ditto "$app" "$staging/Palikoi.app"
ln -s /Applications "$staging/Applications"

hdiutil create -volname "Palikoi" -srcfolder "$staging" -format UDZO "$destination" >/dev/null
hdiutil verify "$destination" >/dev/null
