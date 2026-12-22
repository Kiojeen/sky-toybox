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
| `PlayMusic` | a music cue, `fadeTime` to come in, `prevFadeOutTime` for what played before to go; empty or `null` stops the music | music |
| `DialogHintTimed`, `Npc_Chat`, `DisplayTextStandard`, `DisplayText`, `AvatarSpeak`, `DisplayTitleCard` | words: a key of the game's strings, shown for a while in one of several looks (below) | words |
| `Npc_SetDef` | makes a character into another spirit (`defName`) | dressed as |
| `Npc_Hide` | sends characters away | comes or goes |
| particles, birds, lights, markers and other things the app does not draw | switched on or off | counted, not shown |

A character is an `Npc` object: `defName` names its `NpcDefs` entry (the spirit), the fields `body`,
`hair`, `mask` and the others name pieces of clothing, and `transform`, `height`, `scale` and
`enabled` say where it stands and whether it is there as the level starts. Most leave the pieces
empty and go by their spirit.

Two things about characters matter for showing them. First, the level keeps nearly all of them
switched off (`enabled` false) and parked, many at a height of 0 well under the ground, until a
quest, a script or the timeline itself brings them in: `enabled` says nothing about whether one
is there while its cut scene plays. Second, some are placeholders. Home's `season_03` is each
season's guide in turn: 15 `Npc_SetDef` nodes of Home make that one object `questap02`,
`questap22`, `questdefault` and so on, and the season's intro plays with the one its season set
(133 characters of all levels are made into someone this way, 81 of them into more than one).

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
  `fadeOutDuration` hands back to the user's, from the picture as it was when the shot ended (a
  shot can end while it is still blending in). Between the game's cameras the view is the user's to
  move; while one of them has the picture, dragging, zooming and walking leave the view alone, as
  the timeline would put it back the next frame and the picture would shake. Sampled 30 times a
  second, the 1.46 million frames of the game's shots move smoothly; 2,958 of them move faster than
  90 m/s, the drift of a few key frames (`panSpeed` up to 820 m/s once directions are multiplied
  out), which is fast but not a jump.
- **The level.** Meshes, candles and flames come and go, and areas light up, as the steps by then
  have it, over what the user hid. Pieces the timeline moves (`TransformObject`, to the place,
  turn and size the node says it takes, easing as `easeIn`, `easeOut` and `smooth` say;
  `MoveObjectAlongRail`, along the rail over `time` or at `speed`) move with the timeline: each
  group as one, by its first drawn piece, so the halves of a gate go together. All 2,255 such moves
  in the game's timelines are of things the app draws. They are moved on the stage only and go
  back where the level and the user put them on Stop.
- **The player.** The scene's active kid plays the player's emotes and clips, goes where it is sent
  and is hidden when the timeline hides the player. Between them it stands. A clip blends into the
  next over 0.3 s, as in a film, rather than jumping.
- **Characters.** Up to twelve characters a timeline uses are played by kids that are not in the
  project, dressed as their spirit (or in the pieces the object names), as big as the object or
  spirit says. Many characters stand parked under the ground until a quest sends them somewhere
  (`Npc_Teleport`, `Npc_Appear`, `TransformNpc`, `Npc_WalkTo` outside the timeline): of the level's
  own place and those, a stand-in starts at the one nearest to what the timeline's first camera
  looks at, 8 m in front of it. Size is in the game's measure, in which a kid is about 2.6: the
  176 players' kids the game keeps among its characters have 2.4 to 2.8, most spirits 3 to 5.6. A
  stand-in is that share of a kid, from 0.75 to 2.2; the few later spirits of 0.3 to 1.2 would
  otherwise be a fraction of a kid. They come and go, move, turn and play their emotes and clips.
  One the timeline brings in is not there before it does, one it sends away is there until then, and
  one it only moves or animates is there throughout; the level's own `enabled` is not used. Who a
  character is comes from the timeline's own `Npc_SetDef` when it has one, else from the level's:
  the one name the level gives it, or of several the one the timeline's name points to
  (`questap22` for `Ap22_Intro_Beginning`).
- **Sound.** Sound events are found in the banks by name and played in time, through the same mixer
  as a film's.
- **Music.** A music cue is looked up as Level music looks up a level's (`docs/level-music.md`): the
  full event under `event:/music/`, then the longest recording of it. Cues are sometimes spelt
  otherwise than their event (`ap09intro` is filed as `ap9intro`, `ap10intro` as `ap10intro3D`, the
  one event whose name begins so). A cue comes in over its `fadeTime` and plays until the next cue or
  stop, which ends it over that cue's `prevFadeOutTime`, or until the timeline ends. While it plays
  the level's own music fades out, as the game's does when a cue replaces it, and comes back on
  Stop. The panel lists each cue by name and time, and says plainly when the banks have none.
- **Fades and words** are painted over the picture (below).

The panel's "What is not shown" says plainly what of the playing timeline is left out, by kind.

## Words

