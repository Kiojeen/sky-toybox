#!/bin/sh
# Starts the app in simulators of an iPhone and an iPad and takes a picture of each.
#
#     packaging/ios/simulate.sh "dist/Sky Toybox.app" pictures
#
# Fails if the app is gone after a while. What it wrote is kept next to the pictures.
set -eu
app=$1 to=$2
id=io.github.kiojeen.SkyToybox
mkdir -p "$to"
to=$(cd "$to" && pwd)
failed=0

for kind in iPhone iPad; do
    # The first one there is of the newest system.
    device=$(xcrun simctl list devices available -j | python3 -c '
import json, re, sys
found = [([int(n) for n in re.findall(r"\d+", system)], d["udid"])
         for system, devices in json.load(sys.stdin)["devices"].items() if ".iOS-" in system
         for d in devices if d["name"].startswith(sys.argv[1])]
if not found:
    sys.exit("There is no simulator of an " + sys.argv[1])
newest = max(system for system, _ in found)
print(next(udid for system, udid in found if system == newest))' $kind)
    echo "$kind: $device"
    xcrun simctl boot "$device" || true
    xcrun simctl bootstatus "$device" -b
    xcrun simctl install "$device" "$app"
    started=$(xcrun simctl launch --stdout="$to/$kind-out.txt" --stderr="$to/$kind-err.txt" "$device" $id)
    echo "$started"
    # A simulator on a rented Mac draws slowly at first.
    sleep 30
    xcrun simctl io "$device" screenshot "$to/$kind.png" || failed=1
    # The programs of a simulator are the Mac's own.
    if ! kill -0 "${started##*: }" 2>/dev/null; then
        echo "The app did not keep running on the $kind" >&2
        failed=1
    fi
    home=$(xcrun simctl get_app_container "$device" $id data)
    find "$home" -name crash.txt -exec cp {} "$to/$kind-crash.txt" \;
    for text in "$to/$kind"-*.txt; do
        [ ! -s "$text" ] || { echo "--- $(basename "$text")"; tail -40 "$text"; }
    done
    xcrun simctl shutdown "$device" || true
done
exit $failed
