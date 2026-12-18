# Emotes: levels, particles, sounds and size

What the game's data says about emotes, what is guessed, and what the app does with it. All of this is
from the player's own install; none of it is shipped.

## Levels

Most emotes have four levels in the game (`max_level` in `CollectibleDefs`), but the animation list only has
clips for up to three sets of them, named `...Lv1`, `...Lv2` (older ones `_2`, `_3`; a bare `lvl` is 1).
Sound events show how the sets map: they are named for real game levels (`anim_shrug`, `anim_shrugLv3`,
`anim_cryLv5`) and none exists for an even level. So:

| Level | Plays | Particle effects |
| :-- | :-- | :-- |
| 1 | set 1 as it is | no |
| 2 | set 1 | yes |
| 3 | set 2 as it is | no |
| 4 | set 2 | yes |

`cry` only has sets 2 and 3 (`cryEmote_2`, `cryEmote_3`), so its levels are 3 to 6; `yawnEmote_2` alone is levels
3 and 4. Level 1 of a `_2`-only emote lives in a spirit's own pack, which is not among the kid's packs, so it is
not offered. `max_level` caps it: an emote made for two levels has no level 3. Of 118 emotes, 108 are grouped
(27 with two levels, 81 with four).

The code is `data::kid::anim::group_emotes` (the grouping, with tests), `studio::emote_levels` (what a tile
plays at a level) and the level control of the emote panel. Tiles of an emote with levels are one tile; the
level strip under the control switches the playing emote between its levels. Agent tools take `level` (1 to 4)
on `set_kid`, `set_shot` acts and `portrait`; `find emotes` lists the levels each emote has. Without a level,
an emote with levels plays level 1 or 3 (no effects), anything else plays with its effects.

## Size: why sleepy emotes shrank the kid

Some clips key scale on the core of the body: `M_head` down to 0.016 and even negative in about 120 emote
clips (all of dozing off, stretch, sneeze, headbob...), and `M_spine` up to twice its size in belly scratch.
Whether the game ignores these is not known; the app ignores scale on `M_root`, hip, pelvis, chest, spine, neck and
head (`is_core_bone`). Hands, cape and wings keep theirs: they look like deliberate squash and stretch. The
test `no_emote_makes_the_kid_smaller_or_bigger` plays every emote clip at nine moments and checks that
limb lengths stay within 5% of rest (the worst is 0.1%) and that core bones keep a world scale of 1; it fails
without the fix.

## Particles

`AnimationList.dat` lists, for each clip, particle events: an effect name, a bone, an offset, and a first and
last frame counted from the clip's start. The effects themselves (their look) are not in any readable file:
names appear only in the animation list and a few level behaviours; the Lua only names the atlas regions.
So the look is guessed from the name, and effects that are not an emote's are left out.

| Known (from the files) | Guessed (by effect family) |
| :-- | :-- |
| Which effects each clip names, 156 distinct | What each looks like: picture, size, colour |
| The bone (mostly attach points such as `L_handAUX`, `M_headAUX`, `M_chestAUX1`) and the offset | How many a second, how long they live, gravity, spread |
| The frames each runs over (clip-relative, may pass the clip's end) | Whether one that runs a few frames is a burst (a clap) or a stream |
| The atlas regions for hearts, tears, sleep, question, exclamation, lightbulb and so on | Light from an effect, and its colour |
| Colour words in names (`Blue`, `Red`...) | That `One`, `Two`, `Three` on a name is a stronger version |

What the app does (`render::emote_fx`, `render::particles`): an effect runs only over its own frames, on the
bone it names with the offset turned by the bone (their scale of about 0.001 is ignored), sprites are made
per effect, and a short effect goes off once when the clip reaches its first frame. Families drawn: hearts,
tears, sleep, question, exclamation, lightbulb, laughing, angry vein, sweat, bubbles, clouds and steam, claps,
explosions, sparkle and celebrate, balls and lamps of light, trails, glows at the chest or head. Of the 156 effect names on
the 1,226 emote-ish clips (1,136 events), 96 are drawn (835 events); the other 60 are not an emote's or have
an unknown look: `EmoteLookAround*`, `DanceInstrument`, `AvatarMagnetize`, `StreamSparks`, `Checkpoint`,
`ChargeSource`, `Corruption`, `Fire*`, `Dirt`, `CandleSpace`, `LevelUp`, `Wake`, `EmotePout`, `EmoteNoThanks*`,
`EmoteRingFaint*`, `StarFall` and so on. Footstep, damage, manta and cinematic effects that share a word
with an emote's are left out by name.

## Sounds

The other event list of each clip (`ev1`) is sound: a frame, an event name (the last part of an FMOD path),
distances, an audience (1 player, 3 others, 4 everyone), a volume and flags. The same event is often listed three
times for the three audiences; the app plays one, the player's own first.

The banks link events to sounds, so `audio::clip_sound` finds the sound of an event by its name, and the first
take where there are several. The frame counts from the clip's start at 30 a second. Of the 118 emotes:

* 116 name sound events and all of them find at least one sound; 110 find every one they name.
* `beacon` and `bow` list no sound events.
* Six name only `EmoteFlagTrigger`, which is a trigger and not a sound: `airplanearms`, `balltrick`,
  `breakdance`, `dizzy`, `draw`, `jellydance`.

The Avatar section plays the selected kid's emote sounds in time with it (`core::emote_sound`): they are laid on a
timeline as film sound clips, decoded and mixed as the film's are, and started at the emote's own place; they
start again when a repeating emote goes round, and a held or paused emote is silent. The film does the same for
its acts, and the export mixes them into the file. One preference, "Sounds" in the emote panel, turns it off.
Not done: the volume and distance numbers of an event are only used as a gain up to 1, not as 3D placement; and the
sounds do not follow a scrubbed emote until it plays on.
