#!/bin/sh
# Builds the app for iPhone and iPad and packs it, without an Xcode project. Only on a Mac.
#
#     packaging/ios/package.sh LICENCES.txt dist [simulator]
#
# Makes an .ipa that nobody has signed. A device takes it once it is signed with somebody's own
# Apple ID, which AltStore, SideStore and Sideloadly do while installing (docs/phones.md). With
# "simulator" it makes "Sky Toybox.app" for the simulator of a Mac with Apple's processor instead.
#
# Needs Xcode 26 and Rust's target aarch64-apple-ios, or aarch64-apple-ios-sim. PROFILE picks the
# cargo profile, "release" if empty.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
licences=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
mkdir -p "$2"
dist=$(cd "$2" && pwd)
case ${3:-device} in
    device) triple=aarch64-apple-ios sdk=iphoneos platform=iPhoneOS ;;
    simulator) triple=aarch64-apple-ios-sim sdk=iphonesimulator platform=iPhoneSimulator ;;
    *) echo "There is no build for $3" >&2; exit 1 ;;
esac
cd "$root"
version=$(packaging/version.sh)
profile=${PROFILE:-release}
# The oldest system it starts on. Rust's linker and the C++ of the video encoder read it too.
export IPHONEOS_DEPLOYMENT_TARGET=16.0

# An app built with the SDK of iOS 27 has to have UIKit's scenes, or the system does not start it.
# winit, which makes the window, has none yet (0.30). Built with an earlier SDK it starts on iOS 27.
made_for=$(xcrun --sdk $sdk --show-sdk-version)
if [ "${made_for%%.*}" -ge 27 ]; then
    echo "This Xcode has the SDK of iOS $made_for, with which the app would not start. Take Xcode 26: DEVELOPER_DIR=/Applications/Xcode_26.app $0 ..." >&2
    exit 1
fi

mkdir -p target
work=$(mktemp -d "$root/target/package-XXXXXX")
trap 'rm -rf "$work"' EXIT
# The folders of whoever builds this are nobody else's business.
RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$PWD=." \
    cargo build --locked --profile "$profile" --package sky-toybox --bin sky-toybox --target $triple
# Cargo's profile "dev" has a folder of another name.
[ "$profile" != dev ] || profile=debug

app="$work/Payload/Sky Toybox.app"
mkdir -p "$app"
cp "${CARGO_TARGET_DIR:-target}/$triple/$profile/sky-toybox" "$app/"
chmod 755 "$app/sky-toybox"
cp LICENSE THIRD-PARTY.md "$licences" "$app/"
printf 'APPL????' > "$app/PkgInfo"

plist="$app/Info.plist"
sed -e "s/@VERSION@/$version/" -e "s/@OLDEST@/$IPHONEOS_DEPLOYMENT_TARGET/" packaging/ios/Info.plist > "$plist"
xcrun actool packaging/ios/Assets.xcassets --compile "$app" --platform $sdk --minimum-deployment-target $IPHONEOS_DEPLOYMENT_TARGET \
    --target-device iphone --target-device ipad --app-icon AppIcon --output-partial-info-plist "$work/icon.plist" \
    --errors --warnings --output-format human-readable-text
[ -f "$app/Assets.car" ] || { echo "actool made no Assets.car" >&2; exit 1; }
set_to() { /usr/libexec/PlistBuddy -c "$1" "$plist"; }
# The names actool gave the icon, and what Xcode writes into every app it builds.
set_to "Merge $work/icon.plist"
set_to "Add :CFBundleSupportedPlatforms array"
set_to "Add :CFBundleSupportedPlatforms:0 string $platform"
set_to "Add :DTPlatformName string $sdk"
set_to "Add :DTPlatformVersion string $made_for"
set_to "Add :DTSDKName string $sdk$made_for"
plutil -convert binary1 "$plist"
plutil -lint "$plist"

if [ $sdk = iphonesimulator ]; then
    codesign --force --sign - "$app"
    rm -rf "$dist/Sky Toybox.app"
    mv "$app" "$dist/"
    echo "$dist/Sky Toybox.app"
else
    ipa="$dist/sky-toybox-$version-ios.ipa"
    rm -f "$ipa"
    (cd "$work" && zip -q -r -X "$ipa" Payload)
    echo "$ipa"
fi
