//! What an agent has to know before it films, makes music or dresses a kid. Sent by the server
//! itself, so that it always fits the program it comes with.

/// Sent when a client connects.
pub const SHORT: &str = "Make short films, music and outfits with the world, the instruments and the characters (\"kids\") of Sky: Children of the Light, from the user's own copy of the game. \
Read `guide` first: it has the units, directions and a way of working. Find material with `find`. Films: build scenes with `set_scene`, `set_kid` and `set_prop`, \
look around with `look`, make shots with `set_shot`, then `set_title` and `set_sound`, check with `preview`, `save_film`, and `export`. \
Music: `set_sheet`, `set_notes`, read it back with `sheet`, hear how it sounds with `listen`, `save_sheet`, `export_sheet`, and put it in a film with `set_sound`. \
Outfits: `set_kid`, `suggest`, and pictures with `portrait`. You see pictures of what you make: look at them and mend what is wrong before you go on.";

const GUIDE: &str = "\
HOW A FILM IS MADE UP
A film is a row of shots. Each shot is filmed in a scene. A scene is one of Sky's levels, or a studio backdrop, with its own kids and props. \
The same person in two scenes is two kids with one name: a new kid takes the looks of the last one of that name.
Scenes, kids and shots can be meant by name or by number; a shot's number is its place in the film. `set_...` makes a new thing when you do not name one, and changes only what you give when you do. \
Giving `camera` replaces the whole camera; giving a kid in `kids` replaces that kid's whole part in the shot. `undo` takes back the last change.

UNITS AND DIRECTIONS
Places are [x, y, z] in units, Y up. A kid is about 15 units tall with its eyes at 13; height -2 to 2 makes it from 10 to 20 units, a small child to a tall elder; chibi is smaller still with a large head. Ten units are one of the game's metres. \
[x, z] means the ground there: use it for everything that stands or walks, levels are hilly.
Facing is in degrees: 0 looks towards -Z, 90 towards -X, 180 towards +Z, 270 towards +X.
Two kids hold each other or play together best 5 to 7 units apart. Pair emotes (hug, high five, carry) are made of two clips, one for each kid; face them to each other.
Times in seconds. Those inside a shot count from its start; titles and sounds from the film's start.

MOVING
A `path` is marks of time and place; the kid walks or runs by its speed. A stroll is 4 units a second, a brisk walk 8, a run 12 to 20. \
Marks on the ground follow the hills. To fly, give marks as [x, y, z] well over the ground (more than 8 units, or they snap to it), set walk to false, and add an act `glide`, `flap` or `dive`; 25 to 60 units a second looks right. \
Acts are emotes: find them with find emotes. Most emotes have four levels: 1 and 3 are animations of their own, 2 and 4 are those with particle effects (hearts, tears, sparkles); ask for one with `level`, and without it you get the animation as it is. An act plays over walking. Leave a little time before and after.

THE CAMERA
Easiest is `frame`: kids, a size (close, medium, full, wide, far), an angle (0 the face, 90 its left side, 180 its back, 30 to 45 is the classic), a height over what it looks at, and side for where the kid is in the picture (-0.33 leaves room to look into on the right). \
Or give `eye` and `target`. `from` alone is a still camera; with `to` it moves there, with `move` it makes a ready move: Push in, Pull out, Orbit left, Orbit right, Crane up, Crane down, Truck left, Truck right, Pan across, Tilt up, Dolly zoom, Rack focus. `keys` is for longer moves. \
`follow` carries the camera along with a kid, with `lag` seconds to catch up and `turns_with` to stay behind it as it turns; `look_at` keeps turning it to one. `lens` is in mm: 24 shows the place, 35 is natural, 50 to 85 is for faces and presses the background closer. \
`f_stop` 1.4 to 2.8 blurs the background. `shake` 0.1 to 0.3 breathes like a hand.

LIGHT AND MOOD
`light` takes the light of one of the level's areas (find lights), or moves the sun: sun_height 5 to 15 is golden, -5 is dusk. haze thickens the fog. A look's warmth, saturation, contrast, exposure, vignette and grain finish the colours; small values (0.1 to 0.3) are plenty. \
Styles: Original is the game's own. Others: Cel / Toon, Soft Pastel, Golden Rim, Spirit Glow, Anime / Genshin, Ghibli Gouache, Watercolor, Oil Paint, Ink Wash, Noir, Sketch, Dreamy Glow and more. One style for the whole film, or a change that means something.

