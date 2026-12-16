# Films by an agent

`sky-toybox mcp` is a server for the Model Context Protocol. An AI agent starts it, talks to it
over standard input and output, and makes films with the same stage, kids, cameras, sounds and
encoder as the Film section, without a window.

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
| `find` | Levels, emotes (the project's own animations too), clips, clothes, props, sounds; spots, lights and things of one level |
| `set_film`, `set_scene`, `set_kid`, `set_prop`, `set_shot`, `set_title`, `set_sound` | Make a thing, or change the one that is named |
| `look`, `preview`, `listen` | Pictures of a place, pictures of the film, and how loud a sound is as it goes on |
| `film`, `remove`, `undo` | The film in words; taking things out; taking back a change |
| `save_film`, `open_film` | Projects (`.skytoy`) that open in the app |
| `export`, `export_status`, `export_stop` | The video |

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
- The server does not touch the app's window, the running game or the network.

## What was learnt by filming with it

- A kid is 15 units tall with its eyes at 13.2; height -2 to 2 multiplies that by 0.64 to 1.36.
- A small kid rides on a tall one's back with the pose `Carry Pose Top2`, about 8 units up and 2
  behind, while the tall one walks. Marks less than 8 units over the ground snap to it.
- For a hug between a tall and a small kid, the tall one sits or kneels, 5 to 6 units away.
- In levels with strongly coloured light, such as the wasteland, the lighting Studio Neutral keeps
  skins and capes readable.
