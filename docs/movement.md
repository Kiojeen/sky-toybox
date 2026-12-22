# Walking, flying and sliding: how it moves, looks and sounds

The Walk mode (the Walk button on the stage, or P) lets you steer a kid by hand. This is how it feels,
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

## What the game's program says

The program was read once, read-only and without running it, for the numbers its movement uses.
The game works in metres and seconds; a unit here is a tenth of a metre. What was found, and how
sure the reading is:

| What | The game | Here | Sure |
| :-- | :-- | :-- | :-- |
| Gravity | 0.6 of the Earth's, 5.886 m/s², times a level's own multiplier, and up to two thirds less in zero gravity | 58.86 units a second squared (was 62); levels' multipliers are not read | high |
| Easing | every ease keeps a fixed share per thirtieth of a second, so it does not depend on the frame rate | the same: keeping `k` per thirtieth is `1 - e^(-rate × dt)` with `rate = -30 ln k` | high |
| Holding the key to rise | the climb is capped at 2.7 m/s (7.7 in the orbit levels), with a strong push up while falling | a held key climbs toward 27 units a second while the cape has light, and the flaps of a held key never lift past it | high for the cap, medium for the meaning |
| Glide sink | open wings fall at most 0.05 to 0.5 m/s with the stick let go, more the faster, and at most 0.8 m/s with the stick held, less at speed | the same, in units: 0.5 to 5 let go, 8 easing to 5 held (was 9 whatever the speed) | medium |
| Speeds on foot | about 1.5, 2.8 (3.5 with a switch the game turns on) and 4.6 or 4.9 m/s | 15.8, 28 and 45 from the clips' own pace, which agrees | medium |
| Wind | sounds are driven by the speed through the air (less the wind), the speed up or down, the speed of a flap, and a wind noise of 0.9 in the air and 0.5 on the ground | the wind loops are mixed by the speed and the climb or fall; there is no wind to take away | high for the names, medium for how each is filled |

Not found, so still tuned by eye: the take-off speed of a jump (the game works one out for each
jump from where it will land), the flap's push, flight, dive and boost speeds, the light's costs
and recharge, turn rates, the acceleration and stop on foot, and the camera's distance and pitch.

## Controls

| Key | What it does |
| :-- | :-- |
| W A S D | run along the view; the arrows do the same |
| Shift | on the ground, walk; in the air, fly faster |
| Space | jump, and in the air flap |
| Hold Space | from a jump, take off and climb, flapping again while the cape has light |
| C | dive |
| Drag, scroll | look, and zoom |
| P (the walk key) | stop walking |

There is no flight key. Before, F switched gliding on and off and Shift ran faster. The game has
no such switch either (it does have a tutorial on taking off). Flying is now a press in the air,
or Space held on from a jump. The walk key is Shift because it is the only modifier free on the
stage: Ctrl is taken by Ctrl+S, Ctrl+E, Ctrl+C and the rest, and Alt+Space opens the window menu
on Windows. A run is the default because that is what a stick pushed all the way does in the game.

The view comes round behind the kid by itself while it moves, as if pulled on a string: a kid
going across the view drags it round by its speed over the distance (half as fast on foot as in
flight), and within a quarter turn of behind it also settles straight in. A kid coming toward the
view does not swing it, so holding back walks the kid to the camera instead of whipping the view
round (5 degrees in 1.5 s, against 119 degrees in 3 s for holding right). It waits 0.8 s after the
user last dragged the view and blends back in over 0.7 s, so a drag is never fought.

On the stage, a small bar shows the cape's light, a speaker that mutes every movement sound, and a
button for the card of keys in the bottom-left corner. The card can be closed and stays closed.
Both are kept in the preferences. A gamepad is not supported: the crate that would read one
(`gilrs`) needs the udev headers on Linux, which neither CI nor a plain install has.

## Feel

`src/stage/walk.rs` moves the kid and chooses what it shows, with the small parts in
`src/stage/walk/` (`ground.rs` on foot, `flight.rs` in the air, `camera.rs` the view that
follows). Before the first round of work it set off at 75 units a second squared with no jump buffer,
no hold to rise, no walls, a floor sampled a frame late and a landing that snapped to the ground
(the numbers below are from the old controller and the new one, measured by the tests in
`src/stage/walk/tests.rs`).

| | Before | Now |
| :-- | :-- | :-- |
| Speed on a walk, jog, run | 15.8, 28, 45 | the same, so the feet stay planted |
| Flight speed ease, up and down | 0.9 and 0.6 a second | 1.5 and 0.8, so a glide builds and a dive bites quickly |
| Jump | a tap only | a press up to 0.30 s before touching down jumps on arrival; 0.14 s after leaving an edge still jumps; holding Space lifts a little longer, and held past 0.3 s takes off |
| Flap | fixed power | scales with the cape's light, 0.6 to 1; holding Space in the air flaps again |
| Light | spent by a flap | a flap costs 1, a boost 0.5 a second, a dive 0.85 a second, and it comes back at 0.45 a second on the ground |
| Landing | snapped | a gliding landing flares and slides to a stop over 0.7 s; a fall faster than 32 units a second bends the knees for 0.3 s and keeps 55% of the speed |
| Floor | one sample, a frame late | the floor under where the kid is going; a step up is shown over a few frames, not in one |
| Walls | none | the kid slides along them |
| Camera | fixed distance | looks 0.10 s ahead; on foot it pulls back a little, in flight up to 22 units back and 8 degrees wider (the recording has it two to three times as far back); the user's own zoom is kept |
| Ice | none: ground was never read as ice | a slide, below |

