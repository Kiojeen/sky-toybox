# What the game's files hold

Notes from reading one install (updated December 2026: seasons 2 to 32, strings up to 33). Counts
will drift with updates. Everything here is read at run time by `data::world`; nothing is
copied into the repo.

Paths are relative to `data/assets/initial/Data` unless they start with `data/`.

## Map of the tables

| File | Rows | What it is | Read by |
| :-- | --: | :-- | :-- |
| `Resources/OutfitDefs.json` | 1,663 | Every wearable piece; 1,463 have `inCloset` | `world::outfits`, `kid::catalog` |
| `Resources/PlaceableDefs.json` | 461 | Props that can be put down | `world::outfits` |
| `Resources/NpcDefs.json` | 631 | Characters and what they wear | `world::spirits` |
| `Resources/CollectibleDefs.json` | 242 | What spirits teach | `world::spirits` |
| `Resources/Constellations.json` | 449 | Stars of 50 maps | `world::constellations` |
| `Resources/MapDefs.json` | 19 layers | The travel map; layer `Realms` has 70 landmarks | `world::places` |
| `Resources/SeasonTemplate.json` | | How a season's resource names are built | used as rules in `world::seasons` |
| `Meshes/Bin/AnimationList.dat` | 466 packs | Clip ranges, sounds, particles | `world::anim_list`, `kid::anim` |
| `Audio/Fmod/*/MasterBankGold.strings.bank` | 5,998 | Plain-text list of sound events | `world::sound_names` |
| `data/Strings/<lang>.lproj/Localizable.strings` | 11,165 | Text in 14 languages | `world::strings` |
| `Levels/<level>/Objects.level.bin` | 117 files | Everything placed in a level | `game::level`, `world::levels` |

More that was looked at, with what it holds, is in [findings.md](findings.md). Also there, not used: `DailyQuestDefs` (404), `WorldQuestDefs`
(366), `SocialFeedPrompts` (98), `QuestConfig` (29), `BehaviorTrees` (24), `HapticDefs.lua` with five
`.bnvib` rumble files, `Vars*.lua` (tuning switches; no tone mapping constants among them), fonts as
`.slug` and `.fnt`, and `ML/ggml-base.bin`, a speech recognition model.

## How things link

```
OutfitDefs.name --FNV-1a--> NpcDefs.outfit.<slot>.id
OutfitDefs.season = NPC season key = "season_07" = string key name_season_07
NpcDefs.name = CollectibleDefs.name = Constellations.item_name = string key name_<npc>
CollectibleDefs.params "BellyScratchEmote" --> clips bellyScratch... in AnimationList.dat
AnimationList sound event = last part of an FMOD event path
Level AncientSpirit.collectible --> object whose name is CollectibleDefs.name
Level MapShrine.landmarkId = MapDefs landmark name --> title key, level
```

Name hashes are 32-bit FNV-1a over the bytes of the name. 2,166,136,261, the hash of the empty
string, means "nothing in this slot". 2,777 of 2,792 pieces worn by characters resolve; the
other 15 are not in this build.

## Strings

Apple `.strings` files: `"key" = "value";`, UTF-8 with CRLF, comments allowed. English is
`Base.lproj`. The others are de, es, fr, id, it, ja, ko, pt, ru, th, vi, zh-Hans and zh-Hant.
Values hold markup such as `<2>High Five</2>`, which has to be stripped.

| Key | Names |
| :-- | :-- |
| `name_<npc>` | Spirits and guides |
| `name_dawn`, `_day`, `_rain`, `_sunset`, `_dusk`, `_night`, `_storm` | Realms |
| `name_season_02` to `_33` | Seasons |
| `eventboard_name_<event>` | Days of Bloom, Feast, Mischief... |
| `title_<level>_01`, and the title keys in `MapDefs` | Places |
| `accept_<action>` | Shared actions, inside "Unlock ...?" |
| `commerce_item_name_*` | 296 shop entries, mostly packs |
| `consumable_name_*`, a few `outfit_name_*` | Spells and some props |
| `emote_category_*` | Emote groups |

Event ids in `OutfitDefs.season` differ from the board keys in three places: `anniv` is `skyfest`,
`tot` is `competition`, `ribbon` is `twinribbon`.

**What has no name in the files**: solo emotes, stances, calls, and most outfit pieces. The best
substitutes are the spirit ("worn by", "taught by") and a label made from the id.

Coverage, measured by the install tests:

| | Total | Direct name | Otherwise |
| :-- | --: | --: | :-- |
| Closet items | 1,463 | 51 | 532 worn by a named spirit, 568 with either; 1,089 have a season or event name |
| Props | 461 | 12 | label from the id |
| Emotes | 118 | 0 | all have a named spirit and a label from the id |
| Shared actions | 12 | 12 | |
| Stances, calls | 12, 10 | 0 | all have a named spirit |
| Level folders | 112 | 63 | label from the folder name |
| Characters | 631 | 264 | the rest are crowds, staff and tests |

## Seasons

`SeasonTemplate.json` shows the naming rules: the pendant is `UiOutfitPendantAP<nn>`, the candle
icon `UiMenuSeasonCandleAP<nn>` (season 5 reuses 01), the star map picture
`ConstellationImageAP<nn>`. Numbering starts at 02, the Season of Gratitude.

