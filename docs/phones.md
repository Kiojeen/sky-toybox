# Phones and tablets

The app runs on Android 11 and later, on 64-bit ARM and a graphics chip with Vulkan 1.1. There is
also a build for [iPhone and iPad](#iphone-and-ipad), which no device has run yet. It is the
same program as on a computer, not a smaller one: every section is there except Live, which needs
the PC game running beside it, and Home, whose list of projects is under More. It starts in Avatar.
The layout does not know which system it is on. Where this page speaks of Android's way of doing
something, the part about iPhone and iPad says what is different there.

## Installing

Open the `.apk` on the device and allow the browser or files app to install it. Over a cable,
`adb install sky-toybox-…-android.apk` does the same.

The app has nothing of the game in it. It finds the Sky that is installed on the device and reads its
files from there as it needs them. Nothing is copied, and an update of the game is there at the next
start.

### How the installed game is read

- Android 11 and later hide other apps from an app that does not ask for them. The manifest asks for
  the apps the home screen shows, and `ToyActivity.installedSky` looks for the game among them.
- The game is a package with the program and one for each part of its files, `split_initial.apk`,
  `split_dawn.apk` and so on. Android lets every app read installed packages. The game's own data,
  with the account in it, is out of reach, and the app does not try.
- `data::game::apk` lists what is in the packages, and `data::files` shows that below the path
  `/Sky on this device` with the folders of the PC version. **Code that reads the game's files uses
  `data::files` in place of `std::fs`**, or it works only on a computer.
- The level, mesh, animation and sound files are the PC's. Three things are not: textures are ETC2 and
  EAC (`data::game::etc`), the words are in Android's `resources.arsc` (`data::world::arsc`), and the
  tables for decoding sounds are in `libfmod.so`.
- Android can be ahead of the PC. Version 0.35.6 brought skeletons and animations of version 13: the
  bones begin four bytes later, and some clothes only name their bones and leave the places to
  `CharSkyKid_Skeleton.animpack` (`data::game::mesh`). A reader that misses this shows the kid in its
  rest pose, arms through the cape.
- What the game downloads after it is installed, such as some extra music, is in its own data and so
  is missing. The PC version has that.

To try it on a computer, point the app or any test at a folder with the game's packages:

```
SKY_PATH=folder cargo run --release
```

### The PC version instead

- Copy the whole folder from Steam, or a zip of it, to the device by cable, memory card or any app
  that sends files. Then choose it in the app, which takes its own copy, about 5 GB, and leaves out
  programs.
- Or copy it by cable straight to `Android/data/io.github.kiojeen.skytoybox/files` on the device
  and press **Look again**. This needs the room only once. Not every computer shows that folder.

`fmod.dll`, beside the folder `data`, has to come along for the sounds. It is only read. Either copy
belongs to the app and goes away when the app is removed.

## The shapes of the window

`ui::Form` follows from the size of the window alone, so a narrow window on a computer looks like
a phone, and tests do not need one.

| Form | When | Layout |
| :-- | :-- | :-- |
| `Wide` | Tablets sideways, computers | The panels on both sides |
| `Tall` | Phones, and tablets held upright | The view, a row of tools below it, and a sheet that a tool brings up; sections in a bar at the bottom |
| `Low` | Phones held sideways | Rail at the left, view, one panel at the right |

Upright, Avatar and World have a view that fills the screen (`Section::fills_the_screen`): the
tools lie on it as a card, and so do a few round buttons (`src/shell/small.rs`, `src/stage/hand.rs`).
Whatever is tapped or placed in World offers what can be done with it. World begins with cards of
the levels (`src/sections/studio/worlds.rs`). The other sections have a head with their name. The bar
holds four sections and More, a page with the rest, the project and the app (`src/shell/more.rs`).

What to use when adding to a section:

- `Panel::icon` for its picture in the row of tools, and `Dock::on_phones` for their order. The
  first one should be what most people come for.
- `ui::form::in_head` for buttons in the head of a sheet, beside its name.
- `ui::theme::control()`, `row()` and `radius()` for sizes: they are larger and rounder on a phone.

- `ui::form::bar` for a row of buttons: it slides on a phone. `bar_end` puts the last ones at the
  right where there is room.
- `ui::form::dialog` for a window over the app: never wider than the screen, and it scrolls.
  `ui::form::buttons` for its last row.
- `Panel::flows` for a panel with a search field or filters above a list: on a phone all of it
  scrolls as one, so the list gets the room.
- `ui::form::row_sense` for anything in a list that can also be dragged. What senses a drag takes the
  swipe from the list, and the list cannot be scrolled by a finger that lands on it.
- `ui::form::dialog_with` when a dialog has one button that everything leads to: it stays in sight.
- `phone::HERE` for what only makes sense with or without a phone's system, such as names of keys.
- `Section::is_here` and `Panel::is_here` leave out what cannot work on a phone.

## Touch

One finger turns, two pinch and slide, a long press is the right mouse button. Walking and flying
have a stick under the left thumb and buttons under the right; a finger anywhere else looks around
(`src/stage/fingers.rs`). Back closes what is open, then stops
walking, then goes to Avatar, then leaves.
The tutorials have words of their own for fingers (`TOUCH` in `src/shell/guide/mod.rs`).

The sheet is pulled by its head: shut, half or nearly all of the screen. A tap on its lit tool, its
cross and Back close it. On the instrument pad every finger is a key of its own (`src/sections/music/pad.rs`).

Taps, steps of a value, keys of the pad, held emotes and finished or failed work are felt.
`core::device` answers egui's own reports of clicks and changes, so a new button needs nothing;
`phone::feel` is for the rest. It uses the system's own feedback, which follows the phone's setting,
and **Preferences** turns it off.

While somebody plays by hand, sound goes out through AAudio's quick way
(`crates/audio/src/player/quick.rs`). The usual one is late enough to be heard.

## Coming and going

Android ends apps in the background without a word. On leaving, the app writes down the open
project and the camera, and the next start goes on with them, in Avatar. Only after an error does it
ask first. The screen stays on while a film plays or is written and while files are copied.

A film is only written while the app is in front.

## Files

An app may put files only into the shared folders, and each takes only its own kind: pictures in
`Pictures`, films in `Movies`, sounds in `Music`, everything else in `Documents`, each in a folder
`Sky Toybox`. Android refuses a half-written file under another name there, so films are made in
the app's own folder and copied when they are done. Every note about a finished file has **Share**.

## Graphics

- Only one of Vulkan and OpenGL may ask Android for the window, so `render::headless::backends`
  chooses before the window is made. The shaders need Vulkan; the OpenGL path only shows why it
  does not go on.
- Phones read the textures of the game's Android version as they are. Few read the PC version's: those
  are unpacked, and the ones of 1024 pixels and more start from the next smaller size, which keeps
  levels to the memory they take on a computer.
  `TOYBOX_PLAIN_GPU=1` does the same on a computer, for trying it, and so do most computers with the
  Android version.
- The picture's detail follows the speed of the device, as on a computer.

## Building

`packaging/android/package.sh` builds and packs the app without Gradle. It needs the Android SDK
with a platform, build-tools and an NDK (`ANDROID_HOME`), a JDK, and Rust's target
`aarch64-linux-android`:

```
python3 packaging/licences.py target/LICENCES.txt
packaging/android/package.sh target/LICENCES.txt target/dist
```

`crates/android` is the library the system loads, `crates/phone` what the app asks of the system,
and `packaging/android/src` the Java side of that: the window's edges, the keyboard, files.

Pictures of every section and panel at the size of a phone, without one:

```
TOYBOX_SHOT_DIR=target/shots cargo test --lib -- --ignored pictures_of_small_screens pictures_of_every_panel_on_a_phone
```

The emulator's Vulkan driver is one wgpu leaves out as not sound, and it crashes on a call that
real drivers accept. The app was tried there with a patched wgpu, so **no real device has been
tried yet**: speed, heat, sound latency and pinching with two real fingers are unproven.

## iPhone and iPad

For iOS and iPadOS 16 and later. **It has been type-checked only**, on a computer without Apple's
tools: whether it links, starts and draws is unknown until the workflow has run once
(`docs/releases.md`), and how it feels until somebody has it in the hand.

### Installing

1. Get `sky-toybox-…-ios.ipa`: **Actions**, **Release**, **Try iPhone and iPad**, then `for-ios` at the
   bottom of the run's page. It comes in a zip file.
2. Install it with AltStore, SideStore or Sideloadly, which sign it with your own Apple ID on the way.
3. On the device, turn on **Settings, Privacy & Security, Developer Mode**, and trust your Apple ID
   under **Settings, General, VPN & Device Management**.

With a free Apple ID the signature lasts seven days. Installing it again, or having the tool renew
it, keeps the app's files; removing the app removes the copy of the game and the projects with it.

### The game

An app here cannot read the files of another, so **the Sky installed on the device cannot be used**. It
takes a copy of the PC version, about 5 GB: the whole folder that Steam opens with **Manage, Browse
local files**. The window **Bring your copy of Sky** has both ways:

- Over a cable: in Finder on a Mac, or in Apple Devices or iTunes on Windows, choose the device, then
  its files, and drop the folder on Sky Toybox. Then **Look again** in the app. This needs the room
  once.
- From anything the Files app shows, such as iCloud Drive or a USB drive, as a folder or a zip file.
  The app makes its own copy, so this needs the room twice until you delete the first.

`data::paths` puts saved paths right after an update of the app, because the system then moves its
folder. The copy of the game is left out of the device's backups.

### What is different in the program

- `src/main.rs` starts it, as on a computer. `phone::start` has to be first: it says where files go.
- `crates/phone/src/apple` has the edges, the keyboard, the picker, the share sheet and the motor. winit's
  view takes only plain keys, so a text field that nobody sees does the typing, with suggestions and
  other scripts, and `typing.rs` tells what has changed in it. Back is a swipe from the left edge.
- `phone::READS_INSTALLED_SKY` tells it from Android. `phone::HERE` is true on both.
- Finished files go to **On My iPhone, Sky Toybox** in the Files app, in a folder for each kind. **Share**
  puts pictures and films into Photos.
- A file chosen from another app is a copy, and saving would not reach the first one, so such a project
  asks for a new place to be saved in.
- Sound plays also when the ringer is off. While somebody plays by hand the buffer is a quarter as long
  (`crates/audio/src/player/session.rs`).
- Graphics go through Metal.

To check the types without a Mac: `rustup target add aarch64-apple-ios`, and give `cargo check` a
`CC_aarch64_apple_ios` that writes empty objects, as nothing is linked.
