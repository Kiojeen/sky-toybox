# Sky Toybox: notes for agents

One desktop app (Rust, egui 0.37, wgpu 30) for *Sky: Children of the Light*: dress kids, explore
levels, make short films, browse and edit textures and sounds, print figures. Unofficial; it ships
no game content and reads everything from the user's own install at run time.

## Hard rules

- Never commit game files or anything decoded from them: textures, sounds, meshes, shader text,
  string tables, or screenshots that show them in bulk. Findings go in `docs/` in your own words.
- Never write into the game's folder.
- No personal paths, names or e-mail addresses in the repo.
- Anything visible in the UI works. No placeholder buttons, no "coming soon".
- Shaders are our own WGSL. The game's SPIR-V may be read to understand an effect, not copied.

## Layout

| Crate | What lives there | May depend on |
| :-- | :-- | :-- |
| `sky-data` | File formats, install index, outfits, animation, scene file types, paths | nothing here |
| `sky-audio` | FMOD banks, decoding, effects, playback | data |
| `sky-ui` | Theme, icons, widgets, docks | data |
| `sky-exchange` | Model files in and out (FBX, glTF, OBJ, COLLADA, Blender) | data |
| `sky-suggest` | Outfit suggestions | data |
| `sky-render` | Stage and level renderers | data, exchange |
| `sky-film` | Film model, camera language, encoding | data |
| `sky-print` | Watertight solids, stands, checks, STL/3MF | data, exchange |
| `sky-toybox` | The app: shell, shared scene, one module per section | all |

Keep files under about 1,000 lines and split by what a reader looks for. Core crates have no UI.

## Style

- Comments say what the code cannot: units, why a constant has its value, what the game does.
  Plain sentences. No decorative banners.
- Parsers return `Err` on bad input and never panic. Check sizes before allocating.
- Work that can take longer than a frame runs on a worker with progress and cancel.
- UI text is short, sentence case, no emoji, no exclamation marks. British spelling
  ("colour", "grey") as in the source apps.

## Tests

- `cargo test -p <crate>`. Tests that need the game call `sky_data::testing::sky_root("name")` and
  return early when there is no install (CI has none). Tests that need a GPU call
  `sky_render::headless::gpu()`.
- The game is found through Steam's library folders or `SKY_PATH`.
- Put large temporary output under `target/`, not `/tmp`.
