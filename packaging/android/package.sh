#!/bin/sh
# Builds the app for Android and packs it, without Gradle.
#
#     packaging/android/package.sh LICENCES.txt dist [processor...]
#
# A processor is arm64-v8a (phones and tablets, the default) or x86_64 (the emulator, Chromebooks).
# Needs the Android SDK (ANDROID_HOME) with a platform, build-tools and an NDK, a JDK, and Rust's
# targets aarch64-linux-android and x86_64-linux-android.
#
# TOYBOX_KEYSTORE and TOYBOX_KEYSTORE_PASSWORD sign it. Without them it is signed with a key made
# for this machine: such a build installs, but not over one that was signed with another key.
# PROFILE picks the cargo profile, "release" if empty.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
licences=$(realpath "$1")
mkdir -p "$2"
dist=$(realpath "$2")
shift 2
[ $# -gt 0 ] || set -- arm64-v8a
cd "$root"
version=$(packaging/version.sh)
profile=${PROFILE:-release}
sdk=${ANDROID_HOME:?where the Android SDK is}
newest() { ls -d "$sdk/$1"/* | sort -V | tail -1; }
ndk=${ANDROID_NDK_HOME:-$(newest ndk)}
tools=${ANDROID_BUILD_TOOLS:-$(newest build-tools)}
platform=${ANDROID_PLATFORM_DIR:-$(newest platforms)}
# The oldest Android it starts on, 11: from there on an app may put files into the shared folders.
min=30
bin=$(ls -d "$ndk"/toolchains/llvm/prebuilt/*/bin)
export ANDROID_NDK_HOME="$ndk" ANDROID_NDK_ROOT="$ndk"
out=${CARGO_TARGET_DIR:-target}
mkdir -p target
work=$(mktemp -d "$root/target/package-XXXXXX")
trap 'rm -rf "$work"' EXIT

for abi in "$@"; do
    case $abi in
        arm64-v8a) triple=aarch64-linux-android ;;
        x86_64) triple=x86_64-linux-android ;;
        *) echo "There is no build for $abi" >&2; exit 1 ;;
    esac
    under=$(echo "$triple" | tr - _)
    export "CC_$under=$bin/$triple$min-clang" "CXX_$under=$bin/$triple$min-clang++" "AR_$under=$bin/llvm-ar"
    export "CARGO_TARGET_$(echo "$under" | tr a-z A-Z)_LINKER=$bin/$triple$min-clang"
    # The folders of whoever builds this are nobody else's business.
    # Newer devices have pages of 16 KB and may not load a library made for 4. An NDK before 28 has
    # to be told.
    RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$PWD=. -C link-arg=-Wl,-z,max-page-size=16384" \
    cargo build --locked --profile "$profile" --package android --target "$triple"
    mkdir -p "$work/apk/lib/$abi"
    "$bin/llvm-strip" -o "$work/apk/lib/$abi/libskytoybox.so" "$out/$triple/$profile/libskytoybox.so"
    # The video encoder is C++.
    cp "$bin/../sysroot/usr/lib/$triple/libc++_shared.so" "$work/apk/lib/$abi/"
done

cp -R packaging/android/res "$work/res"
mkdir -p "$work/assets" "$work/classes"
cp LICENSE THIRD-PARTY.md "$licences" "$work/assets"
# 0.6.1 is 601: every version is higher than the ones before.
code=$(echo "$version" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')
"$tools/aapt2" compile --dir "$work/res" -o "$work/res.zip"
"$tools/aapt2" link ${DEBUGGABLE:+--debug-mode} -o "$work/app.apk" -I "$platform/android.jar" --manifest packaging/android/AndroidManifest.xml \
    --min-sdk-version $min --target-sdk-version 35 --version-code "$code" --version-name "$version" -A "$work/assets" "$work/res.zip"
javac -nowarn --release 11 -classpath "$platform/android.jar" -d "$work/classes" $(find packaging/android/src -name '*.java')
"$tools/d8" --release --min-api $min --lib "$platform/android.jar" --output "$work/apk" $(find "$work/classes" -name '*.class')
# The library is stored as it is, so that the system maps it from the package.
(cd "$work/apk" && zip -q -0 -r "$work/app.apk" .)
"$tools/zipalign" -P 16 -f 4 "$work/app.apk" "$work/aligned.apk"

if [ -z "${TOYBOX_KEYSTORE:-}" ]; then
    TOYBOX_KEYSTORE=$root/target/android-own-key.jks TOYBOX_KEYSTORE_PASSWORD=toybox-own
    [ -f "$TOYBOX_KEYSTORE" ] || keytool -genkeypair -keystore "$TOYBOX_KEYSTORE" -storepass "$TOYBOX_KEYSTORE_PASSWORD" \
        -alias toybox -keyalg RSA -keysize 3072 -validity 10000 -dname "CN=Sky Toybox (own build)"
fi
export TOYBOX_KEYSTORE_PASSWORD
"$tools/apksigner" sign --ks "$TOYBOX_KEYSTORE" --ks-pass env:TOYBOX_KEYSTORE_PASSWORD \
    --out "$dist/sky-toybox-$version-android.apk" "$work/aligned.apk"
rm -f "$dist/sky-toybox-$version-android.apk.idsig"
echo "$dist/sky-toybox-$version-android.apk"
