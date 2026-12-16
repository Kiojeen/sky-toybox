#!/bin/sh
# Makes the Flatpak from the Linux archive. Needs flatpak and flatpak-builder, and downloads the
# runtime from Flathub the first time.
#
#     packaging/flatpak/package.sh dist/sky-toybox-0.1.0-linux-x86_64.tar.gz dist
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
archive=$(realpath "$1")
mkdir -p "$2" "$root/target"
dist=$(realpath "$2")
id=io.github.kiojeen.SkyToybox
hub=https://dl.flathub.org/repo/flathub.flatpakrepo
work=$(mktemp -d "$root/target/flatpak-XXXXXX")
cd "$work"

mkdir files
tar -xzf "$archive" -C files --strip-components=1
cp "$root/packaging/flatpak/$id.yml" .
sed -e "s/@VERSION@/$("$root/packaging/version.sh")/" -e "s/@DATE@/$(date -u +%F)/" "$root/packaging/flatpak/$id.metainfo.xml" > "files/$id.metainfo.xml"

flatpak remote-add --user --if-not-exists flathub "$hub"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse --state-dir=state --repo=repo app "$id.yml"
# The address tells the other computer where the runtime comes from.
flatpak build-bundle --runtime-repo="$hub" repo "$dist/$(basename "$archive" .tar.gz).flatpak" "$id"
