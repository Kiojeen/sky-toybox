# Movement reference: what a recording of the game shows

This is what was read from one screen recording of the game, in our own words: a kid walking,
flying, landing, running and sliding on ice in a snowy hub. No frames are kept in the repository
and nothing here is copied from the game. The recording is 1920 x 1054 at 60 frames a second,
20.8 s long, with a touch-style interface and no sound track.

It is one clip from one player. The camera follows the kid and was also turned and zoomed by the
player, so **absolute speeds could not be read from it**: the ground goes by at a rate that
depends on the camera's distance, which changes from one second to the next, and a kid is only
25 to 150 pixels tall. Timings, poses, effects and what happens in what order are reliable. Every
speed given here is either marked as a guess or comes from the game's clips, not from the
recording.

## Timeline

Seconds into the recording.

| Time | What happens |
| :-- | :-- |
| 0.0 to 1.3 | Standing, then walking forward on snow. The camera is close behind: the kid fills about 40% of the picture's height. The cape sways. |
| 1.3 to 1.5 | The cape opens, a flap with sparkles at the feet, and a take-off. |
| 1.5 to 9.3 | Flight. A glide with two thin white trails from the wing tips (1.8 to 2.5), a boost with orange and white streaks (2.8 to 5.8), flap bursts of sparkles at about 4.0, 4.25, 7.5 and 7.75, a wide-caped hover and then a steep descent from about 9.0. |
| 9.7 | Touchdown on ice from the glide, with no bend of the knees. A pale glowing disc appears under the feet at once. |
| 9.75 to 10.25 | A spread-skirted pose that turns the kid round, then it settles into the crouch. The camera swings from far to near in about half a second. |
| 10.3 to 11.4 | Crouched slide: one knee down, the ice disc and a few ripple rings under the feet, sparse white spray. |
| 11.3 to 12.25 | A hop out of the slide, about 0.7 to 0.8 s in the air. The disc fades while airborne. Direction and speed carry over: it lands and slides again. |
| 12.25 to 14.9 | A long steered slide of about 2.6 s. The body turns later than the way of travel, so the kid is seen sideways in the bends. |
| 14.75 to 15.0 | The slide leaves the ice for snow and stays crouched. The glow turns warm orange and the spray is dotted dashes behind. |
| 15.0 to 15.75 | It slows down and stops on a stone pad in about 0.85 s on snow. |
| 15.9 | Standing upright again. |
| 16.1 | A hop from the pad, gold sparks at take-off, 0.8 s in the air. |
| 16.5 to 18.7 | Running and bounding hops on snow with a warm glow at the feet and gold spark bursts at foot pushes (about 16.25, 17.0 and 17.4). |
| 18.75 | Back onto ice: the crouch and the glow begin at once. |
| 19.0 to 19.75 | Hops. |
| 20.0 to 20.8 | Lands on ice and slides to the end of the clip. |

## Slide

- **Start.** It begins on touching ice with speed, from a walk, a run or a glide, with no
  wind-up. From the air there is a short landing pose in which the kid turns to face the way it
  is going (about 0.3 to 0.5 s), then the crouch.
- **Pose.** One knee down, the other foot forward, the back leaning a little, the cape trailing.
  The body turns slower than the travel direction; in a bend the kid is seen side-on, with a
  leg out to that side.
- **Steering.** Gentle. A bend takes about a second to come round; there is no sharp turn.
- **Speed.** Constant or slowly rising while the stick is held; no obvious loss over 2.6 s. The
  slide did not feel faster than a run, perhaps a little faster.
- **Hops.** A jump out of a slide keeps its speed and direction, flies for about 0.8 s (the same
  as a jump from a run) and goes back into the slide on landing.
- **Leaving the ice.** The crouch carries onto snow with the glow turned warm, and the kid
  slows to a stop in about 0.85 s. Holding the stick on snow ends it sooner into a run.
- **Particles.** A pale glowing disc under the feet (flat, additive), a few widening ripple rings
  while on ice, and sparse white flecks, some left lying on the ground and some thrown back as
  short streaks. On snow the same, but warm. A thin bright arc with a dot at its head is seen
  once next to the kid; what it is (another player's trail, or an effect of the slide) is not
  known.
- **Camera.** It does not shake or change on a slide. It keeps its distance behind and follows
  the heading with a lag; the swing in on touchdown is the camera returning from its flight
  position.
- **Sound.** None to be taken from the recording.

## What the game's data adds

The slide has a full set of clips in the ground-navigation pack: one-frame crouches
(`slideLoopL`, `slideLoopR`), one-frame low poses for going forward, back, left and right
with either foot ahead (`slideLow` + direction + foot), a landing into a slide
(`jumpToSlideL`, 9 frames; `jumpSmlToSlideL`, 5), a stop (`slideToStopSlowL`, 25;
`slideToStopSlowVarL`, 24; `slideToStopFastL`, 36), and a leap out of a slide
(`leapFromSlideL1`, 3 frames). The `slideHigh` poses are an upright run-like stance whose use is
not known, and `skating` clips belong to the ice-skate prop, not to a slide.

The sound banks hold slide events (`SlideBase2Local`, `SlideBase2GlacierLocal`,
`SlideBase2LocalInitial`, `SlideCurve`) and loops named `SlideBase_<ground>_lp0N`, with a
`_wet` variant on most grounds: snow, glacier (ice), sand, grass, rock, wood, metal, mud,
water and others.

## How the controller compared

| | Recording | Our controller before | Now |
| :-- | :-- | :-- | :-- |
| Ice | slides | no idea of ice; footsteps never knew it was snow or ice either | slides |
| Landing from a glide onto ice | slide at once | a flare and a stop in 0.7 s | into the slide with 95% of the speed |
| Slide steering | slow, sideways drift | none | turn rate 1.7 rad/s of the velocity, 3 rad/s of the body |
| Slide to stop on snow | about 0.85 s | none | about 1.1 s to 1.3 s (bleed, then the 25-frame clip) |
| Hop out of a slide | speed kept | none | speed kept, 50% air steering, leap clip |
| Flight camera | 2.2 to 3 times as far back, pitched down about 35 to 40 degrees | 10 units back, 8 degrees wider | see `movement.md` |
| Jump air time | 0.7 to 0.8 s | 0.8 s | the same |

The slide stop on snow is longer than the recording's and the numbers are ours (see the list of
constants in `src/stage/walk/slide.rs`); they are tuned to the timings above, not measured.

## Not known

- The game's real slide speed, acceleration, turn rate and friction. Slide lengths of 1.8 and
  2.6 s without losing speed, and a stop in 0.85 s, are the only measured pieces.
- Whether the walk, jog and run blend the same way at a given speed: the recording has no steady
  stretch of walking or running long enough to compare.
- What the thin arc with a dot head is.
- What `slideHigh` is for.
- When the slide sounds start, loop and stop (no sound track).
- Which level the recording is in. It was not matched to any level in this install.
