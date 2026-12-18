# How the game's effects work

Notes for writing our own WGSL. They describe inputs, terms and the constants that shape the look.
No shader text is copied here, and none may be copied into the repo.

Conventions: `N` normal, `V` unit vector to the camera, `L` to the light, `R` reflection of `V`,
`sat(x)` clamps to 0..1, `ss(a, b, x)` is smoothstep. Colours are linear. `lum` without weights is
Rec. 709.

## Final image

### Tone mapping

One curve serves the screen, screenshots and film; the film version only swaps red and blue for the
encoder. In order:

1. **Lens distortion**: the sample position is scaled about the centre by a factor looked up from r².
2. **Chromatic aberration**: red and blue are sampled to either side, shifted horizontally by
   `clamp(0.0003 / depth, 0.154, 1) * amount * 0.01`. Mixed in by brightness, so dark areas stay
   clean.
3. **Letterbox**: black where `|y - 0.5|` passes a limit.
4. **Vignette**: `s = max(1 + k r², 0)`, then `colour *= tint * max(s²(3 - 2s) - v, 0)`.
5. **Saturation**: mix with luminance.
6. **Curve**, per channel, with peak white `P`:
   `f = 2.4c² / ((2.35 / P)c² + 1.2c + 0.1) + black`. The result is a mix from `f` to the plain `c`
   by `w = sat(ss(0.1, 0.2, c) + 0.275) / P`, which keeps mid tones close to linear and deepens
   the shadows.
7. **Black level**: a smooth maximum (cubic, width 1.4 x black) so blacks never crush.
8. **Shoulder**: above `a = cutoff² P`, `a + (P - a)(1 - exp(-(c - a) / (P - a)))`.
9. Interface on top, optional colour-blind matrix, sRGB encoding, then dither of half a step in 255.

The default `black`, `cutoff` and exposure are set by the program and are not in the data files.
Tune them against screenshots of the same place; `P = 1`, `black = 0.002`, `cutoff = 0.8` is an untested
place to start.

### Scene colour and bloom

The scene is stored as `1 / (1 + c)`, which fits any brightness into 0..1; `1 / stored - 1` gives it
back. The composite adds bloom before tone mapping; `lighting.md` has the sums.

* Down: four taps at half weight minus the centre, red, green and blue spread by 0.3 %, clamped to
  1,000, then raised to 1.1 so the brightest parts win.
* Up: a tent of weights 4, 2, 2, 1, each size adding its own share to the next.

### Depth of field

Separable, two passes. With focus plane `F`, sharp zone `S` and depth `d`, blur is
`1 + ss(F, F+S, d) - ss(F-S, F, d)` split into near and far parts, each with its own strength.

* Radius in pixels: `round(sat(blur) * clamp(log2(height) - 6, 1, 6))`, so about 4 at 1080 lines.
* A tap counts by `min(its blur, our blur) * (1 - ss(0, radius + 1, |i|))`. Taking the smaller of the
  two keeps sharp things from bleeding into the blur.

`CameraKeyFrame` stores the same four numbers, so level cameras can drive it directly.

### Motion blur

1. Velocity from depth and the last frame's matrix, clamped to half a screen; moving meshes write
   their own.
2. Spread to neighbours by taking the nearest-depth velocity among the centre and four diagonals,
   then the smallest of eight in a half-size target.
3. Blur along the velocity times `min((1/30) / dt, strength)`, with `min(32, ceil(pixels / 2))` taps
   starting a quarter of the way back, weighted by alpha.

The `1/30` keeps the trail the same length at any frame rate. An offline render should average real
sub-frames instead and only use this for previews.

### Fog volumes

Additive. Front faces add and back faces subtract `intensity * min(scene depth, face depth) /
scene depth`, which leaves the length of the ray inside the volume. Fades with height. The cone version
multiplies by `(1 - r / R)³` and the square root of two scrolling noise samples: a light shaft.

## Lens and light flares

* **Ghosts**: a row of discs on the line through the light and the centre of the screen. Each is a
  parabola `1 - t²` with red, green and blue radii shifted by 0.25, 0.5 and 0.75, brightness
  `15 / (1 + 2 distance)`, and an edge that wobbles by `0.0175 cos 9θ` so it is not a perfect circle.
* **Star**: at least eight blades, as the product of two terms of the form
  `1 / (r²(sin(nθ) + 1.25) + small)`.
* **Sun dog**: a rainbow ring at radius 1 with a horizontal streak `1 + 0.05 / (x² + e)` and a
  vertical one `1 + 0.3 / (y² + e)`, squared and scaled by 0.1.

## Clothes and skin

### Base

Inputs: albedo, a mask texture (red and green choose the two dyes), and an attribute texture: red
roughness, green metal, blue emission.

* Reflectance at normal incidence `0.015 albedo + 0.035`.
* Diffuse `0.5 albedo * sat(1.25 N.L) * occlusion`.
* Skin scatters: light through thin parts is `exp2(-sqrt(2.5 thickness) / albedo)`, two thirds of the
  sun's strength, plus a blurry probe sample taken behind the surface.
