# Findings from a second look at the tables

What was found in an install (December 2026) when asking which fields nothing in the app read yet.
Measured, not guessed. Numbers drift with updates. Nothing here is copied from the game.

## Held props

`OutfitDefs.json` gives a prop that is carried more than a mesh. 79 props (76 in the closet) name up to
four movements, and say what the game lets the player do with it.

| Field | Meaning |
| :-- | :-- |
| `takeOutAnimSeq`, `putBackAnimSeq` | The kid bringing the prop out and putting it away |
| `idleAnim` | The stance with the prop out (a single pose) |
| `fastPlayAnimSeq` | A loop for using it: strumming, blowing, shooting a spark, pouring |
| `abilities[].event` | `SocialInstrument` (40 props), `SocialPropMenu` (35: umbrellas, camera, shepherd staff, spear, shield, snowboard...), `SocialFireworksMenu` (4), `SocialDarkHornMenu` (1), `SocialPlaceable` (433, props that are only put down in a shared space) |
| `abilities[].type` | The family of an instrument: `melody`, `wind`, `drums`, `bass`; `Violin` is also used by the cello and the cymbals, and the fortune drum has its own |
| `handHoldRunning`, `stationary` | Whether the kid keeps it while running, or has to stand still to use it (pianos, guitars, drums) |

The names are written with a capital (`HarpTakeOut`) but the animation list spells them with a small
letter (`harpTakeOut`), so a lookup has to ignore case. The clips are in the kid's own packs
(`CharKidAnimProps`, `_B`, `_External`, `CharKidAnimEmote_C`). Clips of the same names exist for the
prop's own skeleton in `Prop_*` packs; those are for the prop, not the kid. Five names have no clip
(the two bells, and the alternate take-out of the second dundun).

Take-out and put-back clips carry sound events, so a film that plays them already has the sounds.
Umbrellas, the shepherd staff and a few others borrow another prop's loop (`StaffShoot`).

Not done: the renderer keeps instruments on the back, whatever the kid does. A kid miming a harp
therefore holds nothing. The prop would have to follow a hand bone, as the umbrella does when it is
held open.

## Props stowed on the back

How the game seats a prop that rides on the back (read from the game's attach routine, which takes the
item's three numbers and a bone):

* The bone is the cape root (`M_WingBRoot`). The origin is `propOffset` taken in that bone's frame, whose
  X runs down the cape, Y sideways and Z toward the front, so the usual negative Z puts the prop behind
  the cape root. The turn is `propRot` in degrees as Z, then Y, then X, applied in that frame. A mesh of
  a prop without a skeleton is then given a fixed swap of axes (its X sideways, its Y up the back, its
  Z away from the back), so a harp or guitar authored upright and facing out lies flat with its face
  showing and `propRot.z` is how far it is slung across the back: 45 degrees for the guitars and lutes.
  The three values add up over every equipped item, as the other outfit offsets do.
* A prop with a skeleton of its own (umbrellas, pianos, the xylophone, the clapboard) keeps a clip in
  its mesh. The mesh stores the pose the artists modelled, not the carried one: the second piano
  stands with its lid open 4 to 6 units off the back. It is carried folded, in the pose its take-out
  clip starts from (frame 1 of the piano, 0 for umbrellas, where the close hold is the same pose). The
  hold frame named for the put-back falls one frame short of closed in the pianos, so the start of the
  take-out is the frame to use. Reskinned pianos carry no clip list of their own and share the take-out
  of the first by name (`PianoTakeOut` / `pianoTakeOutProp`).
* The two pianos are one model. Posed by frame 0 of the shared clip, with the clip's root turn and offset
  (the root bone's bind in the second piano's file), the first piano's vertices fall on the second's,
  half of them within a hundredth of a unit. The second was then given a new skin in which the lever,
  the stand and most of the lid are welded to the body bone and weighted to it: its body is one shell of
  1,100 vertices weighted to the body bone, and only the lid pieces follow the hinge bones. Folded by
  the clip, the first piano stays whole (no edge stretches) but the second is torn: its edges stretch
  up to 7 times, the body stays open and the lid pieces fold across it. Handing it the first's weights
  by the nearest vertex is worse. What the game shows for it is not known, so the app carries it
  unfolded, in frame 0 of the clip, standing against the back 2.8 units deep: a whole piano with its
  lid up. A prop whose own skin the clip stretches by more than twice (`fold_stretch`) gets that
  treatment, and a test keeps every instrument below it.
* Folded in its clip, the piano is 4.6 wide, 3.2 tall and 2.2 deep, and with its offset of 1.5 behind the
  root its back face lies on the cape root: the numbers were made for that pose. In the stored open pose
  it reaches 6.3 units behind the back.
* Umbrellas are the exception: seated with the axis swap they stand up through the head, and without
  it they lie slung across the back with the hook on the shoulder and the Lily pad flat on the back, as
  in the game. Their meshes are modelled lying along the cape's Y. Everything else seen so far follows
  the swap.
* Not settled: the xylophone folds to a slab thin along its own Y, which the swap stands on edge, so it
  juts out 2.8 units like a shelf; a few props that are not instruments or umbrellas (the flag, the pony and the
  message bottle) show their meshes far from the back. Whether the game does the same is
  not known. Held in the hands the game uses the hand tip bones (`R_handTip`, `L_handTip` for a
  left-handed prop) with a fixed turn of their own; the app does that for umbrellas only.

## Placeables worn on the back

197 props in `OutfitDefs.json` carry `usePlaceableMesh`: the outfit row only names a placeholder sack
(`Prop_Backpack`) and a ramp for it, and the real mesh and textures are in the `PlaceableDefs.json` row
of the same `outfit_name`. That row has two colour textures, and the game's mesh shader (the one the
level renderer follows) multiplies them: `diffuse1Tex` read at the first set of texture coordinates,
`diffuse2Tex` at the fourth. Either can be `White`.

