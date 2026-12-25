# Work by an agent

`sky-toybox mcp` is a server for the Model Context Protocol. An AI agent starts it, talks to it
over standard input and output, and makes films, music and outfits with the same stage, kids,
cameras, sounds, instruments and encoder as the sections of the app, without a window.

## Connecting

Preferences, **Agents**, has the lines for the installed program, ready to copy. For Claude Code:

```
claude mcp add --scope user sky-toybox -- /path/to/sky-toybox mcp
```

Other agents take a command (`sky-toybox`) and its arguments (`["mcp"]`). The server needs the game
and a graphics card, as the app does, and finds the game the same way (`SKY_PATH`, the folder from
the preferences, Steam). Use a release build: a debug build draws slowly.

What the agent looks at, pictures of the game among it, goes to whoever runs the agent's model.

## What it offers

| Tools | For |
| :-- | :-- |
| `guide` | Units, directions, cameras, light, and a way of working. Agents should read it first |
| `find` | Levels, the music each level plays (`music`), emotes (the project's own animations too), clips, clothes (with their dyes, and for an instrument or tool the clips of taking it out, playing and putting it away), dyes, spirits and guides that can be worn whole, props, items to furnish with, sounds, instruments, sheets, textures; spots, lights and things of one level |
| `set_film`, `set_scene`, `set_kid`, `set_prop`, `set_shot`, `set_title`, `set_sound` | Make a thing, or change the one that is named. `set_kid` also dresses: as one of the spirits (`as_spirit`), pieces on and off, dyes by hex or bench name, size, cape level, the starter outfit. `set_sound` takes the sheet at hand |
| `look`, `preview`, `listen` | Pictures of a place, pictures of the film, and how loud a sound (or the sheet at hand) is as it goes on |
| `film`, `remove`, `undo` | The film in words; taking things out; taking back a change (`what: sheet` for the music) |
| `save_film`, `open_film` | Projects (`.skytoy`) that open in the app |
| `export`, `export_status`, `export_stop` | The video |
| `set_sheet`, `set_notes`, `sheet` | The sheet of music at hand: name, tempo, bar, key, layers with instruments; notes put in, changed, removed, copied or quantised; the sheet read back in words and in note text |
| `open_sheet`, `save_sheet`, `export_sheet` | Sheets of the person, the project, tunes, Sky Studio, Sky Music and MIDI files come in; they go out as the app's own file, Sky Studio, Sky Music, note text, MIDI, wav, MusicXML or PDF |
| `suggest` | What the suggestions and the dice make of a kid's outfit (looks, pieces for one slot, around a colour, random, a score), and wearing one |
| `portrait` | A contact sheet of a kid from several sides, in an emote, under a light |
| `print_check` | The kid as a solid figure for a printer: watertight, stands, overhangs, thin walls, material, fit on the bed |
| `export_texture` | One of the game's textures as a PNG into a folder of the person's own |

Levels and world views need nothing new: `set_scene`, `look` and `find` (spots, lights, things)
already cover them.

## How it behaves

- A request that fails changes nothing, and the answer says in words what to give instead. Unknown
  fields are refused, so a misspelt one is not lost silently.
- A shot's number is its place in the film. Scenes, kids and shots can also go by name.
- `set_shot` tells where every kid is in the picture and whether the camera is inside a hill, so
  that an agent can mend the sums before it asks for a picture.
- Files are never written into the game's folder, and never over another file unless `overwrite`
  is set.
- A video is drawn between two requests. When the agent leaves while one is being written, it is
  finished first.
- The sheet at hand lives in the server, apart from the film, with its own undo. Every change to
  it works on a copy and is kept only if all of it went well. `open_sheet` and `set_sheet` with
  `new` can be taken back too.
- Sheets are saved among the person's own sheets in Sky Toybox unless a path is given, so they
  show up in the Music section. A sheet used as a sound in a film is drawn to a wav among the
  app's sounds, as the app does.
- Kids need a scene. A scene with a studio backdrop needs nothing but a name. Suggestions never
  change a kid unless `wear` says which result to put on.
- The server does not touch the app's window, the running game or the network. It does not play a
  sheet in the game or press keys; that is the auto-player's, in the app.
- Not offered: ogg files (the app has no encoder for them either), the staff notation and the pads
  as pictures (they are drawn by the app's window) and anything over the network.

## What was learnt by filming with it

- A kid is 15 units tall with its eyes at 13.2; height -2 to 2 multiplies that by 0.64 to 1.36.
- A small kid rides on a tall one's back with the pose `Carry Pose Top2`, about 8 units up and 2
  behind, while the tall one walks. Marks less than 8 units over the ground snap to it.
- For a hug between a tall and a small kid, the tall one sits or kneels, 5 to 6 units away.
- In levels with strongly coloured light, such as the wasteland, the lighting Studio Neutral keeps
  skins and capes readable.

## What was learnt by making music and outfits with it

- Notes go in as text, a bar to a line: words such as `A1 B2:0.5 C1+C3:2!70` are keys (`+` joins
  keys that sound together), `:` the beats it lasts, `!` the loudness, `.` a rest, and `@4:2.5`
  moves to bar 4, beat 2.5. A word moves the cursor on by its length, so the text that `sheet`
  writes goes back through `set_notes` unchanged. Keys are pad names, `#7` for a number, or `=C4`
  for a pitch.
- The key of the sheet raises every note, so a pad's name stays the same when the key changes.
- Wearing a piece takes off the dyes of its slot, as the closet does; give the dyes after it.
- A held instrument or tool lists `take out`, `hold`, `play` and `put away` as `pack/clip` in `find clothes`; give one of them as `emote`. The prop stays on the back while the kid mimes it.
- Emotes have levels 1 to 4: 1 and 3 are animations of their own, 2 and 4 are those with particle effects. `find emotes` lists the levels of each; `emote` with `level` on `set_kid`, an act of `set_shot` and `portrait` asks for one. Without `level`, an emote with levels plays level 1 or 3, without effects. The emote's sounds play with it in a film and in an export.
- `as_spirit` takes the clothes and height of a spirit; wear and dye after it to change a piece.
- The dice take their seed from the clock; the answer tells it, so a roll can be asked for again.
