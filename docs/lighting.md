# How the game lights a level

What the World, Live and Film sections compute to draw a level as the game does. The numbers come
from reading the game's program and shaders and from comparing pictures; the code is our own.
`data::game::env` has the light, `render::level` the rest.

## The sky and the sun

A level has one `SetEnvDefault` and any number of `EnvNode` boxes, blended by where the camera is.
From the blend the game works out, once a frame and on the processor:

* **The gradient.** Five tints, from the bottom of the sky to the top, a quarter apart. Each is a bell
  `exp(-10 (t - at)²)`, divided by the sum of the bells. The first and last tints count twice, the
  second time a quarter outside the range, so the ends stay pure.
* **How far down it reads.** `(1 - y')^5`, where `y'` is the height of the sun once it is bent around
  an earth of radius 640 km. A low sun therefore reads the reds at the bottom, also for the light on
  the ground.
* **The sun's colour.** Colour times strength, tinted by the gradient; the higher the sun the less.
* **The averages.** The sky is sampled in 256 directions for the average colour (what baked sky light is
  multiplied with) and its brightness (what things that glow by themselves are multiplied with).
* **Lamps.** Colour times strength divided by 1000. Where they stand is baked into the meshes: the
  `PointLight` nodes are input of the baker and nothing the game draws.

Some environments switch on a *cheap fog* with five tints of its own between a near and a far
distance. Its gradient is read at the square root of the part of the way, and the sun neither tints
nor scales it. Twenty-two levels have it.

Which of the nodes are on can be up to a quest, an event or the hour. The files only say what a level
starts with, so places like Home can look different from a visit on a particular evening.

## From light to picture

The picture is metered as a weighted average of the logarithm of brightness, with bright parts and
the middle counting more, and held between 0.004 and 2.5. With `b` half of the level's
`bloomIntensity`:

    scene / average * (1 - b) * 0.25 * exposure
      + bloom * (b + bloomOverbright) * exposure * (2.2, 2.0, 1.8)

then the filmic curve of `effects.md`. The 0.25 matters: a photographer's 0.18 in its place made
every level more than a quarter darker than the game.

Bloom is a chain of seven halvings. Each step down doubles the mean of its four corners, takes off the
middle and raises the rest to the power 1.1, so there is no threshold: what is brighter than average
grows and what is darker fades. Each step up is added to the next larger picture by a share of its
own.

## The ground

Every ground material has a colour in the program. A level's `LevelMaterial` colour *tints* it: the two
are multiplied, and most levels leave theirs at white. Home's rock is a mid grey in its file and
comes out nearly black, with the constellations on the platform paler than the stone.

Clouds shade themselves by five samples towards the sun, times a density. `defaultCloudDensity` is
0.015 in the levels that state one. At 1 no moonlight comes through and Home's clouds are black.

## Kids and props

The game bakes light on surfaces only and works out a kid's from a small picture of the surroundings.
Ours comes from the baked light of the floors within a few metres (`level::light_field`): how much of
the sky, of the sun and of the lamps gets there, whether the sun does itself, and from where most of it
comes. The game's Avatar formula then makes the picture (`kid_look` in `common.wgsl`), through the
same haze, exposure and curve as the level. How open each part of a body is was set by comparing
pictures, since the files have one number where the game has three.

A kid is also twelve balls on their bones. They keep the sun from the ground behind them, softer
the further away, and some of the sky from the ground close by. The one in the chest is the heart:
a warm light of fixed strength, on the body and on the ground within two metres. By day it is hardly
seen; in caves it is most of the light there is. In Live the same balls stand around the heart the game
names for every kid.

## Flames and candles

`Flame` and `CandleObject` nodes have no mesh and no material. The program makes them: a candle is one
of eight meshes chosen by `meshType` (`kCandleMesh`), and each flame is one card that stands upright and
turns to the camera, 0.4 wide and 1 high for a flame of size 1. Flames light the surfaces around them as

    clamp((r² / d² - r² / R²) / (1 - r² / R²), 0, 1)

with `r` the distance of full light and `R` where it ends. Not found: the exact `r`, `R` and colour.
Ours are set by comparing pictures of the Vault of Knowledge. They follow the brightness of the
surroundings. The renderer takes the 32 flames nearest to the camera and fades the last ones in.

## Water

Three layers of one ripple map lean the surface, and the mirror image is looked up at 1000, 100, 10, 1
and 0.1 m along the mirrored ray, in the last picture. The open sea is a square of 10 km. A graphics
card blends the corners of a triangle that large in steps of several centimetres, which the mirror
shows as blocks on the water. The shader therefore meets the plane with each pixel's own ray.

Left out: the waves a kid makes, the swell within 40 m, and the glints of lamps.

## See-through things

They are drawn from far to near. Some levels have a see-through floor of 2 km around the origin;
by its middle it is nearer than anything behind the middle, and it then covers light beams that stand on
it. What is on the far side of such a floor goes before it and what is on the near side after it.

## Events

A `ScheduledEvent` has a name and up to three lists. `clump` is there while it runs, `onActive` is set
off when it begins and `onInactive` when it is over. Setting off a thing (a mesh, a candle, an `EnvNode`)
switches it on. Setting off a step does its work: `Enable` switches its objects on or off, `Delay` goes
on after a while, `IfEnabled` takes one of two ways by whether some things are there, `SetFlame` lights
and puts out, and `SetMeshShaderParam` on `alphaFade` fades meshes in and out. `data::game::events`
follows all of these to their end, ring shaped chains included. Many events do nothing but start
quests and timers; the app does not list them.

Not followed here: spirits and visitors, particles (`Emitter`), things that move (`TransformObject`),
water and flower beds that an event brings, and whatever waits for a player to come near or to have a
quest. Cut scenes and other timelines are followed when one is played in the Cut scenes panel, which
shows and hides meshes and lights areas as it goes; see `docs/timelines.md`.
