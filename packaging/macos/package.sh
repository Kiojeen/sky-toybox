#!/bin/sh
# Makes the disk image from a finished build for each kind of Mac.
#
#     packaging/macos/package.sh LICENCES.txt dist PROGRAM...
set -eu
licences=$1 dist=$2
shift 2
root=$(cd "$(dirname "$0")/../.." && pwd)
version=$("$root/packaging/version.sh")
mkdir -p "$dist" "$root/target"
image=$(mktemp -d "$root/target/package-XXXXXX")
app="$image/Sky Toybox.app"
chmod 755 "$image"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"

lipo -create -output "$app/Contents/MacOS/sky-toybox" "$@"
sed "s/@VERSION@/$version/" "$root/packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp "$root/assets/icon.icns" "$root/LICENSE" "$root/THIRD-PARTY.md" "$licences" "$app/Contents/Resources"
# Signed by nobody in particular: Apple's processors run no program without a signature.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications "$image/Applications"
hdiutil create -volname "Sky Toybox" -srcfolder "$image" -fs HFS+ -format UDZO -ov "$dist/sky-toybox-$version-macos.dmg"
