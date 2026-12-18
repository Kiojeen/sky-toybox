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
