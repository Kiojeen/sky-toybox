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
* The way to a real gain is fewer cloud pixels (the clouds at half the height and width, put
  back with a depth-aware upscale), which is a change to how clouds look and so a decision, or a
  distance field that saturates later than six voxels. Neither was done.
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
* **Per frame.** Every section draws in 0.05 to 1.1 ms of CPU on average, 5 ms at worst.
* **History.** The undo history keeps whole projects, which is cheap because the heavy parts of a
  project are shared: on the 27-shot example film, the check that nothing changed takes 3 us per
  frame (the app makes it, and the unsaved-work check, once each), a snapshot 16 us, recording
  a change 33 us, an undo and redo 68 us. A frame of that film is 3.8 ms, 70 per cent of it the
  renderer encoding its passes for nine scenes and 20 per cent the panels, so a smaller history
  would gain nothing; keep it as it is.
* **Start.** The window is up 0.3 to 0.4 s after the program starts. The game is read by seven
  background threads that use about 2.6 CPU seconds in the first four; the whole library is ready
  in under a second once its indexes are cached. 185 MB resident on Home.
* **Loading a level** takes 0.2 to 0.45 s for most levels. The outlier is DuskMid_Past, 1.0 to 1.4 s
  of which 1.3 is `LightField::new`, the baked light that kids take where they stand: a
  serial walk over millions of samples of the ground (2.2 million cells, over 150 MB). Spreading
  it over threads, or giving it a faster hasher, did not make it faster, since it is bound by
  memory. Building it lazily, or from a coarser grid on big levels, would; neither is done.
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
