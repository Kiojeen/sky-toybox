# Timelines

How the game scripts its cut scenes, spirits coming in, gates lighting up and the like, what the app
reads of them, and what it shows. Everything here was read from the install on this machine; the
numbers are for that install and change a little with each season.

## What a timeline is

A level's `Objects.level.bin` holds `Timeline` objects. One has:

- `debugName`, the builders' name for it (`AP15Intro`, `DawnCaveSpiritEntrance`), empty for about a
  third;
- `duration` in seconds and `loop`;
- `timelinePreset`, 1 for what the game plays as a cut scene (letterbox, no walking about);
- `avatarHijack` and `disableInput` (the player is held), `hideLocal` (the player's kid is hidden),
  `skippable`;
- a fade at each end: `beginFade` with `beginFadeOut`, `beginFadeDur`, `beginFadeIn` (down, held,
  back up) and `beginFadeType` (0 black, 1 white), and the same with `end`;
- `timeNodes`: an array of records, each a `time` and an `object` to set off then.

What is set off is either a thing (a mesh, a candle, a character) or a step. Steps are objects of
their own classes, and many of them set off more things in turn, so a timeline is a tree. The app
lays the tree flat: `data::game::timeline` follows it through `Clump` (a group), `Delay` (seconds, or
frames at 30 a second), `Enable` (switches its objects on or off), `IfEnabled` (one of two ways by
whether some things are there as the level starts), nested `Timeline`s (four deep at most) and the
`onFinishedEvents` of a camera, and gives a list of steps in time order. Chains that come back to
where they began are cut, a timeline has at most 8,192 steps, and steps after its end are dropped
(553 time nodes lie past the end of their timeline).

`Timeline.objects` always names one group and seems to be what the timeline owns; it is not read.

## What the steps are

| Class | What it does | Read as |
| :-- | :-- | :-- |
| `SnapToCam` | a camera: `cameras` (a group of one `CameraKeyFrame` as a rule), `duration`, `fadeInDuration` and `fadeOutDuration` (blends), `killPriorCams`, `lookAtPlayer`, `lookAtMarker`, `rail` | a camera with its key frames |
| `CameraKeyFrame` | a place and turn (64 bytes, as the cameras in `docs/game-data.md`), lens, drift (`panDirection` times `panSpeed`), focus | key frame |
| a placed mesh, candle, flame, area | switched on, or off through `Enable` | shown or hidden; lit or dark |
| `SetMeshShaderParam` on `alphaFade`, `SetFlame` | fades meshes in or out, lights or puts out | shown or hidden |
| `AvatarPlayEmote`, `AvatarPlayEmoteLoop` | an emote by its collectible name (`bow`, `wave`) and level, of the player or of the character in `npc`; `emoteLoopDuration` | emote |
| `PlayAvatarAnimSeq`, `Npc_PlayAnim` | a clip by name (`ThumbsUpEmote_1Enter`, `IdleStandNeutralAct`); no name is back to standing | clip |
| `AvatarSetStance` | sit, sleep or stand | stance |
| `AvatarSetPos`, `Npc_Teleport`, `Npc_Appear` | to a marker at once | move |
| `AvatarGrindToPos`, `AvatarGrindToMarker`, `TransformNpc`, `Npc_WalkTo` | walks or glides there, in `time` when given | move over time |
| `Npc_Turn`, `Npc_LookAtObject`, `AvatarLookAt` | turns to face a marker | turn |
| `Npc` set off, `Npc_GoToSkyAsStar`, `Npc_ComeFromSkyAsStar` | a character comes or goes | comes or goes |
| `TransformObject`, `MoveObjectAlongRail` | carries meshes to a marker, or along a rail of markers, in `time` | carried |
| `PlaySound2D`, `PlaySound3D`, `SoundEmitter` | a sound event by the last part of its FMOD path | sound |
| `PlayMusic` | a music cue; empty or `null` stops the music | music |
| `DialogHintTimed`, `Npc_Chat`, `DisplayTextStandard`, `DisplayText`, `AvatarSpeak`, `DisplayTitleCard` | words: a key of the game's strings, shown for a while | words |
| particles, birds, lights, markers and other things the app does not draw | switched on or off | counted, not shown |

A character is an `Npc` object: `defName` names its `NpcDefs` entry (the spirit), the fields `body`,
`hair`, `mask` and the others name pieces of clothing, and `transform`, `height`, `scale` and
`enabled` say where it stands and whether it is there as the level starts. Most leave the pieces
empty and go by their spirit.

## Counts

All 112 levels, 5,687 timelines in all. 985 are cut scenes, and 3,211 have something to see: a camera
of their own, a change to the level, or an emote of the player. Laid flat they have 104,893 steps,
69,030 of which (66 %) are of a kind the reader understands:

| Kind | Steps |
| :-- | --: |
| camera | 8,708 (8,714 key frames) |
| shown or hidden | 6,567 |
| lit or dark | 1,142 |
| emote | 4,153 |
| clip | 7,783 |
| stance | 1,591 |
| move | 7,722 |
| turn | 2,276 |
| comes or goes | 4,225 |
| carried | 2,269 |
| sound and music | 6,378 |
| words | 2,733 |
| things the app does not draw | 13,483 |
| not understood | 35,863 |

3,266 steps are the player's; the rest are the characters'. Most of what is not understood is the
game's own logic, not something to see: counters and values (`FloatAdd`, `SetFloat`, `OnFloat`,
`LerpFloatTo`), waiting for the player (`OnRegion`, `IfInRegion`, `OnBubbleButton`,
`OnDistanceToggle`), input and menus (`SetInputState`, `ShowHUDTimed`, `SpiritShopMenu`), unlocks,
checkpoints and the sound mixer. Of what could be seen, the largest are `PlayAnimation` (3,235: the
level's own animated things, crabs and opening blossoms), `SetMeshShaderParam` on other parameters
than a fade (2,300), `Parent` (2,080: one thing attached to another), `TransformObject` of markers
and characters' props (2,052), `DoShout` (1,824: a call of light) and `MoveObjectAlongRail` of
things the app does not draw (1,040).

## In the app

World has a panel, Cut scenes, that lists the open level's timelines: those with something to see
first, then the game's cut scenes, then by name. A name is made from `debugName` (`AP15Intro` reads
"Intro (AP15)"); one without is numbered. Each row says its length and what it holds.

