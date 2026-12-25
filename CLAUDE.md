# Sky Toybox: notes for agents

One desktop app (Rust, egui 0.37, wgpu 30) for *Sky: Children of the Light*: dress kids, explore
levels and furnish them, make short films, browse and edit textures and sounds, print
figures. Unofficial; it ships no game content and reads everything from the user's own install at
run time.

## Hard rules

- Never commit game files or anything decoded from them: textures, sounds, meshes, shader text,
  string tables, or screenshots that show them in bulk. Findings go in `docs/` in your own words.
- Never write into the game's folder.
- No personal paths, names or e-mail addresses in the repo.
- Anything visible in the UI works. No placeholder buttons, no "coming soon".
- Shaders are our own WGSL. The game's SPIR-V may be read to understand an effect, not copied.

## Layout

One package: `src/main.rs` starts the app, and `src/` is the app itself: `shell/` (the frame around
the sections), `sections/` (one module each), `stage/` (the shared 3D scene), `agent/` (the MCP
server for AI agents, `docs/agents.md`) and `core/` (project, history, preferences). What does not need the app's window is in `crates/`:

| Crate | What lives there | May depend on |
| :-- | :-- | :-- |
| `data` | File formats, install index, outfits, animation, scene file types, paths | nothing here |
| `audio` | FMOD banks, decoding, effects, playback | data |
| `input` | Synthetic key presses and a look at the screen, per operating system (`docs/autoplay.md`) | nothing here |
| `music` | The game's instruments, sheets and their file formats, MIDI keyboards, sending a sheet to the game | data, audio, input |
| `ui` | Theme, icons, widgets, docks | data, phone |
| `exchange` | Model files in and out (FBX, glTF, OBJ, COLLADA, Blender) | data |
| `suggest` | Outfit suggestions | data |
| `render` | Stage and level renderers | data, exchange |
| `film` | Film model, camera language, encoding | data |
| `phone` | What the app asks of Android, iPhone and iPad: files, keyboard, sharing. Does nothing elsewhere (`docs/phones.md`) | nothing here |
| `android` | The library Android loads; starts the app | the app |
| `items` | Furniture and other things to place: the game's list and small sets (`docs/items.md`) | data |
| `print` | Watertight solids, stands, checks, STL/3MF | data, exchange |
| `capture` | What the layer and the app say to each other, and the local channel | nothing here |
| `layer` | Vulkan layer that runs inside the game; small, passive, built by `live` | capture |
| `live` | Following the game, installing the layer, rebuilding its world (`docs/live.md`) | data, capture |

`packaging/` and `.github/workflows/release.yml` make the downloads: `docs/releases.md`.

Nothing but the app itself is called after the game: the app, its repository and its program are
"Sky Toybox" / `sky-toybox`, while crates, types and functions have no `sky` prefix.

Keep files under about 1,000 lines and split by what a reader looks for. Core crates have no UI.

## Style

- Comments say what the code cannot: units, why a constant has its value, what the game does.
  Plain sentences. No decorative banners.
- Parsers return `Err` on bad input and never panic. Check sizes before allocating.
- Read the game's files with `data::files`, not `std::fs`: on Android they are inside the installed
  game's packages (`docs/phones.md`).
- Work that can take longer than a frame runs on a worker with progress and cancel.
- The window may be a phone: use `ui::form` for rows, dialogs and shapes (`docs/phones.md`), and
  look at `pictures_of_small_screens` after changing a layout.
- UI text is short, sentence case, no emoji, no exclamation marks. British spelling
  ("colour", "grey") as in the source apps.

## Tests

- `cargo test -p <crate>`; plain `cargo test` is the app, `--workspace` everything. Tests that need the game call `data::testing::game_root("name")` and
  return early when there is no install (CI has none). Tests that need a GPU call
  `render::headless::gpu()`.
- The game is found through Steam's library folders or `SKY_PATH`.
- Put large temporary output under `target/`, not `/tmp`.
