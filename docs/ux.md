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
- **Preview this frame** in the export dialog renders the frame at the playhead at the export
  size and quality, with titles burned in, so the file can be judged before it is written.

## Found, not done

- **Walls do not stop a kid.** The floor grid only holds triangles that are not steep, so the
  stage knows no walls. A fix needs a second grid for steep triangles and a push-out query
  (position, radius, height) in `crates/render`, which another piece of work is changing.
- **No footsteps.** The stage plays no sound for feet. The game's step sounds depend on the
  surface; names for them have not been looked up.
- **No sitting.** The stage has no seats; the level data the app reads has not been searched for
  where kids can sit.
- **Slow motion for a whole shot.** Shots run at one rate. A time remap per shot touches the
  encoder, audio mix and thumbnails together, so it was left.
- **Wing energy** (eight flaps, regained at about half a flap a second on the ground) was not
  compared with the game, so its numbers are still the app's own guess.
