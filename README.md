# Sky Toybox

One desktop app for playing with the world of *Sky: Children of the Light*: dress kids, walk through
levels, furnish your nest, make short films, look into textures and sounds, play the instruments,
and print figures. It reads everything from your own copy of the game and ships none of it.

> Unofficial and made by a fan. Not affiliated with, endorsed or supported by thatgamecompany.
> *Sky: Children of the Light* and everything in it belong to their owners. What you export is
> theirs too: share it within their rules.

## What each section does

| Section | For |
| :-- | :-- |
| **Home** | Recent projects, work found after a crash, tutorials, three example films |
| **Avatar** | Every piece of clothing and every emote in the game, dyes, joint posing, 26 drawing styles, pictures up to 8K, models for Blender and other programs |
| **World** | Levels with their own light, weather, water, clouds, grass and flowers. Walk or glide through them, move the sun, place kids and scenery |
| **Spaces** | Furnish your nest and the shrines where the game lets you build: every item with its points, snapping, sets and a check against the game's limits. Plan shared memories, write messages, and share designs as files. Optional: load your nest from the game and put a design into it; see [docs/spaces.md](docs/spaces.md) before using that |
| **Live** | Follows the running game into each level and lets you fly there by yourself. An optional add-on also shows the people, creatures and light the game has loaded; see [docs/live.md](docs/live.md) before using it |
| **Animate** | Make your own animations pose by pose, from nothing or on top of an emote, and use them like any emote. Import and export them as glTF or motion capture (BVH); see [docs/animations.md](docs/animations.md) |
| **Film** | Shots on a timeline with moving cameras, emotes, walks, titles and sound, saved as video |
| **Textures** | View, adjust, paint over and export any texture. The game's packed atlases open ready cut, with names, crops and colours from their Lua files, and loose pictures can be packed into a new atlas with its own Lua |
| **Audio** | Listen to every sound and piece of music, cut out parts, add effects, save as WAV |
| **Music** | The game's instruments on its own pad, played with the mouse, the computer's keys or a MIDI keyboard. Record and write sheets with several instruments, practise them, read them as staff notation, and exchange them with Sky Studio, Sky Music and MIDI files. Notation goes out as MusicXML, PDF or pictures |
| **Print** | A kid on a stand with a name on it, made solid, checked, and saved as 3MF or STL |

They share one project. The kid you dress is the one you film and print, an animation you make is an
emote like any other, a texture you paint over
is worn at once, a view of a level becomes a shot, and a sound or a sheet goes to the film with one
button. Ctrl+K searches all of it: outfits, emotes, levels, props, textures, sounds, instruments,
sheets and commands.

AI agents can make films too: `sky-toybox mcp` is a server for the Model Context Protocol that lets an
agent choose levels, direct kids and cameras, look at the result and save the video. Preferences,
**Agents**, has what to copy; see [docs/agents.md](docs/agents.md).

New here? The **?** at the top right explains the section you are in, step by step, with the real
controls.

## Running it

Downloads for Windows, macOS, Linux and Android are under [Releases](https://github.com/Kiojeen/sky-toybox/releases),
each with a line on how to start it. [docs/releases.md](docs/releases.md) says how they are made.

You need the game installed (the Steam version is found by itself; for another place, choose the
folder in the preferences or set `SKY_PATH`) and a graphics card with Vulkan, Metal or DirectX 12.
The game's folder is only read, never written to.

On phones and tablets with Android 11 or later the app reads a copy of the PC game's files that you
bring over once; it says how on the first start. [docs/phones.md](docs/phones.md) has the details.

On Windows the app draws with DirectX 12, or with Vulkan or OpenGL where no card does DirectX 12.
Set `WGPU_BACKEND` to `dx12`, `vulkan` or `gl` to choose. If it stops on an error, what happened is
in `crash.txt`: `%APPDATA%\sky-toybox` on Windows, `~/.local/share/sky-toybox` on Linux and
`~/Library/Application Support/sky-toybox` on macOS. A crash inside a graphics driver leaves nothing
there; Windows lists it in Event Viewer.

The app goes online only if you use **Load from the game** or **Post to the game** in Spaces, or
press **Use and check** in the Account window, and then only to the game's own servers with the
session you pasted. The session is kept in memory until the app closes and is never saved.

```
cargo run --release
```

Building needs a current stable Rust, a C++ compiler and `nasm` (for the H.264 encoder). On Linux
also the development files of ALSA, GTK 3, Wayland and xkbcommon:

```
# Arch
sudo pacman -S nasm alsa-lib gtk3 wayland libxkbcommon
# Debian and Ubuntu
sudo apt install nasm libasound2-dev libgtk-3-dev libwayland-dev libxkbcommon-dev
```

To have it in the launcher on Linux, with its icon:

```
cargo install --path .
install -Dm644 assets/icon.png ~/.local/share/icons/hicolor/256x256/apps/sky-toybox.png
install -Dm644 assets/sky-toybox.desktop ~/.local/share/applications/sky-toybox.desktop
install -Dm644 packaging/linux/sky-toybox.xml ~/.local/share/mime/packages/sky-toybox.xml
```

Projects are saved as `.skytoy` files. Scenes from the older Sky Kid Studio open as well.

## The code

`src/` is the app: the frame around the sections, the sections themselves and the 3D scene they
share. The crates beside it know nothing about the app's window: `data` reads the game's formats,
`render` draws kids and levels, `film`, `audio`, `music`, `print`, `spaces`, `account`, `exchange`,
`suggest` and `ui` do what they are called. [CLAUDE.md](CLAUDE.md) has the rules they follow, and [docs](docs) what was learnt
about the game's files.

```
cargo test --workspace
```

Tests that need the game or a graphics card skip themselves when there is none.

## Licence

[PolyForm Noncommercial 1.0.0](LICENSE). Fonts and libraries keep their own licences, listed in
[THIRD-PARTY.md](THIRD-PARTY.md).
