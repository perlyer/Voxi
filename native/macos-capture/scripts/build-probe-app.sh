#!/bin/bash
set -euo pipefail

script_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)
package_dir=$(cd "$script_dir/.." && pwd -P)
app_dir="$package_dir/ProbeApp/build/VoxiCaptureProbe.app"
contents_dir="$app_dir/Contents"

swift build --package-path "$package_dir" --configuration release --product voxi-capture-probe
bin_dir=$(swift build --package-path "$package_dir" --configuration release --show-bin-path)

rm -rf "$app_dir"
mkdir -p "$contents_dir/MacOS" "$contents_dir/Resources"
ditto "$package_dir/ProbeApp/Info.plist" "$contents_dir/Info.plist"
ditto "$bin_dir/voxi-capture-probe" "$contents_dir/MacOS/voxi-capture-probe"
chmod 755 "$contents_dir/MacOS/voxi-capture-probe"

codesign --force --sign - --identifier dev.voxi.capture-probe "$app_dir"
codesign --verify --deep --strict --verbose=2 "$app_dir"

printf '%s\n' "$app_dir"