No file stores a season's colour. The pendants are painted gold on a soft glow in the season's
colour, so `world::seasons` measures that glow. Candle, heart and gift icons are single-channel
(BC4) regions of `UIPackedAtlas13` and are meant to be tinted.

## Characters

`NpcDefs.outfit` gives one hash per slot, a `scale`, a `height` and a `seed`, which is all it takes
to load a spirit as a kid. `skeleton` and `animPack` are set when it does not use the kid's own: 22 of
182 spirits have their own skeleton, so kid clips may not fit them.

* 176 rows are staff avatars (ids starting `tgc`, and the office pool) and 23 are test entries. The avatars
  represent real people: `Role::Staff` exists so they can be hidden. Do not list them.
* A season's spirits are the `ad_spirit` stars of its map, the guide is the `finale` star. Seasons
  20, 22, 23, 24 and most of 26 have spirits that sell items and teach nothing.
* `OutfitDefs.spiritShader` of the body says how the spirit version is drawn.

### What they teach

`CollectibleDefs.type` is `emote`, `action` (with another player), `attitude` (a stance), `voice`
(a call), `quest_giver`, `generic_npc` or `item`.

* Emotes and actions: drop `Emote` and a leading `Offer` from `params`, ignore case, and the rest is
  how the clips start: `...EnterLv1`, `...LoopLv1`, `...ExitLv1`, up to level 4. Six are renamed
  (`doze` uses `dozingOff...`, `seek` uses `hideSeek...`). Only `beacon` has no clip.
* Stances: `params` is a number. Their clips are `idleStand`, `idleSit`, `idleSquat` and
  `idleSleep` plus a word: `brave` is `HandsOut`, `strong` is `Proud`, `proud` is `Tough`, `love` is
  `Solemn`; the others keep their name. Matched by posing the skeleton and comparing with the icons.
* Calls: the sound is `Shout<Param>Collectible`, with a `...Remote` version for other players.

## Star maps

Each row is a star with a grid position, its own `unlockid`, and the `unlockid` of the star it hangs
from in `dependency`. Maps named `name_friend_*` are the layouts of the friend constellations: good
abstract figures for a backdrop.

## AnimationList.dat

Little-endian. `u32` version (8), `u32` pack count. Per pack: name with its length before it and a
colon at the end, clip count. Per clip: name, first and last frame counted from 1, loop flag, speed,
11 bytes not understood, then the number of sound and of particle events.

A sound event is a frame, an event name and 37 bytes: zero, distance of full volume, distance of
silence, who hears it (1 the player, 3 everybody else), volume, flags. A particle event is two
frames, two names (effect and bone) and 22 bytes. 5,530 of 5,532 sound events exist in the listing.

Clip frames count from 1; `.animpack` data and `embedded_frame_skin` count from 0. Use
`ClipInfo::first_key`.

## Levels (TGCL)

A `TGCL` file describes its own classes: a table of classes, a table of members (kind, name, size,
element class), strings, then the objects one after another. Members are raw bytes, a string, a
reference or list of references to other objects by index, or an inline array of another class.

Useful classes beyond geometry:

| Class | Holds |
| :-- | :-- |
| `LevelMesh` | `resourceName`, `shaderName`, `shaderParams`, `transform`. Creatures too |
| `CameraKeyFrame` | 9,639 cameras, see below |
| `MapShrine`, `AncientSpirit`, `MeditationArea`, `SeasonMeditationShrine`, `BenchChat`, `StreamingCrystal` | Refer to a key frame each |
| `Npc` | `defName`, the `NpcDefs` row |
| `SoundEmitter`, `PlayMusic` | Event names; 4,140 of 4,212 uses resolve, the rest are old cut scenes |
| `FlowerPatch` | Grass blades and flowers, see below |
| `BirdV2`, `Crab`, `Jellyfish`, `BirdFlock` | Spawners of creatures, by mesh name |

### What a level's loader places, and what it leaves out

`Level::from_objects` makes a placed object of every `LevelMesh`, `Beamo`, `BeamoDecal` and `CloudCard`,
and counts the rest in `Level::skipped`. Across all 117 levels (December 2026) it leaves out
nothing for want of a mesh name, a transform or a material, and no mesh file is missing. What it
skips is by design and each has a count:

| Left out | Why | Largest levels |
| :-- | :-- | :-- |
| `isInvisibleColliderOnly` | A shape for walking on, no picture | Night_GO_Tree 87, Night_GO_City 81, MainStreet_FunArmada 76 |
| `render` off | The game does not draw it. Mostly helper cubes (`Cube`, `DCube`), some named meshes such as stairs or a bell that are probably stand-ins for a collision shape | Dawn_TrialsEarth 281, RainShelter 95, Season24Void1 62 |
| `isTransformOnly` | A place that other things hang on | Night_Jumble 31, Dawn 26 |

Objects that are placed but switched off at the start (`enabled` off) are a different thing: a seasonal
or scripted scene, brought by the events of `docs/lighting.md`. Home has 689 of 945 off.

