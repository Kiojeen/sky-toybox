# Performance

How the renderer and the app are measured, what was found, and what is left. Numbers come from
one machine (an AMD Renoir laptop chip with its integrated GPU, Vulkan through RADV, a desktop
running beside the tests that kept the GPU 70 to 80 per cent busy). Read them as ratios; on a
graphics card each frame is several times faster.

## Measuring

Every measurement is an ignored test, so nothing here costs the app anything. They need the game
and a GPU, and return early without. Build them with `--profile quick` (optimised, quick to
link); CPU times in the plain test profile say nothing.

| What | Command |
| :-- | :-- |
| GPU time of each pass of a level frame | `cargo test --profile quick -p render -- --ignored --nocapture level_pass_timings` |
| Frame time of levels, and allocations | `... level_frame_timings` |
| What the scene pass pays for (plants, water, clouds, terrain) | `... level_scene_breakdown` |
| Load time, with and without the cloud build | `... level_load_timings`, `... level_load_phases` |
| The stage (kid) by style: CPU, GPU, allocations | `... stage_frame_timings` |
| Posing one kid (a clip, and a clip faded into another), with a checksum of the matrices | `cargo test --profile quick -p data -- --ignored --nocapture sampling_costs` |
| Every section of the app: CPU per frame, and whether it asks for the next frame at once | `cargo test --profile quick --lib -- --ignored --nocapture section_frame_costs` |
| What the undo history costs on the 27-shot example film | `cargo test --profile quick --lib -- --ignored --nocapture session_costs` |

`TOYBOX_LEVELS=Dawn,MainStreet` picks levels and `TOYBOX_SIZE=1280x800` the size. Pass times use
timestamp queries that only test builds switch on (`crates/render/src/timing.rs`), so a pass
that is added to the renderer is timed by giving it `crate::pass_times("name")`.

The GPU shares its clock with everything else on the machine, so the pass timings are the least
of six batches of ten frames. Even so, two runs of one build differ by 3 to 5 per cent, and
any change smaller than that has to be shown by a second run, or by alternating the two builds.

To judge a picture rather than a time, `compare_with_references` writes the same views to
`target/level_compare` for any build; the pictures show game content and stay out of the
repository.

## The robot

`the_robot_breaks_nothing` (`src/dev/robot.rs`) clicks, drags, types and presses keys at random in
every section but Live, and reports panics, numbers that are not numbers and frames over 120 ms with
the steps that led there. `TOYBOX_SEED`, `TOYBOX_RUNS` and `TOYBOX_STEPS` choose what it does. It
opens no file dialogs, but a random click can still save or fetch something, so run it sealed off,
with an empty home and the game mounted read-only. On Linux, with `GAME` the install, `ROBOT` the
program that `cargo test --profile quick --lib --no-run` names, and `ROOM` an empty folder under
`target/`, all full paths:

```sh
unshare -rnm bash -c '
  mount --bind "$GAME" "$GAME" && mount -o remount,ro,bind "$GAME" &&
  exec env -u DISPLAY -u WAYLAND_DISPLAY HOME="$ROOM" XDG_RUNTIME_DIR="$ROOM" SKY_PATH="$GAME" \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent PATH=/nonexistent \
    "$ROBOT" --ignored --nocapture --test-threads=1 the_robot'
```

Copying waits for a clipboard that is not there, so copies look slow in it.

## What was found

A level at 1080p, in ms of GPU time:

| View | Before | After |
| :-- | --: | --: |
| MainStreet at the spawn | 15.0 | 9.7 |
| DuskMid_Past at the spawn | 16.8 | 15.3 |
| Every other view of eight levels | 6.6 to 30 | the same, within noise |

* **Terrain was shaded before what stands on it.** The terrain's colour layers are the dearest
  pixels of a level (three texture reads at 16x anisotropy, sun, sky, flames), and they were
  drawn before the meshes, so everything a mesh covers was shaded for nothing. The depth
  pre-pass was already there; the meshes now come between it and the colour layers. The scene
  pass of MainStreet fell from 10.4 to 4.8 ms. A layer also drops a fragment whose weight is
  too small to show before it shades it.
* **Flames cost every pixel 32 times.** `flame_light` worked out a flicker (two sines) and a
  reach for each flame for each pixel. The flicker and the reach are now worked out once per
  frame (`FrameUniform::light_up`) and a pixel beyond a flame's reach skips it.
* **Clear parts of see-through surfaces** skip their lighting. This saves about 10 per cent of
  the blended pass in DuskMid_Past.
* The pictures of eleven views differ from the old ones by at most 5 of 255 (mean below 0.14).

Where it stands, most of the rest is the volumetric clouds: 8 to 19 ms of the 20 to 30 ms
frames of the overview of a level with clouds, plus 2 to 6 ms for the pass that finds where
they begin. Those frames are the "overview" views in `level_pass_timings`.

* Over-relaxed sphere tracing (steps 1.5 times longer, taking back the ones that overshoot)
  and a cheaper tile pass saved about 5 per cent, which is within what a second run changes; they
  were not kept. Capping the trace at 48 steps instead of 160 changes neither the time nor the
  picture, so long rays are not the cost. Without the lighting, the trace alone is 9.5 of 16 ms.
  What a step costs is four sines for the undulation, a distance read and a noise read, each
  evaluation about a hundred cycles.
