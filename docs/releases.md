# Making a release

On GitHub: **Actions**, **Release**, **Run workflow**. Choose the branch (`main`), type a version
such as `0.2.0`, and choose what to make:

| Choice | What happens |
| :-- | :-- |
| Draft release | Builds everything and makes a release only the repository's owners see. Look at it under Releases, then press **Publish** |
| Public release | The same, and public at once |
| Try … | Builds only. The files are at the bottom of the run's page for a while; no release, no new version |

If the version differs from the one in `Cargo.toml`, the run first commits the new one ("Version
0.2.0") to the branch. A version is released once: for another try at it, delete the release and
its tag first. If a build fails, run it again with the same version.

In a private repository only people with access to it can download a release, and a minute on
macOS counts for ten and one on Windows for two of the month's free minutes. "Try" with one system
keeps that small.

## What is made

| File | Made by | Notes |
| :-- | :-- | :-- |
| `…-windows-setup.exe`, `…-windows.zip` | `packaging/windows` | Inno Setup, for one user, no administrator. Opens `.skytoy` files |
| `…-macos.dmg` | `packaging/macos` | For Apple's and Intel's processors in one |
| `…-linux-x86_64.AppImage`, `….tar.gz` | `packaging/linux` | Built on Debian 12, so it needs glibc 2.35 or later |
| `….flatpak` | `packaging/flatpak` | The same program, in Flatpak's sandbox |
| `…-android.apk` | `packaging/android` | For 64-bit ARM, Android 11 and later. Built without Gradle |
| `…-ios.ipa` | `packaging/ios` | For iOS and iPadOS 16 and later, not signed. Only by "Try", see below |
| `SHA256SUMS.txt` | the workflow | |

`packaging/licences.py` gathers the licences of all crates and fonts; every download has the
result in it. `packaging/notes.md` is the text above the list of changes.

The icon is drawn in `assets/icon.svg`; after a change, `packaging/icon.py` makes the files for the
window, Windows, macOS, iPhone and iPad from it. Android has the same outlines as vector drawables in
`packaging/android/res/drawable`: background, foreground and one in a single colour for themed icons.

Nothing is signed by an authority. Windows and macOS therefore warn on the first start; avoiding that takes a
certificate from a recognised authority, or a paid Apple developer account.

## The key of the Android build

Android installs a new version over an old one only if both carry the same signature. Make a key
once, and keep it and its password somewhere safe: without it everyone has to remove the app, and
the copy of the game in it, before the next version.

```
keytool -genkeypair -keystore toybox.jks -alias toybox -keyalg RSA -keysize 3072 -validity 10000
base64 -w0 toybox.jks
```

In the repository's settings, under **Secrets and variables**, **Actions**, put the second
command's output in `ANDROID_KEYSTORE` and the password in `ANDROID_KEYSTORE_PASSWORD`. Without
them the workflow signs with a key it throws away, and says so.

## iPhone and iPad

**Try iPhone and iPad** builds the `.ipa` and then the same app for the simulator, starts that as an
iPhone and as an iPad, and puts a picture of each into `ios-pictures`, next to what the app wrote. A
release does not have the `.ipa` yet: after it has run on a real device, add `ios` to what `publish`
in the workflow needs, "release" to the condition of the job `ios`, and a line to
`packaging/notes.md`.

- It has to be built with Xcode 26. Apps made with the SDK of iOS 27 need UIKit's scene life cycle to
  start at all, and winit 0.30, which makes the window, does not have it. `package.sh` refuses the
  newer Xcode. This ends when winit has scenes and egui uses that winit.
- Nobody signs the `.ipa`. Whoever installs it does so with their own Apple ID
  ([phones.md](phones.md#iphone-and-ipad)). TestFlight and the App Store would take a paid developer
  account.

On a Mac with Xcode 26 and `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`:

```
packaging/ios/package.sh target/LICENCES.txt target/dist
PROFILE=dev packaging/ios/package.sh target/LICENCES.txt target/simulator simulator
packaging/ios/simulate.sh "target/simulator/Sky Toybox.app" target/pictures
```

## The Flatpak's sandbox

It reads Steam's folders and drives under `/mnt`, `/media` and `/run/media`, writes to the folders
for documents, downloads, music, pictures, videos and the desktop, and sees no other programs. So:

- Live tells from the game's log, not from the list of programs, whether the game runs. The add-on
  cannot be installed from there.
- Blender is out of reach. The other model formats and video work.
- Projects and settings that the app keeps by itself are under `~/.var/app/io.github.kiojeen.SkyToybox`,
  apart from those of the other downloads.
- A game in any other place has to be allowed first:
  `flatpak override --user --filesystem=/path/to/folder:ro io.github.kiojeen.SkyToybox`

## Trying the packaging by hand

```
cargo build --release
python3 packaging/licences.py target/LICENCES.txt
packaging/linux/package.sh target/release/sky-toybox target/LICENCES.txt target/dist
packaging/flatpak/package.sh target/dist/*.tar.gz target/dist
packaging/android/package.sh target/LICENCES.txt target/dist
```
