# Why prints looked rough, and what the detail levels mean now

A report said printing "has low quality". This is what was measured, in a kid at 100 mm, with the
tools that are still in the repository, and what changed. Pictures made while looking at it show
the game's meshes, so they stay out of the repository; the tools below make them again.

## How to look

* `cargo run --profile quick -p print --example print_shots -- [items] [key=value …]` writes the
  kid's own mesh and the printed solid side by side (a small software renderer, flat shaded the way
  a slicer shows an STL) and prints triangle counts. `against=1` also measures how far simplifying
  moved the surface; `view=yaw,pitch,x,y,z,span` takes a close-up.
* `crates/print/tests/support/measure.rs` measures the distance between two meshes, and
  `tests/accuracy.rs` holds the checks that need no game.
* The app's own test shots (`TOYBOX_SHOT_DIR`, see `src/dev.rs`) show what the Print section draws.

## What was found

The game's kids are light: a plain kid is about 6,000 triangles, one with a big cape and hair
8,400, one with a hat, scarf and a held lantern 9,900. Before this change the print had 62,000,
202,000 and 502,000 triangles at Draft, Normal and Fine. So the count was never short, and
"more triangles" was not the way to a better print.

1. **The grid limits detail, not the triangle count.** The solid is traced on a grid whose cell is
   the height divided by 200, 400 or 680 (0.5, 0.25 and 0.147 mm at 100 mm). Cloth is thickened to
   1 mm, so at Normal a hem was four cells thick and a slit between two fringe strips two cells wide.
   The results: hems and sleeve edges came out frayed, the cape's fringe fused into one skirt, the
   mouth line and eye sockets were smeared and the eyes ragged, with a stray dark patch beside one
   eye (colour taken from the wrong layer). Draft showed lumps for eyes. At 680 cells the same
   places are clean, the strips separate again and the mouth line is sharp; at 1000 cells the gaps
   between strips are fully open. Above 1000 nothing visible changed in the face or the hem.
2. **The triangle budget was wasted, and simplifying was never limited by error.** Tracing gave
   134,000, 559,000 and 1.64 million triangles at the three levels; the old budgets cut them to
   45, 36 and 30 per cent and always ended exactly on the budget, whatever the shape. Measured
   against the traced surface on the 680 grid, 99 in 100 vertices stay within 0.002 mm at 500,000
   triangles and within 0.007 mm at 160,000: simplifying costs nothing visible, so the budget only
   decided file size. A cuboid needs a few hundred triangles at
   any budget; a ball several tens of thousands.
3. **The preview and the export are the same mesh.** The preview shades with smooth normals and the
   files carry none (STL cannot, 3MF has no standard place for them), so a viewer that shades flat
   shows slight facets the preview hides. The shapes and colours are identical.
4. **Not a cause**: the pose, the breeze toggle (on in the test shots; it only moves the cloth),
   colours (3MF keeps one colour per triangle exactly as shown) and the stand.

## What changed

* The detail levels now work on 400, 680 and 1000 cells (0.25, 0.147 and 0.1 mm at 100 mm).
  **Normal is the old Fine grid** and stays the default. Draft is the old Normal grid.
* Simplifying stops where the surface would move more than 0.05 of a cell (0.007 mm at Normal),
  and the old budgets became caps (150,000, 500,000 and 1,000,000). A plain kid now ends at about
  82,000, 162,000 and 259,000 triangles; the cape-and-hair kid 276,000 and the hat-and-lantern kid
  286,000 at Normal. Asking for a number of triangles (`PrintSettings::triangles`) still gives
  that number.
* The Figure panel says what the chosen detail means for the chosen height ("0.15 mm grid;
  anything thinner than about three cells blurs.") and, once the figure is made, how many
  triangles it has.
* A figure whose traced surface would need more than 9 million triangles is refused with a message
  that names the cause, instead of filling the memory.
* The wall check's "hardly anything" limit went from 0.2 to 0.5 per cent of the surface: a finer
  grid shows every cloth rim running out to a point, which is not a fault.

## Cost

Measured on the machine this was made on (two threads), peak memory in brackets:

| | Draft | Normal | Fine |
| :-- | :-- | :-- | :-- |
| Plain kid | 2.5 s | 7 s (350 MB) | 17 s (610 MB) |
| Cape and hair | | 9.5 s (420 MB) | 23 s (710 MB) |
| Hat, scarf, lantern | | 11 s (460 MB) | 27 s (890 MB) |

Before, Normal took about 3 s and Fine about 8 s. Every step still runs on a worker with progress
and cancel, and the stand, text, colours and cuts remain quick.

## Not solved

* Colour is one value per triangle. Where two colours meet, the edge follows the triangle edges,
  about 0.2 to 0.3 mm; a printer with several spools will show that as a slightly angular border.
* Thin sheets are thickened to the wall width on purpose; the game's fringe and hair strands finer
  than a few cells soften at any detail.
* Phong rounding of the source (`source.rs`) rounds the game's hard hair planes a little; the print
  is rounder than the viewport there.
* The odd dark patch near an eye at the old Normal grid disappeared with the finer grid, but the
  colour lookup (`Source::color_at`) still takes the nearest surface and can pick the wrong layer
  in a narrow gap.
