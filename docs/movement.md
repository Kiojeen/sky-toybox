# Walking and flying: how it moves, looks and sounds

The Walk mode (the Walk button on the stage) lets you steer a kid by hand. This is how it feels,
where the numbers come from, and what is still a guess. The game's own controller is code in its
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
| Camera | fixed distance | looks 0.10 s ahead, pulls back up to 10 units and widens by 8 degrees with speed; the user's own zoom is kept |

In the air the body lies forward as speed rises, leans into a turn, and tilts with the camera's
pitch (a gain of 0.35, at most 14 degrees). Clips are mixed, never swapped (`walk/mix.rs`), so
nothing pops between a run, a take-off, a glide, a dive and a landing.

Walls come from `render`: steep triangles taller than 1.5 units (and opaque parts taller than 5)
go in a grid the stage can ask for the nearest push out of. Only walls that are in the level's
meshes can be felt; props that are drawn by effects have no collision.

## Particles

`crates/render/src/movement_fx.rs` makes them and draws them with the stage's own particle
pipeline and our own shaders. At most 720 at once.

- On the ground: dust from each foot, bigger when running; puffs and a ring on a landing, bigger
  for a harder one; a small cloud from a jump. The look follows the ground: sand is pale and
  plentiful, snow adds glints, mud throws dark drops, water throws bright drops, tile and wood
  hardly raise any.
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
| Wind while flying | `WindLoopMedium`, `WindVertical`, `OtherAvatarWind`, `ZeroGWind2D` | none of them hold a sound in the banks |

Because the wind events are empty, the wind is built from the wind rushes of the boost: three
overlapping grains with a low-pass filter that opens with speed, so it rises as the kid speeds up
and falls as it slows. A footstep is chosen by the ground under the kid and the gait, never the
same recording twice running, and loudness follows speed. Mixed in: footsteps, landings, flaps,
lift-off, boost, dives and wind. Switch it off under Settings, Movement sounds.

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

- The game's real accelerations, turn rates and flight speeds. Ours are tuned by eye and by the
  clips' pace.
- What `hd` and `hsk` mean in the footstep names, and which recordings the game picks for water
  that is not deep.
- Which ground a mesh is, when its name does not say. The level's default is used then.
