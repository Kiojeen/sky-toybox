# Animations

The Animate section makes movements of the user's own. This page says how they are stored, what the
files hold and how movement from other programs gets onto a kid.

## What an animation is

`data::kid::motion::Motion`: something underneath, and poses on frames at 30 a second.

- Underneath (`Base`) is standing still, the T-pose, an emote of the game's by name, or movement
  from a file (`Track`). It can be held at one moment, begin later or run at another speed. An
  emote is only named, never copied, so a file that is shared holds nothing of the game.
- A pose (`Key`) holds how far joints are turned from what lies underneath, in degrees, and how far
  the hips are moved. The turns mean the same as in the posing panel of Avatar.
- Between two poses the kid follows the way chosen on the first: flowing through (no stop at the
  pose), smooth, even, slow at one end, or held. A repeating animation also goes from the last
  pose to the first.

`AnimLibrary::set_own` turns one into an ordinary clip in a pack of its own, `own:<id>`. From there
on nothing knows the difference: kids, films, capes in the wind, prints and exports take it as they
take an emote. Clips play at half of their stored pace, so such a pack says 60 frames a second.

## Files

| File | In | Out |
| :-- | :-- | :-- |
| `.toyanim` | All of it, every pose as it was | The same: JSON with a version |
| `.glb`, `.gltf` | Each animation in the file | The kid in its outfit, in the T-pose, with the movement |
| `.bvh` | The movement | The kid's bones and the movement, in metres |

Movement that comes in is cut at two minutes. It becomes what lies underneath, so poses can be put
on top of it.

## Other skeletons

Movement from another program is kept as turns of each bone away from the T-pose, measured along
the axes of the character and not of the bone, so it does not matter how the other program
orients its bones. Joints are found by name: the game's own, or the usual ones of Mixamo, Blender,
VRM and motion capture. A character that rests with its arms down is brought to the T-pose first.
The way the hips travel is scaled by the height of the hips.

The T-pose comes from the starter body's mesh. The pose the animation packs call their base is a
different one and does not fit.

## Walking and flying as the kid

`src/stage/walk.rs` moves the kid for the Walk mode and chooses the clips that show it; [movement.md](movement.md) has the numbers, particles and sounds.

- The game's walk and run clips cover 15.8 and 45 units a second at their own pace (the kid is
  about 15 tall), and a jog 28. The kid walks and runs at those speeds, so its feet stay put on the
  ground; between them, the walk turns into a jog and the jog into a run as the speed rises.
- Clips are never swapped: each has a weight that moves toward what is wanted, and the picture is
  all of them mixed (`AnimLibrary::sample_layers`). The repeating ones are set by how far the kid
  has gone, not by time.
- Letting go at speed plays the game's stop for the foot that is forward; turning leans into
  `dPadWalkL` and the like; a jump plays the rise and the fall of the game.
- The game keeps single poses for flying: gliding forward, banking, climbing, sinking, diving,
  boosting and braking. They are mixed by how the kid moves, and the body lies forward the faster
  it goes. A flap plays over them.