* The second texture is never a picture of the object: it is a ramp (`StoneRamp`, `CharRampLNY`,
  `PropRamp...`), a block of colour columns lit from top to bottom, or a grunge map. A mesh picks its
  column with a constant `u` in the fourth set and its shade with `v`, so the fourth set of a brazier
  is a thin vertical strip of the ramp. The first set is the stone or wood grain, tiling well past 0..1
  (the broken pipe runs from -2 to 4 across and from -7 to 8 up).
* 170 of the 197 have a second texture. In 162 of those the app read it as the only texture, at the
  first set: stone and wood props came out in stripes and blocks of the ramp's blue and orange, and
  ramps of colour props were read at the wrong place. The remaining eight are white under the ramp
  with equal first and fourth sets.
* Every one of the 170 meshes has a fourth set. The 27 without a second texture need nothing.
* Not settled: the ramp column some meshes choose is dark (the sunlight sandcastles read the grey end
  of `CharRampEvents2`), so they come out nearly black. The game may add something the tables do not
  show.

## Pieces that come in two

Some worn items are drawn with a second item that the closet never lists. Nothing in the tables links
them: the second one has `inCloset` false, the same slot, and its name is the first one's with a word added.

* **`Strokes`** (3 items): the Starry scarf, mask and earrings of the Van Gogh season. The item itself
  only draws a dark navy, soft-edged swirl (the top rows of `S31StarryAlpha` are that shadow, fading in
  alpha), which looked like a texture that failed to load: a black blur round the cape. The brush
  strokes in blue and yellow are the `...Strokes` item, with the same texture, the `AvatarScrollAlphaTest`
  shader (cut-out at an alpha of about 0.4) and `u_scrollSpeed` 0.035 (0.1 for the earrings), so they
  drift along the mesh. The strokes are painted colours, so the dyes of the scarf do not apply.
* **`Ears`** (2 items): the cat ears of the Mischief cat hair and of the Ivory hat hair. The hair is a
  clipped shader, so a hat does not push through it; the ears are plain and left out of that.

Every texture an item names (diffuse, attribute, mask and second colour) is in the install and decodes.
The only gaps in the table are four pieces that name a mesh the install does not hold
(`Neck_AP31StrawHat`, `IvoryBasket`, `Wing_MaskRampEffects`, `NPC_SkinnyIntellectualShawlUp`) and a
normal map (`Upnormal`) on a hidden prop that the app does not read.

Not settled: two tails (`Tail_MoonlightRabbit`, `Tail_AP27ManateeTail`) sit behind the hips under the
default cape and show no change in a full-body picture; the sandcastles and the black spider-web and
classic black capes are as dark as their ramps say.

## Emotes

* `CollectibleDefs.emote_category` groups the 118 emotes as the game's menu does: gesture, somber,
  cheerful, performance, dance and group. Headings exist in the strings (`emote_category_<x>`).
* `max_level` is 4 for most emotes (6 for the wave and cry), but the animation list only has clips for up
  to three sets of them. Set 1 is level 1, set 2 is level 3; levels 2 and 4 are the same clip with its
  particle effects. Sound events agree, named for levels 1, 3 and 5 only. See `docs/emotes.md`.
* Set 2 is longer than set 1 in many emotes and has its own sound events and effects, so it is a different
  take rather than a stronger version of set 1.
* `speedMult` is `[0.0]` for all but a handful: not a pace for the emote.

## Star maps

`Constellations.json` holds 50 maps: seven realms, 31 seasons, a memorial, "the light" (22 plain stars)
and ten friend maps. Only the friend maps have no name in the strings. Each spirit star has a hint key
whose string says where to find the spirit; one hint has no string. Realm and season maps together
list 199 spirit stars (emotes, season spirits and guides).

## Seen and left alone

* **Dye cost**: 476 pieces with a primary dye carry `first_region_cost` (1 to 4) and 236 a
  `second_region_cost`. No unit is given in the files, so showing it would be a guess.
* **Placeable behaviours** (`PlaceableDefs`): `light_params` (11), `flame_params` (23), `candle_params` (7),
  `on_off_toggle_params` (25), `tea_set_drink_params` (10) and `instrument_params` (4). They describe how
  the game's shared-space items glow, burn and pour; the app draws props still.
* **Personality letters and catchphrases** (`16_personality`, `trust_personality`, `custom_action`) exist for
  hundreds of characters, mostly the staff avatars. Not shown, for the reason in `game-data.md`.
* **Daily and world quests** (404 and 366 rows), **behaviour trees**, **social prompts**: game logic.
* **Level classes**: levels also hold clocks and bells (`ClockTower`, `ClockBell`), a market
  (`FarmersMarket`), water, wind and fog volumes, and many trigger classes. The level explorer shows
  meshes, lights, spirits, creatures and cameras; the triggers have no look of their own.
