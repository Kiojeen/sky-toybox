# Interface, movement and film: what changed, what is left

A review pass over the shell, avatar movement and the Film section. Each item says what was
wrong and what was done. The last part lists what was found and left alone.

## Shell

- **Search finds the commands that only had a menu entry or a key.** Save as, Export, Undo, Redo,
  About, Hide the interface and Quit are in Ctrl+K now, and common words lead to the right place
  ("settings" and "options" find Preferences, "keyboard" finds Shortcuts).
- **Ctrl+Page down and Ctrl+Page up go to the next and the earlier section.** Ctrl+1 to 9 cannot
  reach Music and Print, because Ctrl+0 belongs to the size of the interface. The shortcut list
  has the new row.
- **Files held over the window say what they will do.** A frame and a line of text cover the body
  of the section, and the text names what that section takes (a project everywhere, a sound in
  Audio and Film, a picture in Textures, and so on). It goes away when the files are let go or
  leave the window.
- **Film with no film open** told the user to frame the view and add a shot, which cannot be done
  yet. The status line now says to press New film. The disabled Title button says why.

- **Search finds the things of the open level.** Ctrl+K lists doors, gates and the other kinds of
  things in the level by name; choosing one selects it and looks at it.
- **"3D picture" in Preferences** (Look) chooses how sharp the 3D view is. Automatic draws fewer
  pixels only while the machine cannot keep up. Pictures and films are always made in full.

- **Phones and tablets** have layouts of their own, and controls for fingers: `docs/phones.md`.

## Movement on the stage

- **Walkers in films were slow.** Films laid kids' marks at paces from an old table (4.2 and 12.5
  units a second) while the game's walk and run clips cover 15.8 and 45. A kid walking between
  marks therefore played its clip at about a quarter to a half of its rate and looked as if it
  were wading. Marks, the clip rate and the choice of gait now share the clip speeds in
  `stage/play.rs`. A middle gait, the jog (28 units a second), was added to the gaits; Films show
  "Standing", "Walking", "Jogging" and "Running" for the way a mark is reached.
- **The camera of a walking kid no longer goes into a hill.** The follow camera keeps a clear
  height above the floor under it and tilts up over rises, easing back when the ground falls
  away.

## Film

- **Copy, cut and paste** (Ctrl+C, Ctrl+X, Ctrl+V, and Copy and Paste in the details panel) for
  shots, sounds, titles, emotes, a kid's walk in a shot, and a shot's camera. Pasted things are
  placed at the playhead (shots after the one under it), get new ids, are cut to the shot and
  can be undone in one step.
- **Title styles**: Shadow, Plain, Outline, Band and Glow. The preview and the export draw them
  with the same code.
- **Lens and held-camera presets.** One choice sets focal length, aperture and focus for an
  establishing shot, a natural view, a portrait, a close-up or a wide landscape. The held camera
  has five steps from tripod to running, each with its own amount and speed; the sliders stay for
  fine tuning.
- **Easing**: two new curves, "Ease both" (a gentler start and finish than the existing ones) and
  "Overshoot" (goes a little past and settles). Each has a hint in the list.
- **Music gives way under a voice.** Each sound track has a "Gives way" amount. While any other
  track plays, a track with a value above nothing is turned down smoothly (0.3 seconds down, 0.8
  seconds back up, short gaps bridged) in the preview and in the exported mix.
- **A shot can be filmed somewhere else without making a scene by hand.** Each shot has a
  "Place" in Details: a searchable list of the studio and every level, the places the project
  already uses first. Picking one moves only that shot. If a scene already stands there it is
  used; if not, a scene named after the place is made with copies of the kids of the shot's scene,
  dressed the same. What each kid does goes to the kid of the same name there (else the next one in
  order); paths are left behind and the camera starts again in front of the kids, keeping its lens.
  When the level is still to load, the camera moves with the kids once the level has put them at
  its start. "Filmed in" beside it picks any scene of the project, for two scenes in one level.
  The globe button next to "Shot" on the timeline adds a new shot in another place the same way.
  Undo takes each of these back in one step.
- **Choosing a map in World no longer moves the film's shots.** A scene holds the map, so picking
  another level in World (or "No level", the search, a drag onto the view) used to move every shot
  filmed in the open scene. When shots are filmed in it, the map now goes to a scene of its own
  (the same one "Place" would use, with copies of the kids), which is opened, and a note says so.
  A scene with no shots changes as before. Back in Film, a bar over the picture says the new scene
  has no shot yet and offers "Add a shot there" or "Not now". The tutorial "Film in more than one
  place" walks through the globe button, "Place", World and playing it through.