Playing one changes only the stage, never the project, and Stop gives all of it back:

- **Camera.** Each camera step is a shot from its start to its `duration`, or to the next camera
  when it has none. A later shot goes over the ones before while it lasts, unless `killPriorCams`
  ends them. One key frame stands and drifts as it says; several are travelled through at an even
  pace, or the rail when there is one. `lookAtPlayer` and `lookAtMarker` keep turning the camera.
  Blending in mixes from the shot under it, or from the user's camera; after the last shot
  `fadeOutDuration` hands back to the user's. Between the game's cameras the view is the user's to
  move.
- **The level.** Meshes, candles and flames come and go, and areas light up, as the steps by then
  have it, over what the user hid.
- **The player.** The scene's active kid plays the player's emotes and clips, goes where it is sent
  and is hidden when the timeline hides the player. Between them it stands.
- **Characters.** Up to eight characters a timeline uses are played by kids that are not in the
  project, dressed as their spirit (or in the pieces the object names), where the level puts them,
  as big as the object or spirit says. They come and go, move, turn and play their emotes and clips.
- **Sound.** Sound events and music cues are found in the banks by name and played in time, through
  the same mixer as a film's.
- **Fades and words** are painted over the picture.

The panel's "What is not shown" says plainly what of the playing timeline is left out, by kind.

Across the 108 levels the app lists, 5,588 timelines: 7,530 emote and clip steps play, and 2,879 do
not, because the kid's animation packs do not have them (the spirits' own movements, such as
`Ap27_soldierreact1` or `GmaKnitting`). Clips are named in timelines as the characters' packs name
them (`NodEmote_1`, `PullupEmote_1Exit`); the kid's packs call the same movements `nodEmoteLv1` and
`pullupEmoteEndLv1`, so names are tried in both spellings and with another level of the emote when
the kid has only that one. 5,246 characters are stood in for, 345 of them in the closet's first
outfit because the level does not say what they wear; 2,089 steps belong to characters past the
eighth. 6,028 sounds are found and 121 are not; 2,582 lines of words are found in the strings and
19 are not.

Not shown: stances (sitting, lying down), things carried or moved along rails, particles, birds and
lights, everything the app does not read, and the characters' faces and expressions.

## Making a film

Make a film adds the timeline to the end of the project's film. The picture is cut wherever the
camera on top changes: each of the game's cameras becomes a shot with up to eight keys along its
way, and time without one is a still shot from the user's view. A fade from black or white at the
start becomes the join from whatever comes before it in the film. The player's emotes become acts of the scene's active kid,
split across the cuts with the part already over left as trim, and its moves become marks of a path.
Sounds and music go on sound tracks of their own. Characters, what the level shows and the fades
inside the timeline stay behind: a film has no place for them yet.
