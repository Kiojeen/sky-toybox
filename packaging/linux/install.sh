#!/bin/sh
# Puts Sky Toybox into the launcher, for you only. `./install.sh remove` takes it away again;
# your projects and settings stay.
set -eu
cd "$(dirname "$0")"
to=${PREFIX:-$HOME/.local}
list="bin/sky-toybox
share/applications/sky-toybox.desktop
share/icons/hicolor/256x256/apps/sky-toybox.png
share/icons/hicolor/scalable/apps/sky-toybox.svg
share/mime/packages/sky-toybox.xml"

if [ "${1:-}" = remove ]; then
    for f in $list; do rm -f "${to:?}/${f:?}"; done
else
    for f in $list; do install -Dm644 "$f" "$to/$f"; done
    chmod 755 "$to/bin/sky-toybox"
    # The launcher may not have this folder on its path.
    sed -i "s|^Exec=.*|Exec=\"$to/bin/sky-toybox\" %f|" "$to/share/applications/sky-toybox.desktop"
fi
update-mime-database "$to/share/mime" 2>/dev/null || true
update-desktop-database "$to/share/applications" 2>/dev/null || true
gtk-update-icon-cache -qtf "$to/share/icons/hicolor" 2>/dev/null || true