A WAY OF WORKING
1. Decide the story in one sentence, then in beats: who wants what, what changes, what is the last picture. 45 to 150 seconds is a good length.
2. Choose levels (find levels). Make a scene for each; look around it with `look` around and above; find spots are cameras the game itself uses, and find things tells where its buildings stand. Choose a place with something behind it.
3. Dress the kids so they can be told apart from far away: different capes and hair.
4. Choose the music first and `listen` to it: cuts on its onsets, and the film's turn where it swells.
5. Make shots. Open wide to show the place, come close for feeling. Cut between sizes, not between two that are nearly alike. Keep who is left and who is right. Shots of 3 to 7 seconds; hold the important ones longer.
6. After each shot, `preview` it and look: is the kid in the picture, is anything before it, is it too dark, is the camera in a hill? Then preview the whole film and look at it as a row.
7. Few titles and short ones, in quiet pictures. Pictures should tell the story without them.
8. `save_film`, so the person can go on in the app, then `export`, and ask `export_status` with wait until it is done. An export takes from as long as the film to ten times that.

MUSIC
A sheet is layers, each played by an instrument (find instruments) on its pad of keys: fifteen for melodies, eight for drums, bells and handpans, four for the fortune drum and cymbals. \
A note is a key, not a pitch: the sheet's key (key: C to B) raises every key, as in the game, and every instrument plays one major scale over two octaves. Time is bars and beats, from 1; beats are quarter notes. \
Keys are named by the pad, A1 at the top left to C5 at the bottom right (A1 to B4 for eight keys). `sheet` says what each key sounds, for instruments that have pitches, and `=C4` or `pitch: \"C4\"` picks the key that sounds it. \
`set_notes` takes notes as text, one word for keys that sound together: `A1`, `A1+C3` for a chord, `:0.5` after it for how many beats it lasts (1 if left out), `!70` for how loud (1 to 100), `.` for a rest, `@4` to go to bar 4 or `@4:2.5` to beat 2.5 of it. \
Each word begins where the last ended. Example, two bars in 4/4: `@1 A1 A1 B3 B3 B4:0.5 B3:0.5 A1:2 | @2 C1+C3:4`. `sheet` writes the notes back in the same text, a bar to a line. \
Plucked and struck instruments ring out by themselves; winds, strings and the voice hold a note as long as it lasts, so give them lengths. \
A way of working: `set_sheet` (name, bpm, key, layers); `set_notes` a few bars at a time; `sheet` to read it back; `listen` with `sheet` to hear how loud it is and whether it clips; mend; `save_sheet`; `export_sheet` for others; `set_sound` with `sheet` to put it in the film. \
`undo` with what sheet takes back the last change to the sheet. The server cannot play the game or press its keys.

KIDS AND OUTFITS
`set_kid` with only `scene` and `kid` says what the kid wears. `find clothes` lists pieces by slot (Body is pants, Wing capes, Hat hair accessories, Horn head accessories), `find dyes` the dye bench. \
`wear` puts pieces on, `take_off` takes a slot off, `starter` begins again, `dye` takes #colours or dye names, and `cape` sets the level of the cape (`level` 0 to 15: levels 1 to 5 light that many diamonds, 6 to 10 put a frame round each diamond in turn from the top, 11 to 15 a third piece). \
`suggest` asks the app's engine: looks, pieces for one slot, a look around a colour, the dice, or a score, with a mode, a seed and slots to lock; nothing changes until `wear` names a result. \
`portrait` pictures a kid from several angles, in an emote, under a light: `angles` [0, 90, 180, -90] goes all the way round. A studio backdrop with `Studio Neutral` light shows colours best. \
`find spirits` lists the spirits and guides that can be worn whole, and `set_kid` `as_spirit` dresses a kid as one (wear and dye come after it). \
Instruments and tools in `find clothes` list their own clips: `emote` takes one as `pack/clip`, the kid takes out, holds, plays or puts away. The prop itself stays on the back. \
`print_check` tells whether a kid would print.

WHAT IS NOT THERE
No speech or lip movement, no creatures that can be directed (but the level's own move), no fire or rain to place; levels with rain or snow have their own. \
The films show thatgamecompany's world: they are for the person and their friends, within the game's rules.";

pub fn full() -> String {
    GUIDE.to_owned()
}
