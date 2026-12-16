#!/bin/sh
# Makes the archive and the AppImage from a finished build.
#
#     packaging/linux/package.sh target/release/sky-toybox LICENCES.txt dist
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
program=$(realpath "$1") licences=$(realpath "$2")
mkdir -p "$3"
dist=$(realpath "$3")
version=$("$root/packaging/version.sh")
name=sky-toybox-$version-linux-x86_64
mkdir -p "$root/target"
# A folder of its own each time, so nothing of an earlier run gets in.
work=$(mktemp -d "$root/target/package-XXXXXX")
chmod 755 "$work"
cd "$root"

# Everything where it belongs below a prefix; the archive, the AppImage and the Flatpak share it.
tree=$work/$name
install -Dm755 "$program" "$tree/bin/sky-toybox"
install -Dm644 assets/sky-toybox.desktop -t "$tree/share/applications"
install -Dm644 assets/icon.png "$tree/share/icons/hicolor/256x256/apps/sky-toybox.png"
install -Dm644 assets/icon.svg "$tree/share/icons/hicolor/scalable/apps/sky-toybox.svg"
install -Dm644 packaging/linux/sky-toybox.xml -t "$tree/share/mime/packages"
install -Dm644 LICENSE THIRD-PARTY.md "$licences" -t "$tree/share/doc/sky-toybox"
cp -R "$tree" "$work/AppDir"
install -m755 packaging/linux/install.sh "$tree"
tar -C "$work" --owner=0 --group=0 -czf "$dist/$name.tar.gz" "$name"

# The tool and the part that starts an AppImage, both of a fixed version.
get() {
    [ -f "target/$1" ] || curl -sSfL --retry 3 -o "target/$1" "$2"
    echo "$3  target/$1" | sha256sum -c --quiet
}
at=https://github.com/AppImage
get appimagetool $at/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
get appimage-runtime $at/type2-runtime/releases/download/20251108/runtime-x86_64 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
chmod +x target/appimagetool
app=$work/AppDir
mkdir "$app/usr"
mv "$app/bin" "$app/share" "$app/usr"
ln -s usr/bin/sky-toybox "$app/AppRun"
ln -s usr/share/applications/sky-toybox.desktop "$app"
cp assets/icon.png "$app/sky-toybox.png"
ln -s sky-toybox.png "$app/.DirIcon"
ARCH=x86_64 target/appimagetool --appimage-extract-and-run --no-appstream --runtime-file target/appimage-runtime "$app" "$dist/$name.AppImage"