* Surroundings come from one probe cube: blur level 4.5 for diffuse, `5 sqrt(roughness)` for
  reflections, stored as squared RGB over alpha.
* Rim light `20 (1 - |N.V|)^6`, very narrow and bright.
* The heart glows (1, 0.16, 0.01).

### Chameleon (`Cham`)

The cape that fills and empties. An edge value comes from the vertical coordinate (fourth UV value)
and noise. Two thresholds work on it:

* **Energy fill**: `ss(0, 0.07, 1.07 energy + edge)` switches the emission on from the bottom up.
* **Dissolve**: `d = ss(0, 0.1, 1.1 (1 - amount) + edge)`, with a bright seam `(1 - 2|d - 0.5|)²` at
  thousands of times the base brightness, so it blooms.

### Glass, translucent, blue tear

Glass bends the view ray with `refract(-V, N + 0.2 strength N', 0.8)`, projects it and samples the
scene behind, or the probe where there is nothing. Needs a copy of the scene before see-through
things. `Translucent` only fades by height. `BlueTear` is glass with a scrolling normal map that
wobbles, and a flow texture sampled three times with a colour split, raised to 2.5 and tinted
(0.3, 0.65, 1.4).

### Gem

Emission between 0.21 and 0.31 in the attribute texture marks a gem. The normal is snapped to one of
80 x 80 octahedral cells, which gives facets, then light refracts with ratio 0.413 and samples a
slightly blurred probe. 80 % of that over the base.

### Diamond

A small sprite pulled toward the camera, lit by point lights and the probe's average.

### Glitter

Used by every sparkly piece, with `glitter_intensity`, `glitter_scale` and `glitter_size` from
`OutfitDefs`.

1. Divide UV space into cells: `mix(10, 30, ss(200, 2000, screen height)) * 10 * scale` across.
2. Hash each cell into a random direction.
3. Spark = `max(|R.random|^50, 0.5 |R.L|^10)`, limited to a dot by the distance to the cell's edge.
4. Grow the dot with distance so it never drops below a pixel.
5. Multiply by the intensity and `(4 mask)²`.

The random directions are fixed to the cloth, so it twinkles only when the kid or camera moves.

### Starfield

Nearest random point per cell, `max(0, 1 - d)^(33.3 / size) * intensity * 2`.

### Nine colours

Two-tone edge light from blue (0.21, 0.25, 0.82) to orange (0.91, 0.51, 0.23) down the cloth,
`10 (1 - N.V)^5`, plus a ramp texture scrolled by `0.1 time + N.V`.

### Fur, feathers, hair

Shells or strands moved by wind noise at two scales. Colour brightens toward the tips:
`albedo * (1 + height * shadow)`, occlusion `mix(1 - 0.5 shadow, 1, height)`. Highlight is
Kajiya-Kay (`sin` of the angle between the half vector and the strand) with exponent 300, down to 100
when rough. The raven version cuts feathers with an alpha texture and tints the highlight from
(1.5, 0.5, 2.9) to (0.5, 2, 3) by angle.

### Aurora

`f = (1 - |N.V|)² * (1 - length along the ribbon) * texture alpha`. Colour is the texture times
`200 f² + 25 f + a` at 1 %, with the first quarter of the ribbon about thirty times stronger, plus
glitter on a 15-cell grid. Alpha `sat(f + a + spark)`. The absolute value makes both sides of the ribbon
look alike.

## Spirits

### Living spirit (`Spirit`, `SpiritBody`)

Sunlight plays no part. The body is a window onto the blurred surroundings:

1. Sample the probe at level 1 behind the body, with a slow wobble: three sines at 1.35, 2.48 and 1.79
   radians a second, 0.07 wide.
2. Noise at 15 x the view direction drifting by 0.2 a second, pushed to nearly black and white.
   Tint by `1 + (0.05, 0.1, 0.4) noise²`.
3. Stars on a fixed grid in view space, seen only where the noise is light.
4. Brightness `1 + 5 rim`, with `rim = (1 - N.V)^2.5`, up to 40 where a star or the mask says so.

The gold version swaps blue for gold. Appearing and leaving compare noise at 100 x the view direction
with a height gradient; pixels that lose are dropped, and the seam glows by `25 d²`.

### Memory (`SpiritBodyAlpha`)

A see-through shell: edge light to the fourth power, fading with height to the seventh, and brighter
near the point light it follows.

### Core and particles

The core is one sphere stretched toward up to four neighbours, which reads as a blob; brightness
`40 * rim^6`. Particles are round points of 0.13 m that fade in over the first tenth of their life and
out over the rest, and fade near surfaces within 0.5 m.

## Auras

All three are one quad each, additive, with no texture.