The `Beamo` class is baked scenery and is never switched by an event: nothing in Home refers to one.
That matters for Home's gates. Each of the five arches (`LevelGates<World>_02a`, a `LevelMesh` that
the file leaves off until the realm is unlocked) stands on a base of rocks (`_02b`, a `Beamo` in the
same place; its mesh reaches from 0.3 m under their shared origin to 1.3 m over it, and the
arch's feet start 0.7 m over it, so the two overlap). The
bases are there for everyone, so an arch without them hangs in the air with its picture floating
between two legs. The app once turned the bases off as "loose rocks of a locked gate"; they are the
gate's feet. The Dawn gate (`LevelGatesDawn_01`) and the Storm gate (`LevelGatesStorm_02` with its doors)
are one piece each and stand on the ground.

### Grass and flowers

3,158 `FlowerPatch` objects in 70 levels. Each is a volume (`shape`: 0 whole level, 1 sphere, 2 box;
`scale` is the half extent) and a terrain `material`. On ground of that material inside the volume grow
`density` plants per square metre: round blossoms (`type` 0; `size` across, `height` above the ground)
or blades of grass (`type` 1, about 10 cm whatever the size says). Colours are linear.
`growPercentage` 0 means an event grows them later. Their places are not stored, so ours differ from
the game's in detail.

### Cameras

The matrix rows are the camera's right, up, back and position; it looks along minus the third row.
`lensPreset` 0 means the stored `fov`; 1 to 5 are lenses of 80, 50, 35, 22 and 16 mm, with a vertical
field of view of `2 atan(10.6 / f)`. Over half the key frames drift slowly (`panDirection`,
`panSpeed`), 871 have depth of field (focus distance, sharp zone, near and far blur).

9,628 parse into spots: 67 map shrines, 333 spirit shots, 108 meditation spots, 30 memories, 18
benches, and 9,072 cut-scene frames. `CameraQuestDefs.json` only lists subjects for photo quests and
has no positions.

## Creatures

Skinned creatures carry their whole timeline in the tail of their own `.mesh`, at 30 frames a
second; `AnimationList.dat` names the ranges under the mesh's name (`critterIdle`, `critterMove`,
`takeoff`...). There is no separate `.animpack`. Others have no skeleton and are moved by the vertex
shader; `world::vertex_motion` has those formulas.

Meshes are built about ten times life size. Levels scale them by 0.05 to 0.5, and
`Creature::scale` is the usual one. Materials also come from the levels. Most of the sky animals
share `CharSkyRayBasicTex` with `CharSkyRayBasicTexSh`; jellyfish and night mantas use
`SkyRayCTex` with the see-through `LitAlpha` shader.

| Group | Meshes worth offering first |
| :-- | :-- |
| Mantas | `CharSkyRayBabyAnim`, `CharSkyRayCAnim`, `CharSkyRayMotherAnim` |
| Manatees, lighthorns | `CharSkyManateeLucyAnim`, `CharSkyManateeElkAnim`, `CharSkyLighthornAdultAnim` |
| Birds | `CharBirdAnim`, `CharBirdJayAnim`, `CharSkyVGCrowAnim` |
| Small life | `AP16Butterfly_01`, `CharCrabBAnim`, `CharEnvJellyfishAnim`, `FishB` to `FishH` |
| Giants | `CharWhaleQueenAnim`, `CharSkyWhaleBAnim`, `CharSkyLeviathan`, `CharDarkCreatureAnim` (the krill) |
| Animals | `AP21_Deer`, `CharBlackCatAnim`, `CharOreoAAnim`, `Turtle_DoN_01` |

Two elders (`CineAncestorDuskElder`, `CineAncestorRainElder`) include a shell of stars ten times their
height; `CreatureBody::size` leaves it out.

Named in the tables but with no mesh in this install, so out of reach: `CharDeerAAnim`,
`CharGhostDeerAAnim`, `CharStarDeerAAnim`, `CharBullAAnim`, `CharCloudMooseLargeAnim`,
`CharSkyRayAAnim`, `CharSkyRayHighAnim`, `CharSkyFishAAnim`, `CharSkyTunaAnim`, `CharFishShopAAnim`,
`CharKrillAnim`, and the turtle, pufferfish and eel constellations.

## Sounds

The `.strings.bank` beside the master bank of the gold build is text: `event:/path, guid` per line.
The path gives the category: critters 805, avatar 1,120, objects 993, cinematic 1,136, environment
495, interface 281, effects 248, and music split into parameterised (500), cinematics (136), sheets
(92), quests (38) and stingers (21). Names ending in `LP` or `Loop` repeat.

An event can choose its sounds by a parameter instead of a timeline, as the instruments do. How that
is stored, and how the pad uses it, is in [instruments.md](instruments.md).

## Volumes (`Tex3D/*.vol`)

`VOLU`, `u32` 4, a name at byte 8, the edge length as `u32` at byte 268, then one byte a voxel from
byte 4,096. The rest of the header is whatever was in memory. `CloudFluffy` is 64 cubed,
`CloudNoise` 128 (cellular noise), `PerlinNoise` 32 (value noise).
