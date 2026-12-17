# Instruments and sheets

How the game's instruments work, where that is written in its files, and what the community's sheet
files look like. The reading is in `crates/audio/src/bank/patch.rs` (events) and
`crates/music/src/instrument.rs` (which instruments there are), the playing in `crates/music`.

## Which instruments there are

`Data/Resources/OutfitDefs.json` says so. An outfit piece of type `prop` is an instrument when its
`abilities` hold one with the event `SocialInstrument`:

| Field | Meaning |
| :-- | :-- |
| `type` | The family: `melody`, `bass`, `wind`, `drums` or `drums4` |
| `sub_type` | The number in the family; 0 when it is missing |
| `supports_sustain` | Holding a key holds the note |

About forty pieces share some thirty sounds: the same guitar was sold in several shapes. The large
pianos and the rack that stand in levels and homes are in `PlaceableDefs.json` (`PlaceableInstrument`)
and use the same sounds.

Which sound a family and number mean is a fixed table in the program. The app has the same table
(`TABLE`), takes from it only what the open install mentions, and checks that the bank has the event.
Six sounds of the bank belong to no outfit (a drum machine, the lead, bass and arpeggio of the fourth
anniversary, a bell and a golden guitar). They are offered under a heading of their own.

Names come from the game's strings, through the outfit's name. Where two would read the same, the
season tells them apart: Guitar (Belonging), Guitar (Performance).

## The pad

`melody`, `bass` and `wind` have fifteen keys, three rows of five: a major scale over two octaves and
one note more. `drums` have eight in two rows, `drums4` four in two rows.

On fifteen keys the first, eighth and fifteenth, which are the key note, show a circle in a diamond.
Of the others, those in an odd column counted from 0 show a diamond, the rest a circle. Smaller pads
alternate circle and diamond. On a computer the fifteen keys are Y to P, H to ; and N to /, by where
they lie and not by what is printed on them.

Not known: which letters the game uses for eight and four keys (the app takes the same rows from the
left), and what its "change layout" does. Playing a sheet in the game by sending these keys is in
`autoplay.md`.

## From a key to a note

Each instrument is one event, `event:/sound/UI/Persistent/<Name>Local`, with a second one called
`…Remote` for other players. Most are in `SFX_Instrument.bank`; the violin, both handpans and the
arpeggiator bell are in `Common.bank`.

The program sets one parameter, `menuPitch`, and the event does the rest:

| Instruments | `menuPitch` |
| :-- | :-- |
| Fifteen keys | The scale's semitone (0, 2, 4, 5, 7, 9, 11, 12 …) plus the musical key (0 to 11) |
| The microphone | The same, 12 higher in C, D flat and D |
| Bells and handpans | Key number, plus 0, 10 or 20 for a musical key below 2, below 7 or above |
| Other drums | Key number |

In the event each range of `menuPitch` has a recording, or several to choose from at random. A
stepped curve bends the pitch where one recording serves several notes, at most a few semitones
either way. The bells and handpans are recorded in three musical keys, and a curve on a second
parameter, `musickey`, bends them to those between. Ranges that are louder than others are evened
out by curves on the volume.

An envelope on the event's main bus gives the start and the end of a note. Plucked instruments ring
out whether a key is held or not. Those that sustain repeat a part of the recording for ever and fade
when the key is let go; the violin and the cello just begin again.

Lowest key in C as a MIDI note, measured from the recordings: contrabass 24; cello and horn 36; harp,
guitars, ukulele, lute, microphone and saxophone 48; pianos, kalimba, violin and the other winds 60;
xylophone and the piano of the Season of Rhythm 72. The eight bells are 72, 74, 79, 81, 84, 86, 91
and 93, the handpans 50, 57, 60, 62, 65, 67, 69 and 72.

### Open questions

- `PlayCount` fades a note by a curve. The app takes it as the number of times the same key was
  struck since, so that a trill does not pile up. What the program really counts is not known.
- Only the times of attack and release and a bend are stored, not the shape between. The app rises
  in a straight line and falls with a square.