* **Candle**: `p = 1.1 uv + (0, 0.35)`, `h = 0.6y + 0.4`, `t = (|p|² - 0.81) / (0.88 h)` kept to
  0.01..1. Alpha `1 - 4 (t - 0.5)²`: a ring that widens upward. Each colour channel peaks at a
  slightly different `t`, which makes the rainbow. Fine rays every 1.2 degrees turn slowly.
* **Heart**: the same with `p = uv (1.3, 1.2) + (0, 0.35)` divided by `0.5 (|x| + y) + 0.5`.
* **Star**: the same with the radius modulated by a five-fold angle.

These would make good stickers and stage accents: cheap, sharp at any size, nothing to load.

## Constellations

Ordinary mesh shading plus self-light. The glow adapts to the average brightness of the picture so it
reads at noon and at night, pulses by `0.5 colour w ((1 + y) + sin(2π z t + x))`, and the alpha
depends on the angle: `|N.V|³` for soft bodies, its opposite for shells.

## Clouds (`CloudFluffy`)

Ray marching through a sparse distance field.

* Space is split into 16 m bins. Empty bins say how far to skip (0.8 of that distance is safe); full
  ones hold a small distance volume.
* The surface is `5 field - wind noise * amount`. Marching stops when the distance is below the width
  of a pixel at that range. The start is jittered.
* Five shadow taps toward the sun at 0.31, 0.62, 1.25, 2.5 and 5 m.
* Ambient light, occlusion and sun visibility come from baked volumes.
* A phase term whose width goes from 0.2 to 0.005 with visibility gives the silver edge.
* A 2 m sphere around the kid turns to thin fog, so you never lose them.

`CloudFluffyUndulate` adds slow height waves.

## Creatures without a skeleton

Implemented in `data::world::vertex_motion` as plain functions, so the app can use them on the
CPU, in WGSL, and when exporting. One phase per animal drives everything.

| | Idea |
| :-- | :-- |
| Butterfly | Wings turn as stiff plates by up to 1.2 rad; the body nods and bobs |
| Bird | Wing tips lag behind the roots; the middle of the back stays still |
| Manta | Root, middle and tip each lag; the body rolls and curls with the climb |
| Fish | A sideways wave runs along the body |
| Jellyfish | The bell opens and closes around its rim, tentacles sway later |
| Crab | `uv3` holds each leg's phase and weight; legs lift by `max(weight - 0.1, 0)`, the body rocks by 0.1 rad |
| Flock bird | A quad bent by `x² sin(phase)`, enlarged with distance up to 7.5 times |
| Eel | Positions baked in a texture at 30 frames a second, blended with a second clip near the player |

Far animals are drawn up to twice their size between 50 and 100 m, so they stay visible. In the game
the phase comes from the flight code; `VertexMotion::beat` holds rates we chose by eye.

## Portals in Home

Home's seven gates stand open, each an arch with a picture of its world in the opening. The level
has no mesh for the picture. A `Portal` object is a card (a flat rectangle) with a `portalType`: 1
to 7 are Dawn, Day, Rain, Sunset, Dusk, Night and Storm, and the picture is that tile of the
3 by 3 `Portal` texture sheet. Types 9, 10 and 12 are not in Home's arches (12 is the hidden gate
in Main Street) and are not drawn here. The object also has `textureBrightness`,
`hightlightIntensity` (Storm has none), `pulseIntensity`, `flipX`/`flipY`,
`addGroundReflection` (never set in Home) and a sound.

What was missing when the portals looked like small ragged blobs that did not fill their arches:

- The cards were drawn at the size the level gives them, which is the size of the picture and not of
  the opening, and they sat with their lower edge in the snow. They are now 1.4 times wider,
  1.25 times taller and lowered a little (`portal_fit`), so that the arch's stones cover the edges
  and the picture fills the opening to the lintel.
- The edge was the game's formula for portals that float in the open: an alpha that falls off with
  the square of the distance from the centre, which is a blob. In a gate it cuts the corners off.
  Cards now fade over a soft, ragged rim from a rounded rectangle instead.
- The picture was stretched over a card that is taller than wide; it is cropped to the card's
  proportions and ripples slowly.
- `textureBrightness` and `hightlightIntensity` were not read; they set the brightness and the
  strength of the shine at the rim.
- The game's portal shader (read from its SPIR-V, not copied) also bends the radius with the angle
  by three sines, adds a sparkle from a noise texture, and fades where it meets a surface. The
  card version has the sparkle and the ragged rim; the radius bend and the depth fade are only in
  the version for portals that float, which is the one the game's live view uses.

Not known: the real size of the card against its arch, and whether the game maps type 7 to the
Storm tile; the picture of the Storm gate is behind closed doors in a rock, so it is not seen
from outside either. Both the card size and the tile numbers are a fit to what is on screen.

## Others

* **Wireframe**: edges from barycentric coordinates, `ss(width, width + feather)`.
* **Dye hotwire**: multiplies the dye mask by 1,000 for a hard edge between two colours.
