# The Blender export

Export a model, format Blender (.blend), writes a .glb of the scene and a Python script, and runs
Blender in the background to turn them into one .blend with everything inside it. Blender 5 or newer
gives the full result. Without Blender (or set `BLENDER` to its path) the script and the .glb are left
next to each other with directions; an older Blender gets plain materials and a note saying so.
The code is in `crates/exchange/src/export/blender.rs` and the Python beside it in `blender/`.

## What the file holds

* The meshes, skeletons and textures, the studio's stand, the camera with the app's field of view,
  and the sun lights.
* The look of each render style as node groups: one for the surfaces ("Toybox Style", with a group per
  style inside), one for the picture in the compositor ("Toybox Style Compositor", with a
  "<style> Picture" group per style), and for Van Gogh the ribbons of paint as geometry nodes.
  Everything runs on nodes and drivers, so the file works with auto-run scripts off.

## All styles, or only one

The dialog's *Render style* section has two choices, kept in the preferences (`blend_styles`).

| | All styles (the default) | Only the one in use |
| :-- | :-- | :-- |
| Node groups | every style's surface group and "<style> Picture" group | those of the scene's style only |
| Switching | the scene property `toybox_style`, with Blender's own lights as one more choice, and a small panel script in the Text editor | none: no property, no panel, no driver reads a style |
| Picture | the compositor picks one of the style groups | the one group is wired straight to the output |
| Van Gogh's strokes | built, shown while that style is chosen | built only when Van Gogh is the style kept |
| Shadows | the first sun casts them in Blender's own lights | no Blender lights mode, so none |

The scene's style is what the app shows when exporting. An id the app does not know cannot be kept
alone, so such a scene gets every style. The script reads the choice as `single_style` in its `SKY`
header; `STYLES` then holds just the one entry, and the rest of the script asks `SINGLE`, `CHOSEN`
and `STROKES` (`blender/nodes.py`) instead of the style index.

On a plain test scene (one textured quad, Noir) the file is about 1.0 MB with every style and about
160 KB with one; Blender takes 5.9 s to build the first and 0.9 s to build the second, and 2.4 s
against 1.5 s to open and draw one small picture from it. A real kid or level has more geometry and
textures that both kinds of file share, so the saving there is probably a smaller share (not measured).

## Tests

* `cargo test -p exchange styles_in_file` checks the script's header without Blender, and with
  Blender 5 builds a file of each kind, opens it with scripts off, lists its node groups, checks that
  the single file has one picture group, no property, no switch, no panel and no Blender Lights input
  and that Blender can still draw it.
* `cargo test --lib a_blend_made_for_one_style` (needs the game and a graphics device as well) draws a
  dressed kid from a one-style file and compares it with the app's picture. `check_blend.py` there
  copes with a file that has no style property.