- The events vary pitch and volume a little at random. The app leaves that out, so that a file sounds
  like what was heard.
- The harmonica has a gentle low-pass at about 10 kHz and the piccolo a breath that is the same on
  every key. Both are left out.

## Event chunks in a bank

FMOD 2 stores events in RIFF lists. Numbers are little endian, names are GUIDs, and every offset
below counts from the start of the chunk's data. An array is a `u16` holding twice its length plus
one; if it is not empty, a `u16` with the size of an element and the elements follow.

| Chunk | What is in it |
| :-- | :-- |
| `WAV ` | GUID at 0, index of the FSB in the file at 18, sound within that FSB at 22 |
| `EVTB` | GUID of the main bus at 64, then the GUIDs of parameter layouts and tracks |
| `PMLB` | The parameter's GUID at 16; at 32 the ranges: GUID of an instrument, start and end |
| `PRMB` | Length of the name at 24, the name at 26 |
| `WAIB` | GUID of the waveform at 16 |
| `PLST` | From 8: GUID and weight of each recording to choose from |
| `INST` | Gain in dB at 16, semitones at 20, rounds at 24 (-1 for ever), GUID of the track at 86. The last 8 bytes are its place in a timeline |
| `CURV` | GUID of the controller, and at 32 points of 16 bytes |
| `CTRO` | The controllers of a layout |
| `BUS ` | Effects before and after the fader, then gain in dB and pitch |
| `PROP` | What is driven at 0 (0 volume in dB, 1 pitch in units of 24 semitones), the curves that drive it at 24 |
| `MODB` | GUID at 2, owner at 18, property at 34, type at 38 (0 is an envelope), attack and release in milliseconds at 58 and 70, bend at 82 |

Two things that are easy to get wrong:

- **Some banks hold two FSBs**, one with the sounds that are streamed. `WAV ` counts within one of
  them, so the index of the FSB matters.
- **A fader that a curve drives stands where the curve says.** The value stored with it is where it
  stood when somebody last touched it. Adding both makes the harp 25 dB too quiet.

## Sheets in the app

`music::Sheet` has layers with an instrument, a volume and notes; a note has a start, a key (0 to 14),
a length and a loudness. Time is whole ticks, 960 a beat, and there is one tempo. The musical key
belongs to the sheet and raises every layer, as in the game: notes are keys, not pitches.

Sheets are saved by themselves in `sheets/` in the app's data folder, as JSON (`toybox sheet`).
Those put in a project are stored in the project's file.

## Sheet files of the community

All are read by what is in them, not by their ending, in UTF-8 or UTF-16 with or without a mark.

**Sky Studio** (`.txt`, `.json`, `.skysheet`): a JSON list with one song. `songNotes` holds
`{"time": 500, "key": "1Key7"}`: milliseconds, layer, key from 0. The layer is a set of bits, so 3 is
both. `bpm` counts columns, usually four a beat; `bitsPerPage` is 16, or 12 for three-four time.
`pitchLevel` is the musical key, `isComposed` tells written from recorded. Locked sheets have
`isEncrypted` and numbers in place of the notes. Only Sky Studio opens those, and the app says so.

**Sky Music** (`.json`, `.skysheet`): `type` is `composed` or `recorded`. A composed song has
columns, each with a tempo changer (whole, half, quarter or eighth of a beat) and its notes. Up to
version 3 a column lists keys with a mask of instruments, from 4 on each instrument lists its notes.
Recorded songs have times in milliseconds. Early versions store the key's number, later ones a MIDI
note, at first that of the key in C and then the one that sounds.

**Note text**: `A1` to `C5`, row and column. Notes written together sound together. It has no
rhythm, so the app gives every note a beat, half of one where they are joined by `-`, and says so.

**MIDI files**: formats 0 and 1, notes, tempo, programs and the sustain pedal. Before such a song
becomes a sheet the app asks which tracks to keep, who plays them, in which musical key (by default
the one most notes belong to), and whether notes outside it go to the closest key or are left out.
