# Items: furniture and other things to place

What the **Items** panel in World places, and where it comes from. The game lets players put these
things down in shared spaces; the app puts them into any level or the studio, as many as one likes.
It neither reads nor changes a space in the game.

Code: `crates/items` (the list and the sets; no window), `src/stage/build.rs` (placing, the grid,
walls), `src/sections/studio/furnish.rs` (the panel) and `arrange.rs` (several things at once).

## The game's list

`Resources/PlaceableDefs.json` lists what can be put down, 461 rows.

| Field | What it is |
| :-- | :-- |
| `name` | Short name, used by levels |
| `outfit_name` | The item's name among the outfits, which projects keep |
| `mesh`, `scale`, `shader` | How it looks. Drawn at `scale` times the mesh, in level units, with the mesh's zero point at the item's position |
| `diffuse1Tex`, `diffuse2Tex` | The grain (stone, wood, or plain white) and the colours. The second is read at the mesh's fourth set of texture coordinates and multiplied with the first, as on objects of levels. 351 items have one |
| `allow_scale` | Only the cube, cylinder and sphere of the building set may be stretched |
| `face_away` | 12 items (pianos, boats, floats, the snowman): turned away from whoever puts them down, all others towards them |
| `face_down` | 38 items whose underside goes against what they are put on: what hangs on walls, and the middle part of the snowman |
| `placement_rot_offset` | The turn an item starts with, in degrees. The ten rows with one are mostly paintings, which are modelled upright and laid on their back this way |
| `yOffset` | 14 for kites, 0.25 for one book, 0.03 for murals. What the game does with it is not known; the app leaves it out |

**Which way things face.** At no turn, chairs, beds and drawers look towards -Z. Things for walls lie
on their back: their face is +Y and their top edge +Z. This was seen by drawing them from both
sides. The app therefore hangs a thing with +Y along the way out of the wall and +Z up.

The categories in the file are many and uneven, so the app sorts them onto shelves of its own
(`items::Shelf`). Those marked `Hidden` are left out.

## In a scene

An item is a prop like any other, with the game's name for it noted (`PlacedItem`). It can be
moved, turned, sized, coloured, grouped, locked, filmed and exported. A click places it on free ground
in view, or on a free wall for things that hang; a drag puts it where it is let go.

The magnet over the picture keeps things to a grid of one sixth of a level unit, the step the game
builds in, and turns to 22.5 degrees. Ctrl does the opposite while it is held. The arrow keys,
Page Up and Page Down go by the same step, comma and full stop by the same turn.

Up to 0.6 the app had a section called Spaces, with designs for shared spaces, shared memories and
messages. Projects from then open, with everything that was placed; the rest is not read, and is gone
from the file once it is saved again.
