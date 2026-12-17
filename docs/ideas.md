# Ideas worth building

Ranked by what they add for the work. "Evidence" is something measured in an install, not a guess.
Effort is for the app side: S is one module or panel, M is several, L is a project of its own. The
data side of everything marked "ready" exists in `data::world` with tests.

## Take

### 1. Spirits as a starting point (S, ready; done in Looks, see below)

A gallery of spirits; one click puts one on the stage dressed, with its proportions, and offers its
emote.

Evidence: all 182 spirits and 59 guides have outfits, and every piece that resolves (2,777 of 2,792
over all characters) is in `AssetCatalog`. Scale, height and seed come with them. 22 spirits name their
own skeleton: check those with kid clips before offering them.
Start with `World::spirits`, filter by `Role::Spirit` and `Role::Guide`. Never show `Role::Staff`.

### 2. Cameras the game's artists placed (S, ready)

In a level: a list of viewpoints to jump to. In a film: "use this shot" with its lens, drift and focus.

Evidence: 9,628 frames in the levels. The 67 map shrines, 333 spirit shots and 108 meditation spots
are composed and labelled; offer those first. The 9,072 cut-scene frames are unlabelled, so put them
behind "more", in level order. Lenses are 80, 50, 35, 22 and 16 mm: use the same five as film presets.

### 3. Creatures on the stage and in films (M, data ready)

Evidence: 64 creatures load. Skinned ones carry their own clips (`critterIdle`, `critterMove`); the
others move with the formulas in `vertex_motion`. Materials and sizes come from the levels.
Begin with a manta, a butterfly, a bird, a crab, a jellyfish and the nine-coloured deer: between them
they use every code path (skinned, vertex motion, see-through). A creature that follows a path, with
the beat tied to its speed, would carry a shot alone.

### 4. Sound that follows the animation (M, ready)

Place a clip on a film's timeline and its sounds come too, on the right frames.

Evidence: 5,530 of 5,532 sound events in the clips exist in the banks. Each has a frame, a volume and
distances. 116 of 118 emotes, every shared action and every call have at least one sound.
Take the events marked for the player or everyone, and skip those for others, or each is heard twice.

### 5. Browse by season (S, ready)

Season as a first-class filter with its pendant, name and colour, in outfits, props, emotes and spirits.

Evidence: 31 seasons and 81 dated events in order; 1,089 of 1,463 closet items belong to one. Replace
`kid::catalog::humanize_season` with `Strings::season_name`: its early entries are one season off (the
strings call `season_02` Gratitude, `season_05` Rhythm) and 29 to 32 have no names.

### 6. The game's tone curve in the film and level renderers (S)

Evidence: the film and the screen use the same curve, described in `effects.md`. It explains the
game's soft shoulder and clean blacks, and costs a dozen lines. Compare with a screenshot before
making it the default: exposure and shoulder are not in the data.

### 7. Glitter, gem and glass on clothes (M)

Evidence: `glitter_intensity`, `glitter_scale` and `glitter_size` are per item in `OutfitDefs`, and the
formulas are in `effects.md`. Glitter is the cheapest and the most visible in a close-up. Glass needs a
copy of the scene first; gems only the probe.

### 8. "What is this?" for outfit pieces (S, ready)

Show "Worn by Chill Sunbather, Season of Sanctuary" under a piece.

Evidence: only 51 closet items have a name in the files, but 568 have a name or a named wearer, and
1,089 a season. Search should match all three. Do not promise names for everything.

## Done since

Spirits in Looks dress a kid and, from the right-click menu, play the emote they teach; the star maps
are a tab of Looks (click a star to dress as its spirit); held props bring their take-out, hold, play
and put-away clips (Outfit panel); emotes can be sorted by the game's own groups and by level. What was
learnt is in [findings.md](findings.md).

## Take later

### 9. Star maps as backdrops (S, data ready)

50 figures of stars and links, drawn as points and lines. The friend layouts are abstract and work
behind a portrait; season maps can hang over a season-themed shot. `Constellation::normalised` fits
them to any frame. The season pictures (`ConstellationImageAP<nn>`) are softer and need no drawing.

### 10. Aura stickers (S)

Candle, heart and star auras are pure formulas on a quad. Good behind a kid, and as film accents.

### 11. Spirit look for a kid (M)

The "window onto the sky" shading from `effects.md`, for any outfit. Striking in films, and it uses
only the probe the renderer already has. Dissolving in and out comes nearly free.

### 12. Game names in 14 languages (S, ready)

`World::load_language` swaps every name. Worth it when the app's own text is translated, less before.

### 13. Sounds by place (S, ready)

"Sounds of the Forgotten Ark" in the sound browser. 4,140 of 4,212 uses in levels resolve.
The same list gives a film set in a level its music and ambience.

### 14. The game's own dyes (S)

73 dye combinations as HSV in `DyeColorDefs.json`. Offer them as swatches beside a free picker, so a
look can be copied back into the game.

## Leave

* **Fluffy clouds as the game does them**: sparse volumes, baked light and heavy tuning (L) for
  something our cloud pass approximates. Take the silver-edge and powder terms only.
* **Elders as characters**: cut-scene meshes with shot-length clips and star shells. Fun once, poor to
  direct.
* **Eels, bulls, moose and the ordinary deer**: the meshes are not in the install.
* **Quests, behaviour trees, social prompts**: game logic with nothing to show.
* **Rumble files**: five, for one console.
* **Photo quest definitions**: subjects only, no positions. The cameras in the levels are far better.
* **The speech model**: a copy of a public one; not ours to reuse.
* **Printing creatures**: possible through `print`, but wings are thin sheets that need thickening
  far past their look. Try the crab or whale first if someone asks.