* The real gain was fewer cloud pixels. A live view traces one pixel of every four, a different one
  each frame in a fixed order of four, and `cloud_join.wgsl` puts the picture together from the four
  nearest traced pixels, leaving out those on another cloud and those nobody traced because something
  solid is in front. The
  temporal anti-aliasing averages over the four. Stills and exports still trace every pixel
  (`quarter_clouds`). Six views compared with the full trace differ by 0.08 to 0.23 of 255 on
  average, with at most 0.65 per cent of pixels more than 8 off, and flicker no more
  (`clouds_of_one_pixel_in_four_look_the_same`; `TOYBOX_COMPARE` keeps its pictures).

  | View at 1080p, ms of GPU | Every pixel | One in four |
  | :-- | --: | --: |
  | Dawn at the spawn | 22.5 | 17.0 |
  | Dawn, overview | 43.8 | 22.6 |
  | MainStreet, overview | 25.1 | 19.1 |
  | DuskMid_Past, overview | 27.3 | 19.8 |
  | Prairie_ButterflyFields, overview | 43.6 | 22.1 |
  | Sunset_Theater, overview | 23.0 | 17.5 |

  Views from the ground without clouds are the same as before.
* What is left of a light level is fixed: at 1080p the temporal anti-aliasing is 1.3 ms, the
  atmosphere 0.7, the tonemap 0.6 and the bloom about 1.3.

The stage (the kid) is cheap: 0.9 ms of GPU for the kid and 0.2 to 1.8 ms more for the painterly
styles, 0.2 to 0.5 ms of CPU, about 200 allocations a frame. Posing one kid takes 15 us (it was 19) and 21 us with a clip faded in (it was 37): the inverse of each bind matrix is taken only for bones a clip leaves alone, the bone map between two packs is made once, and the name map of a pose is sized before it is filled. A level frame is 1.1 to 2 ms of CPU
and about 450 allocations (100 to 350 KB), mostly wgpu's own; the lists of what is visible could
be reused between frames but it is not where the time is.

## The app

* **Idle.** Every section except the three with a 3D view (Avatar, World, Animate) asks for no
  frame while nothing changes; those three redraw all the time because something in them moves.
  A started app on Home used no CPU over five seconds.
* **Per frame.** Every section draws in 0.05 to 2.8 ms of CPU on average, 5 ms at worst, but for
  the odd frame that first fills a list.
* **History.** The undo history keeps whole projects, which is cheap because the heavy parts of a
  project are shared: on the 27-shot example film, the check that nothing changed takes 3 us per
  frame (the app makes it, and the unsaved-work check, once each), a snapshot 16 us, recording
  a change 33 us, an undo and redo 68 us. A frame of that film is 3.8 ms, 70 per cent of it the
  renderer encoding its passes for nine scenes and 20 per cent the panels, so a smaller history
  would gain nothing; keep it as it is.
* **Start.** The window is up 0.3 to 0.4 s after the program starts. The game is read by seven
  background threads that use about 2.6 CPU seconds in the first four; the whole library is ready
  in under a second once its indexes are cached. 185 MB resident on Home.
* **Loading a level** takes 0.2 to 0.45 s for most levels. The outlier is DuskMid_Past, whose
  baked light (`LightField::new`, millions of samples of the ground) is a serial walk bound by
  memory. It is kept in flat blocks of 8 by 8 columns with an index and one dense list of cells,
  where it was a hash map of cells: the level loads in 1.1 s instead of 1.6.
* **Rays.** What is under the pointer, the camera behind a wall and a clear place for a kid to stand
  are found with rays, and each ray looked at every triangle of whatever its line came near. In a
  shared space the search for a place to stand froze one frame for up to 2.5 s. A mesh now has
  boxes around runs of 16 triangles, and around 16 of those and so on (`stage/rays.rs`), made at its
  first ray in one pass. The robot below no longer finds a frame over 120 ms there.
* **Avatar** took 5.7 ms of CPU a frame, most of it the emote menu looking through every clip for
  every group each frame. The lists are kept until something they depend on changes: 2.8 ms.
* **Without the keyboard** (another window is in front) the 3D view draws 30 times a second unless
  a kid walks or acts.
* **Detail.** "3D picture" in Preferences sets how many pixels the 3D view draws. Automatic starts
  with all of them and goes down in steps to 0.55 of the width and height while frames take
  too long, and only if fewer pixels do help; it comes back when there is room. Exports and stills
  are not touched (`stage/detail.rs`).
* **Size.** The release binary is 37.1 MB. Large code that runs rarely (web requests, window
  system protocols, the clipboard) is built for size, which takes off 0.5 MB without slowing
  anything that draws. Unused dependencies were removed from six crates; they never reached the
  binary. A global `opt-level = "s"` would take off much more and slow down the decoders and the
  voxel work, so it is not used.

## Left alone

* The OpenGL fallback cannot start: the stage's post pass reads a depth
  texture with `textureLoad`, which GLSL cannot express, so the app panics at creating its
  pipelines on a machine whose only backend is OpenGL (`headless::backends` offers it as a
  fallback). Reading depth as an unfilterable float texture would be the way out.
* Memory while a level loads is 380 to 550 MB at its peak for most levels (the resident peak the
  benchmark prints is for the whole process, so it only grows from level to level).