- **The pieces of a level come in groups, and each one can be gone to, moved and hidden.** Scene
  used to list a level's pieces one after another, hundreds of rows with many of the same name.
  Things of one kind (the variants of one mesh) are now one row with their number, which opens;
  the level's terrain and cloud banks come first, and repeated names are numbered. A piece clicked
  in the picture opens its group and is scrolled to. Selected has Look at, Take the kid there
  (the kid stands beside it, facing it), Hide, and Position, Turn, Tilt, Roll and Size, and the
  Move, Turn and Size handles work on placed objects of the level as on props. A move is kept with
  the scene as an offset from where the level has it; Put back and Put all back undo it. Terrain
  and cloud banks are part of the ground and can only be hidden. The game's files are not
  changed. The tutorial "Find, move and hide things in a level" walks through it.
- **Emotes are laid out like the game's menu, in the app's own look.** One long picker with a
  group menu became three tabs: Emotes, Stances and More (actions, flight, closet poses, your own,
  everything). Emotes starts with the last ten played (a clock on each), or a row of well-known
  ones before anything was played, then favourites and your own, then the game's groups
  (Gestures, Somber, Cheerful and so on) as headings with their number that fold away. Each tile
  has a dot for each of its levels, lit up to the one playing. As in the game, holding a tile
  fills its dots one by one, and letting go plays the level reached; a dot plays its level at once.
  Searching shows one list of everything that matches.
- **Things in a level say what they are under the pointer.** Doors, gates and the rest of a
  level's pieces could be clicked, but nothing showed it: a thin set of corners appeared and the
  panel stayed on Light. The pointer now outlines what it is over and names it, a click brings
  Selected forward with Look at, Take the kid there, Hide and the handles, and Look at stands far
  enough back for the whole piece to be in the picture.
- **A right-click in the picture offers what can be done there.** On a thing of the level: Look at,
  Take the kid there, Copy as a prop, Put back, Hide, and Hide all like it. On a kid: Walk as the
  kid, Dress and pose, Make a copy, Remove. On the ground: Bring the kid here, Walk from here, Look
  here, and Show the hidden things again. Dragging with the right button moves the camera as before.
- **The free camera has a speed.** The paper plane flies the camera alone, not the kid; its
  button says so, and a bar on the stage sets how fast it goes (a twentieth to ten times its usual
  speed, which still grows with the zoom) and lists its keys.
- **Switching scenes in Film works.** The Film section opens the scene of the shot under the
  playhead, so the top bar's scene menu used to snap back. Choosing a scene there now moves the
  playhead to the first shot filmed in it, or says that none is yet. Shot blocks on the timeline
  name their scene once a film has more than one.
- **A camera that follows a walk.** "Follows" in a shot's camera settings carries the camera
  along with a kid. "Turns as it turns" keeps it behind or beside the kid through turns, and
  "Catches up in" sets a lag (0.4 s when a kid is first chosen) so steps do not jolt the picture.
  The lag is an average of where the kid was over the last moments, worked out from film time
  alone, so scrubbing, playing and exporting give the same frames. "Start behind" puts one key a
  little above and behind the kid. Keys of a following camera are kept relative to the kid at the
  start of the shot, so dragging the picture or adding a key mid-walk still lands where it was
  seen. "Looks at" stays as before: the camera keeps its place and only turns.
- **Walks have a pace.** A kid's details and the bar over the picture while walking offer
  Stroll (9 units a second), Walk (15.8), Jog (28) and Run (45), and a slider for anything from 2
  to 80. The path's time follows the pace: a faster walk arrives sooner, and the shot grows when
  the kid would arrive after its end. Setting the pace of a whole walk retimes every leg; setting
  it on one mark retimes only the leg to it and moves the later marks with it. The pace is kept
  with the kid's part, so marks clicked later are laid at it. The gait and clip rate follow as
  before; "Takes" shows the length and the gait.
- **Preview this frame** in the export dialog renders the frame at the playhead at the export
  size and quality, with titles burned in, so the file can be judged before it is written.

## Found, not done

- **No sitting.** The stage has no seats; the level data the app reads has not been searched for
  where kids can sit.
- **Slow motion for a whole shot.** Shots run at one rate. A time remap per shot touches the
  encoder, audio mix and thumbnails together, so it was left.
- **Wing energy** (eight flaps, regained at about half a flap a second on the ground) was not
  compared with the game, so its numbers are still the app's own guess.
