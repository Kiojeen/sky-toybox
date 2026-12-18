# Walking, flying and sliding: how it moves, looks and sounds

The Walk mode (the Walk button on the stage) lets you steer a kid by hand. This is how it feels,
where the numbers come from, and what is still a guess. What one recording of the game showed, with
the timings, is in `movement-reference.md`. The game's own controller is code in its
program and is not in its data files, so none of it is a copy: it is built to match what the
data does say and to look right next to the game.

## What the game's data says

The data gives the clips, the sounds tied to them and a few flags, and nothing else about
movement.

- `Vars.lua` has only `kJumpQueueTime` (0.304 s), `kGenerousJump`, `kHoldToRise`, `kDPadRunOnTouch`
  and `kAutoPitch`. There are no speeds, accelerations or turn rates anywhere in the data.
- A walk is `dPadWalk`, 20 frames; a jog `dPadJog`, 20 frames; a run `dPadRun`, 60 frames. Played
  at their own pace they cover about 15.8, 28 and 45 units a second (a kid is about 15 tall).
- The walk and the jog name a footstep sound at the 6th and the 16th frame of a cycle; the run at
  the 6th, 16th, 26th, 36th, 46th and 56th. Those are where a foot is down, and the walker reads
  them from the animation list at run time instead of assuming.
- The flap clips (`flapU2` is 11 frames, `flapPV2`, `flapPF1` and `flapPU2` are 12) name their
  flap sound on the first frame. Flying poses are single frames: gliding, forward, left, right,
  up, down, dive, boost, brake and the two landings.
- A slide has a full kit in `CharKidAnimGroundNav`: the crouch (`slideLoopL`, `slideLoopR`, one
  frame), one-frame low poses for going forward, back, left or right with either foot ahead
  (`slideLow` + direction + foot), a landing into a slide (`jumpToSlideL` and `R`, 9 frames;
  `jumpSmlToSlide`, 5), the stops (`slideToStopSlow`, 25 frames; `slideToStopSlowVar`, 24;
  `slideToStopFast`, 36) and a leap out (`leapFromSlideL1` and `R1`, 3 frames). `slideHigh` poses
  are an upright stance whose use is not known; `skating` belongs to the ice-skates prop.
- No movement clip names a particle. The game starts dust, wind and trails from code, so ours are
  our own (below).

## Feel

`src/stage/walk.rs` moves the kid and chooses what it shows, with the small parts in
`src/stage/walk/`. Before this work it set off at 75 units a second squared with no jump buffer,
no hold to rise, no walls, a floor sampled a frame late and a landing that snapped to the ground
(the numbers below are from the old controller and the new one, measured by the tests in
`src/stage/walk/tests.rs`).

| | Before | Now |
| :-- | :-- | :-- |
| Speed on a walk, jog, run | 15.8, 28, 45 | the same, so the feet stay planted |
| Flight speed ease, up and down | 0.9 and 0.6 a second | 1.5 and 0.8, so a glide builds and a dive bites quickly |
| Jump | a tap only | a press up to 0.30 s before touching down jumps on arrival; 0.14 s after leaving an edge still jumps; holding Space lifts a little longer, up to 0.3 s |
| Flap | fixed power | scales with the cape's light, 0.6 to 1; holding Space in the air flaps again |
| Light | spent by a flap | a flap costs 1, a boost 0.5 a second, a dive 0.85 a second, and it comes back at 0.45 a second on the ground |
| Landing | snapped | a gliding landing flares and slides to a stop over 0.7 s; a fall faster than 32 units a second bends the knees for 0.3 s and keeps 55% of the speed |
| Floor | one sample, a frame late | the floor under where the kid is going; a step up is shown over a few frames, not in one |
| Walls | none | the kid slides along them |
| Camera | fixed distance | looks 0.10 s ahead; on foot it pulls back a little, in flight up to 22 units back and 8 degrees wider (the recording has it two to three times as far back); the user's own zoom is kept |
| Ice | none: ground was never read as ice | a slide, below |

In the air the body lies forward as speed rises, leans into a turn, and tilts with the camera's
pitch (a gain of 0.35, at most 14 degrees). Clips are mixed, never swapped (`walk/mix.rs`), so
nothing pops between a run, a take-off, a glide, a dive and a landing.

Walls come from `render`: steep triangles taller than 1.5 units (and opaque parts taller than 5)
go in a grid the stage can ask for the nearest push out of. Only walls that are in the level's
meshes can be felt; props that are drawn by effects have no collision.

## Sliding on ice

`src/stage/walk/slide.rs` has the maths (pure functions, tested alone) and `walk.rs` the state.
On ice the kid goes into a slide as soon as it has more than 6 units a second, whatever it was
doing: a walk, a run, or a landing from a glide (which keeps 95% of the speed and skips the
bend of the knees). The body crouches with the clips above. The numbers are ours: the recording
fixes the timings (slides of 1.8 and 2.6 s that lose nothing, a stop on snow in about 0.85 s,
a hop of 0.8 s) and nothing else.

| | |
| :-- | :-- |
| Speed held by the stick | up to 30 units a second, 52 with the run key; it builds at 15 a second squared |
| Steering | the velocity turns toward the stick at 1.7 rad/s, and the body follows at 3 rad/s, so it is seen side-on in a bend; the poses blend toward the side it goes |
| Pushing against the way | brakes at 9 a second squared |
| Stick let go | it coasts, losing 3 units a second plus 10% of its speed, and stops under 2.5 |
| Hop | the speed is kept, with half the air steering, and the leap clip is shown for the first 0.12 s |
| Leaving the ice | the crouch stays; the speed bleeds at 10 plus 2.4 a unit of speed; below 10 with the stick let go it plays the 25-frame stop (0.83 s), and with the stick held at walking or running pace it simply walks on |
| Sharp turn at pace | a turn faster than 1 rad/s above 15 units a second makes the turn sound, at most once in 0.9 s |

