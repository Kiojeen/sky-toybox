# The Live section

Live shows the world the running game has open and lets the user fly through it, apart from the
game's own camera. It works in two stages, and the first needs nothing in the game.

## Following

The game writes a log. `live::follow` reads its new lines for the name of the level that is open,
and looks at the list of running programs to know whether the game is on. The app then opens that
level from the install. Nothing else of the log is kept.

## The add-on

A Vulkan layer (`crates/layer`) that the Vulkan loader puts between the game and the driver. It is
an implicit layer with an `enable_environment`: the loader skips it for every program that does not
have `TOYBOX_LIVE=1`. `TOYBOX_LIVE_OFF=1` keeps it out in any case.

- It passes every call on as it came. The one difference is that buffers and sampled textures also
  get the right to be copied from.
- It notes which buffers, textures, shaders and descriptor sets exist. It copies nothing until the
  app asks for a look. Then the graphics card copies what one frame's draws read, and a thread of
  the layer's own sends it. The game's threads never wait for the app.
- What it sends goes over a local channel only this user can open (`crates/capture`): a socket on
  Linux, a named pipe on Windows. Messages carry a version, and every length is checked before
  anything is allocated.
- Account data, chat, input and network are not read. If the game or its protection refuses the
  layer, that is the end of it: there is no way round, and none should be added.

The app carries the layer, built by `crates/live/build.rs`. "Install the add-on" writes:

| | Linux | Windows |
| :-- | :-- | :-- |
| Library | `sky-toybox/live/` in the user's data folder | the same |
| Word to the loader | `vulkan/implicit_layer.d/toybox_live.json` in the data folder | the JSON beside the library, and a value in the user's own part of the registry |
| Launch options | `TOYBOX_LIVE=1 %command%` | `cmd /c "set TOYBOX_LIVE=1&& %command%"` |

"Remove the add-on" deletes the same things.

| System | Following | Add-on |
| :-- | :-- | :-- |
| Linux, Steam from a package | yes | yes |
| Linux, Steam from Flatpak or Snap | yes | no: the sandbox has a home folder of its own |
| Linux, the app itself from Flatpak | yes, going by when the log last grew | no: the loader does not look into the app's sandbox |
| Windows | yes | yes |
| macOS | yes | no: the game draws with Metal, and the system keeps others out of a signed program |

## From a frame to a world

`live::world` turns the copies back into things:

1. The game ships a description of each shader's inputs. With it, constants and vertices have names.
2. Draws whose mesh size and place match an object of the level are that object. The app draws it
   from the install, at the place the game has it.
3. For the rest, `live::spirv` runs the game's own vertex shader on the captured data, up to the
   point where the camera comes in. That gives skinned and swaying shapes in the level's space.
4. Textures are matched to files of the install by their size and a few copied bytes. Only those
   that are in no file are copied whole.
5. The rest goes to the level renderer as guests (`render::level::guests`) and is drawn in the
   level's own passes. The light is the level's, changed as the game has changed it.

Kids, light beams, flames, auras, portals, trails and embers have looks of their own in the game, so
`world::material` knows them by the name of their shader and `render` has a small shader of its own
for each. How a thing is laid over what is behind it (covering or adding light) comes from the
blend factors of its pipeline, which the layer reports since version 2 of the messages. Things that
are blended but whose picture is not known are left out: they would be white squares. So are the
skirts the game lays under objects to soften where they meet the ground, as they flicker against it.

Known differences: flames and auras are cards turned to the game's camera, not to the user's. The
small lights near a kid are guessed. Single effects that have no shader here look plainer.

## What it costs the game

A look is short, but the app draws a second world, and on a computer with one graphics chip both
share it. "Go easy on the game" (on at first) draws at 0.7 of the size, without screen reflections,
and `share` spaces the pictures by what one costs, so the app has the card under a third of the
time, if a picture takes no more than about 35 ms.

A copy of the layer from before version 2 is not understood by a newer app, and the reverse: the
section then offers to update the add-on, and the game has to be started again.

## Trying it without the game

`crates/layer/tests/watching.rs` draws with the layer on and off and compares the pictures.
`crates/live/tests/` has a stand-in game that draws a level from the install through the layer, and
checks what is rebuilt from it. The app's `live::` tests tell the section what the game would say.

## Keeping a moment

"Keep this moment" makes a scene of the project: the level, the events that run, the sun's place,
and everything the game had added as models beside the project (the 64 nearest). Not kept: the
sun's and the sky's colours, and objects of the level that the game had moved.
