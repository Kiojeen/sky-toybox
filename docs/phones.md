# Phones and tablets

The app runs on Android 11 and later, on 64-bit ARM and a graphics chip with Vulkan 1.1. It is the
same program as on a computer, not a smaller one: every section is there except Live, which needs
the PC game running beside it. There is no build for iPhone and iPad: that takes a Mac with Xcode.
The layout does not know which system it is on, so it would serve there as well.

## Installing

Open the `.apk` on the device and allow the browser or files app to install it. Over a cable,
`adb install sky-toybox-…-android.apk` does the same.

The app has nothing of the game in it. On the first start, **Bring Sky here** says how to copy the
Steam version's folder over:

- Copy the whole folder, or a zip of it, to the device by cable, memory card or any app that sends
  files. Then choose it in the app, which takes its own copy, about 5 GB, and leaves out programs.
- Or copy it by cable straight to `Android/data/io.github.kiojeen.skytoybox/files` on the device
  and press **Look again**. This needs the room only once. Not every computer shows that folder.

`fmod.dll`, beside the folder `data`, has to come along: tables needed to decode most sounds are in
it. It is only read. The copy belongs to the app and goes away when the app is removed.

The game's own Android version is not read. Its files are packed for phones in other formats, and
Android keeps them from other apps.

## The shapes of the window

`ui::Form` follows from the size of the window alone, so a narrow window on a computer looks like
a phone, and tests do not need one.

| Form | When | Layout |
| :-- | :-- | :-- |
| `Wide` | Tablets sideways, computers | The panels on both sides |
| `Tall` | Phones, and tablets held upright | View above, one panel below with a strip of names, sections in a bar at the bottom |
| `Low` | Phones held sideways | Rail at the left, view, one panel at the right |

What to use when adding to a section:

- `ui::form::bar` for a row of buttons: it slides on a phone. `bar_end` puts the last ones at the
  right where there is room.
- `ui::form::dialog` for a window over the app: never wider than the screen, and it scrolls.
  `ui::form::buttons` for its last row.
- `phone::HERE` for what only makes sense with or without a phone's system, such as names of keys.
- `Section::is_here` and `Panel::is_here` leave out what cannot work on a phone.

## Touch

One finger turns, two pinch and slide, a long press is the right mouse button. Walking and flying
have a stick under the left thumb and buttons under the right; a finger anywhere else looks around
(`src/stage/fingers.rs`). Back closes what is open, then stops walking, then goes Home, then leaves.
The tutorials have words of their own for fingers (`TOUCH` in `src/shell/guide/mod.rs`).

## Coming and going

Android ends apps in the background without a word. On leaving, the app writes down the open
project, the camera and the section, and the next start goes on there. Only after an error does it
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
- Few phones read the PC game's packed textures. They are unpacked, and those of 1024 pixels and
  more start from the next smaller size, which keeps levels to the memory they take on a computer.
  `TOYBOX_PLAIN_GPU=1` does the same on a computer, for trying it.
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