Each class of words is shown in one of five looks. The looks and the meaning of each field come
from the names the game gives its settings: its node descriptions are kept in the program as plain
text, and its enums are listed there in order (for example `kChatType_ChatBubble`,
`kChatType_Subtitle`, `kChatType_ChatBubbleClampToView`; the styles `Narration`, `Dialogue`,
`Typewriter`, `Credits`, `TitleCard`; the places `WorldSpace`, `ScreenSpace`, `Subtitle`; the
wraps full, two thirds, half and a third of the screen's width; `ALIGN_V_BOTTOM`, `CENTER`, `TOP`).

| Node | Look |
| :-- | :-- |
| `Npc_Chat`, `chatType` 0 | a bubble over the character in `npc` |
| `Npc_Chat`, `chatType` 2 | the same, kept on the screen when they are not |
| `Npc_Chat`, `chatType` 1 | a line at the foot of the screen |
| `AvatarSpeak` | a bubble over the player |
| `DialogHintTimed` (`hintType` 0 hint, 1 tooltip) | a hint at the top of the screen, for `lifeTime` |
| `DialogHintTimed`, `hintType` 2 | a line at the foot of the screen |
| `DisplayTitleCard` | the realm's title card: `mainTitle` large in the middle, `subTitle` under it |
| `DisplayTextStandard` | by `posType`: in the level over `npc` (a bubble) or at `worldAnchor`, on the screen at `x`, `y` with `alignH`, `alignV` and `wrapWidth`, or as a subtitle; style `TitleCard` is a title card, `Typewriter` and `animateTyping` type the letters out |
| `DisplayText` | placed by the node: `x`, `y` from -1 to 1 (bottom to top), or in the level at `worldSpaceAnchor`; `hAlign`, `vAlign`; `scale` the height of a line as a share of the screen (or in points with `usePixelSizeFont`); `color` and `alpha`; `shadow`; `background`; `wrapScreenWidth`; `fadeInTime`, `duration` and `fadeOutTime` |

Across all levels the app shows 638 bubbles, 1,244 hints, 69 subtitles, 55 title cards and 530
placed lines.

The game sets its words in Lato (its font list names `Lato-Light.ttf` for regular text and
`Lato-Regular.ttf` for `<b>`). The game keeps its fonts only in a compiled form the app does not
read, so the app ships Lato from its open-source release (SIL Open Font License, the files Google
Fonts publishes) in `crates/ui/assets/fonts`. The strings' markup is followed: `<b>` is the
heavier weight, `<1>` to `<8>`, `<apcolor>` and `<warning>` mark words in a warm light, pictures
such as `<candle/>` and placeholders such as `{{1}}` are left out.

What is judged rather than read, and only playing the game can settle:

- **Bubbles**: white, rounded, dark words, a short tail down to the speaker, just over the stand-in's
  head; the speaker's name (`speakerName`) over the words when the node gives one. A bubble whose
  speaker has no stand-in or is off the screen becomes a line at the foot with the name over it.
- **Hints**: white words at the top, on a soft dark ground. **Subtitles**: white words with a soft
  shadow at the foot. **Title cards**: large white words a little above the middle, with a shadow.
- The colour of marked words, the sizes of bubbles, hints and subtitles (about a thirtieth of the
  screen's height), and how big points are (taken as a screen 360 points high).
- How long words stay when the node gives no time: as long as it takes to read them, 3 to 10
  seconds; a title card 1.5 s in, 4 s and 1.5 s out; `DisplayTextStandard` fades over half a second.
- Text placed in the level stays the same size however far away it is.

A new line in the same place ends the one before: one bubble a speaker, one hint, one subtitle and
one title card at a time.

## Counts of what plays

Across the 108 levels the app lists, 5,588 timelines: 7,530 emote and clip steps play, and 2,879 do
not, because the kid's animation packs do not have them (the spirits' own movements, such as
`Ap27_soldierreact1` or `GmaKnitting`). Clips are named in timelines as the characters' packs name
them (`NodEmote_1`, `PullupEmote_1Exit`); the kid's packs call the same movements `nodEmoteLv1` and
`pullupEmoteEndLv1`, so names are tried in both spellings and with another level of the emote when
the kid has only that one. 5,519 characters are stood in for, 329 of them in the closet's first
outfit because the level does not say what they wear; 44 of the 2,716 timelines whose characters
act have more than twelve, and 1,345 steps belong to those past the twelfth. Of the 2,716, 2,712
show a stand-in at some time; 82 stand-ins are never there. 6,030 sounds are found and 97 are not;
636 of 658 music cues are found, the rest naming events this install has no recording for
(`ap15intro` and the other early season intros, `S31FQ6StarryNight`); 2,536 lines of words are
found in the strings and 19 are not.

Not shown: stances (sitting, lying down), animations of the level's own meshes (`PlayAnimation`,
2,697 nodes), things fastened to a character or another piece (`Parent`, 5,038 nodes), particles,
birds and lights, everything the app does not read, and the characters' faces and expressions.

## What a frame costs

Measured headless at 1600 by 900 (`cut_scene_frame_times`, run by hand). The timeline's own work
each frame, the camera, the level's switches, the stand-ins' clips and the sound, takes about 0.03
ms; what costs is drawing the stand-ins, as any kid on the stage costs. In Sunset Theater's Outro,
twelve spirits close to the game's camera took the graphics card 40 ms a frame while they were four
kids tall, and 23 to 25 ms at their size; the same frames with no stand-ins take 8 ms. Much of
the rest is the soft shadows the level works out for each kid near each pixel: at four kids tall,
leaving them out took the frame from 40 to 24 ms.

## Making a film

Make a film adds the timeline to the end of the project's film. The picture is cut wherever the
camera on top changes: each of the game's cameras becomes a shot with up to eight keys along its
way, and time without one is a still shot from the user's view. A fade from black or white at the
start becomes the join from whatever comes before it in the film. The player's emotes become acts
of the scene's active kid, split across the cuts with the part already over left as trim, and its
moves become marks of a path. Sounds go on a sound track of their own, and music on one called Cut
scene music, with its fades. Characters, what the level shows, the pieces it moves and the fades
inside the timeline stay behind: a film has no place for them yet.