A second round played the controller in tests at 30, 60 and 144 frames a second
(`src/stage/walk/feel_tests.rs`) and fixed what felt wrong:

| | Before | Now |
| :-- | :-- | :-- |
| Stop from a run | 0.97 s and 14.1 units, with two stop clips one after the other, which showed as a stutter | 0.45 s and 10.1 units, one clip: the speed falls in a straight line over the stop clip's own length |
| Pressing back at a run | never turned: the heading was blended toward the stick, and a blend of two opposite directions is no direction, so the kid ran on at 18 units a second for 5 s | turns in 0.15 s, slowing to 25 units a second, and is back at a run 0.25 s later; the heading now turns by an angle, at least 9 rad/s |
| Quarter turn at a run | 0.17 s | 0.13 s |
| Forward in flight, facing the camera | flew toward the camera | goes forward within 0.63 s |
| Turning round in flight | the same blend, so it could stick | a banked curve of 1.1 s at 55 units a second, leaning up to 17 degrees; the turn is at most 2.4 rad/s at cruise and 5 rad/s hovering, and 70% of that in a dive |
| Body turn in a frame | up to 2,400 degrees a second at 144 fps | at most 20 rad/s, so a turn on the spot takes a sixth of a second |
| One plan at 30, 60 and 144 fps | about 3 units apart, the top of a jump 21.5 to 23.5 | within 1 unit, the top the same to a tenth |
| Gaits | the walk, the jog and the run had their own step counters, so the legs jumped when the speed crossed from one to the next | one phase drives all three; the run clip holds three steps, so it is played a third at a time, and its footfalls line up with the walk's |
| Footsteps | could fire twice when a gait changed | 15 over a test run, 0.32 to 0.35 s apart, left and right in turn |
| A hard landing | not when running fast | any fall faster than 32 units a second bends the knees |
| Speed from the view's pitch | only the climb | looking down also speeds the kid up, looking up slows it |
| Taking off | F, then a flap | Space held on from a jump takes off after 0.3 s, and held on climbs: 79 units in 3 s, until the light is spent |
| Gravity, held climb, glide | 62; flaps only; a sink of 9 | the game's own, above |

Every ease is now `1 - e^(-rate × dt)` instead of `rate × dt` clipped at 1, and the position
moves by the average of the speed before and after, so a frame of any length gives the same
path. The start (0.58 s to 95% of a run) was right and is unchanged.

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
| Wind while flying | `WindLoopMedium`, `WindVertical` | four loops, gentle and strong (11 and 12.5 s), a dive and an upward one (16 and 11 s) |

The wind events were thought empty because their sounds are not on a timeline but on a sheet
driven by a parameter (the program names parameters for air speed, vertical speed, flap speed and
wind noise). The sound index already reaches recordings through those sheets; the movement kit
now takes the four loops from them, by name. A loop for being inside a cloud, on the same sheet,
is not used. How the four are mixed is ours: the gentle loop carries a slow glide and gives way as
speed rises, the strong one comes in from a third of top speed, the dive loop with a fast fall and
the upward one with a climb, and all of it grows with speed. The level eases at 3 a second, so it
rises and falls smoothly. Where a bank has no loops, the old stand-in is used: three overlapping
grains of the boost's wind rushes with a filter that opens with speed. A footstep is chosen by the ground under the kid and the gait, never the
same recording twice running, and loudness follows speed. Mixed in: footsteps, landings, flaps,
lift-off, boost, dives, wind and slides: the loop of the ground the kid is on fades in over 0.2 s
and out when it stops, quicker with speed, and the start and the sharp turn are one-shots. The
`_wet` variants are not used.

The speaker on the walk's bar mutes all of it. Under Settings, Walking and flying, there are
separate switches for footsteps (with landings and jumps), flight (flaps, the take-off, wind,
boosts and dives) and slides, and a volume. Everything goes through a soft limiter whose knee is
at 0.6, after a headroom of 0.7; rendered from a real install over a busy run and flight, the
peak was 0.72 and five samples in a million went past the knee. A recording is never played twice
running, and loops cross-fade over their seam and when the ground changes. Leaving the walk, or
the stage, hushes every loop, and a loop no frame has asked for in 0.4 s stops by itself.

The ground is read from the part under the foot (its texture or mesh name) and, where that tells
nothing, from the level. Names are a guess that is right for most levels and wrong for some; the
codes `hd` and `hsk` are not understood and are skipped.

### In a film

When a film is exported, every walker on a path gets footsteps on the ground of the level of its
shot, at the moments its feet come down (`src/stage/steps.rs`, the same strides as the live
walk). They follow the footsteps switch and the volume (not the speaker, which is for the live
walk). They are mixed in at export and are not a track you can see or edit. Not yet done: the
Film section's own preview does not play them, and flights in a film (there are none; a film
walks and stands) have nothing to sound.

## What is not known

- How any of this feels in the hand and sounds in the ear. The tests prove the numbers, not the
  feel: the turn rates, the view's follow and the wind's mix want someone to play and listen.
- The game's accelerations, turn rates, flight speeds and slide numbers, which the program read
  did not give (above). Ours are tuned by
  eye, by the clips' pace and by the recording's timings. The stop on snow takes about 1.1 to
  1.3 s here against 0.85 s in the recording.
- Which levels are icy, and where their ice is when it is not named: the switch stands in.
- What `slideHigh` is for, whether the slide sound loops differ by speed, and what the thin
  bright arc seen beside a sliding kid is.
- What `hd` and `hsk` mean in the footstep names, and which recordings the game picks for water
  that is not deep.
- Which ground a mesh is, when its name does not say. The level's default is used then.
