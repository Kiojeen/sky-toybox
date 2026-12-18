# Level music

What the game plays in a level, how the app finds it, and how it is played back. Everything here
was read from the install on this machine; the numbers are for that install and change a little
with each season.

## Where a level's music comes from

The game has no table that says "this level plays this track". A level only carries objects, and
music is started by a few kinds of them:

- **`PlayMusic`** objects name a cue (`music`) and say how it behaves: `autoStart`, `volume`,
  `fadeTime`, `prevFadeOutTime`, `continueIfSame`, `foreground`, `seekTime`, `muteUnderwater`,
  `netSync`, `onMusicFinish`. Nearly every level has some (111 of 112 name at least one). Most are
  started by a script, a quest, a cut scene or by stepping into an area, so a level carries
  several. About 30 have one with `autoStart` on: that is the music you hear as you arrive.
- Quest objects, race and sport objects have music fields of their own (`questMusic`,
  `rewardMusic`, `raceMusic`, `sportMusic`). Those belong to the event, not to the place.
- `SoundEmitter`, `Portal.customSoundName` and bird flocks name ambient sounds. They are beds of
  wind or water, not music, and the Audio section lists them per level.
- Event chains (`Clump.data`, see `game/events.rs`) can start music too. They are not read here.

A cue name is the last part of an FMOD event path. `MasterBankGold.strings.bank` (a plain text
list) turns it into `event:/music/<kind>/<realm>/<name>`; the kind says what the cue is for:

| Folder | Means | In the app |
| :-- | :-- | :-- |
| `parameterized/` | the theme of a place, goes on while you stay | a theme, can be left on |
| `quests/`, `collect/`, `musictools/` | a quest, a gift, a race | listed as a quest track |
| `stingers/` | a few seconds when something happens | listed as a sting |
| `cinematics/` | belongs to a cut scene | listed as a cut scene track |
| `parameterized/null` | "stop the music" | left out |

Some cue names have no event at all (`ap3intro`, `title`, `halfdream`, `S31FQ6StarryNight` and
others): the game has no recording under that name any more, or the cue is a script alias. They are
skipped.

## Which track the app plays

`SoundNames::level_music(level)` lists a level's tracks, best first:

1. a theme the level starts by itself (`autoStart`), the most used first;
2. other themes, the most used first, those filed under the level's own realm before the rest
   (`Prairie_Cave` is of `Prairie`), then by name;
3. quest music, stings and cut scene music.

The first theme is what plays. In this install 108 of the 112 levels have one, 28 of them because
the level starts it itself; all 108 have a recording in the banks. Without a theme:
`Prairie_NestAndKeeper`, `Night_JarCave`, `NightEnd` (only cut scene music and `null`) and
`Event_DaysOfMischief_Escape` (no `PlayMusic` object at all). A level whose only `autoStart` cue is
`null` (the level `Sunset`, for instance) starts in silence in the game; the app plays its most used
theme instead, because staying silent would look like a fault.

The game mixes its music from stems and by parameters (a "parameterized" event follows what you do:
calm, near a creature, running). The app does not run FMOD's timeline. An event is one long
stereo recording, sometimes with a second take; the app plays the longest, from the start,
and goes round. Tracks run from about a minute to seven (Prairie's `dayhub` is 435 s), most with no
loop points and a long tail, so the end is blended into the beginning over two seconds.

## Playing it

`audio::Player::bed` is a third lane next to the single sound and the film's mix. It plays one
track, goes round, fades in and out, and has its own level. It is its own lane because a film or
a sound in Audio can play over it without either cutting the other. It takes the app's volume like
the rest, so muting the app mutes it too. See `docs/sound-mixing.md`.

`core/level_music.rs` decides what is on it, once a frame:

- Plays only when the option is on, the app's volume is above nothing, a level is on the stage, and
  the open section shows levels (Avatar, World, Animate). Film, Audio and Music do not.
- Reads the recording on a worker (`Job`, shown in the status bar), not in the frame. A new track
  waits for the old one to fade out (0.6 s) and comes in over the cue's own fade, at least 1.5 s.
  Leaving the level fades out over a second; the track is let go four seconds later.
- Ducks while a deck, a film or a sheet is playing, within 0.4 s, and comes back after. A sheet
  played in the Music section or the game counts.
- Loudness is the cue's own `volume` (at most 1) times the Level music volume in Preferences.

The preference `level_music` (`on`, `volume`) is kept with the app's other preferences. The list of levels in Avatar,
World and Animate has a Level music switch, the track with a drop-down of the level's others,
pause and play, and a volume slider. Preferences, General, has the same switch and volume.

## For agents

The MCP server has no sound card, so it cannot play level music. `find` with `what: music` lists
a level's tracks as above, each with the `Bank/name` that `set_sound` takes, so a film can use a
level's own music. See `docs/agents.md`.

## Not known

- Which cue the game plays first in a level that has several `autoStart` cues (Night_ValleyHouse
  has two) or none; the app takes the most used theme.
- How the game picks between the stems of a parameterized event; the app plays one take.
- Area triggers: which part of a level a cue belongs to is not read, so the music does not change
  as you walk from one area to another.