Which ground is ice, in the order tried:

1. The part under the foot. Level terrain is named `terrain:<level>:<material>`, and the game's
   own terrain table says material 22 uses a glacier texture (ice) and 35 snow, so those are read
   from the number (`Surface::of_terrain_part`). Before this, all terrain read as plain earth, so
   footsteps on terrain never knew snow or ice.
2. Meshes by name: `glacier`, `frozen`, `frost`, `skating` anywhere, and `ice` only as a whole
   word (so `Office`, `Device` and `Notice` are not ice, and `SunsetYetiParkBridgeCIce_01` is).
   In this install that finds the trial platforms, rinks, frozen props and a few bridges, not the
   big ice pools of every level, which are terrain or texture and are caught by rule 1 only where
   the material says so.
3. A per-level fallback: the level panel has an **Icy ground** switch that makes the whole level
   slippery. It is saved with the project. There is no list of icy levels in the data, so none is
   built in.

## Particles

`crates/render/src/movement_fx.rs` makes them and draws them with the stage's own particle
pipeline and our own shaders. At most 720 at once.

- On the ground: dust from each foot, bigger when running; puffs and a ring on a landing, bigger
  for a harder one; a small cloud from a jump. The look follows the ground: sand is pale and
  plentiful, snow adds glints, mud throws dark drops, water throws bright drops, tile and wood
  hardly raise any.
- A slide has a flat glow disc under the feet (pale on ice, warm on snow and other ground),
  frost rings that widen and fade, and flecks, half left lying and half thrown back as short
  streaks. None when the kid stands still or flies.
- A flap sheds a few warm sparkles from the cape's root, fewer when the cape is low on light.
- A lift-off bursts out under the cape; a boost throws streaks backwards.
- In flight: thin streaks of wind that stretch with speed, a glowing trail from each wing tip,
  and soft smoke behind the feet that starts when the kid is near top speed, diving or boosting.
  A hovering kid has none.

## Sounds

`crates/audio/src/moves/` reads the game's recordings at run time (in about a tenth of a second once the sound
index is ready, on a worker) and plays them through a voice of its own in the player. Nothing is
stored. The events, matched by the last part of the event path, and what they gave on a real
install:

| What | Events | Found |
| :-- | :-- | :-- |
| Footsteps | `stepNew`, `stepNewInitial`, `stepOff*` and the landing events | 947 recordings over 14 grounds, named like `fs_<ground>_<wk, rn, ld or of>NN` |
| Wading | `stepWater`, `stepDarkWater` | 6 and 5 |
| Flaps | `flapLocalNew`, `flapLocal`, `flapLocalIS` | 18 |
| Lift-off | `bigjump` | 17 |
| Boost | `AirBoost` | 3 long recordings and 4 wind rushes |
| Dives | `DiveDown`, `DiveUp` | 4 each |
| Slide loop | `SlideBase2Local`, `SlideBase2GlacierLocal` | 20 and 2 (dry loops named `SlideBase_<ground>_lp0N`, one set per ground, ice is `glc`) |
| Slide start, sharp turn | `SlideBase2LocalInitial`, `SlideCurve` | 13 and 10 |
| Wind while flying | `WindLoopMedium`, `WindVertical`, `OtherAvatarWind`, `ZeroGWind2D` | none of them hold a sound in the banks |

Because the wind events are empty, the wind is built from the wind rushes of the boost: three
overlapping grains with a low-pass filter that opens with speed, so it rises as the kid speeds up
and falls as it slows. A footstep is chosen by the ground under the kid and the gait, never the
same recording twice running, and loudness follows speed. Mixed in: footsteps, landings, flaps,
lift-off, boost, dives, wind and slides: the loop of the ground the kid is on fades in over 0.2 s
and out when it stops, quicker with speed, and the start and the sharp turn are one-shots. The
`_wet` variants are not used. Switch it off under Settings, Movement sounds.

The ground is read from the part under the foot (its texture or mesh name) and, where that tells
nothing, from the level. Names are a guess that is right for most levels and wrong for some; the
codes `hd` and `hsk` are not understood and are skipped.

### In a film

When a film is exported, every walker on a path gets footsteps on the ground of the level of its
shot, at the moments its feet come down (`src/stage/steps.rs`, the same strides as the live
walk). They are mixed in at export and are not a track you can see or edit. Not yet done: the
Film section's own preview does not play them, and flights in a film (there are none; a film
walks and stands) have nothing to sound.

## What is not known

- The game's real accelerations, turn rates, flight speeds and slide numbers. Ours are tuned by
  eye, by the clips' pace and by the recording's timings. The stop on snow takes about 1.1 to
  1.3 s here against 0.85 s in the recording.
- Which levels are icy, and where their ice is when it is not named: the switch stands in.
- What `slideHigh` is for, whether the slide sound loops differ by speed, and what the thin
  bright arc seen beside a sliding kid is.
- What `hd` and `hsk` mean in the footstep names, and which recordings the game picks for water
  that is not deep.
- Which ground a mesh is, when its name does not say. The level's default is used then.
