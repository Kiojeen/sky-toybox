# Staff notation

How a sheet of the pad becomes notation that a pianist or violinist can read. The code is in
`crates/music/src/notation`: `convert` makes bars and voices, `layout` engraves them, `musicxml`
and `pdf` write them out. The symbols are outlines taken from the Bravura font (see
`THIRD-PARTY.md`).

## From a key to a written pitch

A note of a sheet names a key of the pad. The pitch is the lowest key of the instrument
(`docs/instruments.md`), plus the scale's semitone for the key, plus the sheet's musical key. The
microphone sounds an octave higher in C, D flat and D. Bells and handpans use the measured notes of
their eight keys, raised by the musical key.

The key signature is that of the major scale on the sheet's musical key: D flat has five flats, G
flat six. Notes are spelled with the scale's own letters, so G flat major has a C flat, which sounds
as B. Since every instrument plays its sheet's scale only, a written sheet needs no accidentals in
its bars.

Drums have no pitch. Each drum layer gets a five line staff with a percussion clef, the pad's keys
from the bottom upwards in the order of the pad. Cymbals are written with crosses. What the game
sounds like on each key is not said.

## Staves

* **Two hands** puts everything with a pitch on one treble and one bass staff. A layer that lies
  wholly from A3 upwards goes to the right hand, one wholly up to E4 to the left, any other is cut
  at middle C note by note. If that leaves a hand empty and the layers are in different registers,
  the outer one moves over, and the staff takes the other clef.
* **A staff each** gives every layer its own staff, with the clef that needs the fewest ledger
  lines. Octave clefs are used only when the others are far off, such as for the contrabass.

## Time

A sheet has one tempo and one bar length, so notation has one tempo mark and `n/4` throughout.

**Starts.** Each beat is divided as coarsely as holds its notes: into one, two, three, four, six or
eight parts. A note may be off by about a sixteenth of a beat (less for the finer triplets). Three
and six make triplets. The finest step is a 32nd; notes closer than that become a chord. Layers
that share the two hands share the division; a drum, or a layer with its own staff, has its own.

**Lengths.** How long a key was held only matters where holding it holds the sound (winds, strings,
voice). Those are written as long as they were held, to the nearest sixteenth, and a gap or overlap
of up to a quarter of a beat counts as legato. Plucked and struck notes are written up to the next
note of their layer and hand, but not past the end of their bar unless the key was held longer.
This keeps a recording of short presses from being all rests.

**Values.** Lengths are cut into values that leave the beats visible, tied where needed; only a
quarter from the middle of a beat crosses one. Rests are not dotted. A drum stroke is one note
followed by rests.

**Voices.** A staff has at most two voices. With several layers on it, the highest layer is one
and the rest the other. A single layer gets a second voice only where a note is held while others
start. A note that would need a third voice is cut short.

## What is left out

No accidentals in bars are needed (see above). There are no slurs, dynamics, articulation, pedal
marks, lyrics or repeat signs, and loudness is not shown. Octave changes are by clef only, not by
8va lines, so a very high instrument among others can stand on many ledger lines. Scores stop at
3,000 bars.

## Files

MusicXML 4.0 holds the parts, voices, ties, beams and triplets; MuseScore and other programs lay it
out themselves. The PDF is A4 with symbols as outlines and words in Helvetica, so letters outside
Latin-1 show as question marks there; the PNG pages use the app's font.
