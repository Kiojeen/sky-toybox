# Sound: player, mixer and film sound

How to play and mix sound in the app. The engine is in `crates/audio` (no UI); the bridge from
the film model is `crates/toybox/src/core/audio.rs`.

## What a section gets

`cx.audio` is the app's only sound output and its decoded sounds:

```rust
cx.audio.player   // audio::Player, cheap to clone
cx.audio.pool     // Arc<audio::Pool>, decoded sounds, 256 MB
```

The app sets the volume from `cx.prefs.volume` every frame, so a volume control only changes the
preference. In tests the player never opens a device but keeps time as if it had.

## Film timeline, the short way

`core::audio::FilmSound` does the bookkeeping. Keep one in the Film section:

```rust
// Every frame. Decodes what is missing on a worker, and hands the player a new mix when a clip
// changed or a sound arrived.
self.sound.follow(&project.film, cx.audio, cx.lib.sounds.as_ref(), cx.jobs, cx.ctx);

let deck = &cx.audio.player.mix;
deck.play(from_secs, film_secs);   // call it again to jump while playing
deck.pause();
let t = deck.position();           // seconds: show the picture for this moment
if deck.is_playing() { cx.ctx.request_repaint(); }

// Drawing a clip:
if let Some(s) = self.sound.sound(&clip) {
    let from = clip.trim as f64 * s.peaks.sample_rate as f64;       // frames
    let span = s.peaks.summary(channel, a, b);                      // min, max, rms of frames a..b
} else if let Some(why) = self.sound.problem(&clip) { /* say so */ }
```

Export, on a worker:

```rust
let (mix, problems) = core::audio::load_film(&film, &pool, index.as_deref(), progress)?;
let mut reader = mix::Reader::new();
reader.read(&mix, first_frame, &mut block);            // [[f32; 2]], any size, at 48 kHz
// or all at once, interleaved, as the encoder wants it:
let samples = mix.render_secs(0.0, film_secs);
```

The preview and the export run the same code, so they sound the same (but for the volume control,
and for the last resampling when the device does not run at 48 kHz).

### Sounds coming from elsewhere

`core::SoundPick` is a sound with the part and effects chosen in Audio. It comes as
`Action::SoundToFilm(pick)` ("Add to film") and as the drag payload `Dragged::Sound(pick)`.
`pick.clip(id, start)` makes the `SoundClip`.

`SoundClip::effects` (new, optional) holds `FxSettings` as JSON. `start`, `trim` and `secs` count
what is heard *after* the effects: a sound at half speed lasts twice as long.

## Mixer: `audio::mix`

```rust
let mix = Mix::new([
    Clip { start: 1.5, trim: 0.2, secs: 4.0, gain: 0.8, fade_in: 0.5, fade_out: 1.0,
           looping: true, loop_points: sound.loop_points, ..Clip::new(sound.pcm.clone(), 0.0) },
]);
mix.secs();                              // when the last clip ends
mix.render(first_frame, &mut frames);    // any range
```

- Times are seconds, `f64`. A clip starts on the nearest output frame. Loop points are frames of
  the sound.
- A `Mix` never changes. Any range gives the same samples however it is cut into blocks.
- 48 kHz sounds pass untouched. Other rates go through a windowed sinc; the error on a sine is
  below -80 dB.
- Fades have equal power, as `SoundClip::gain_at` in `film` draws them.
- More than two channels are folded to stereo: centre and surrounds 3 dB down, no subwoofer.
- A limiter that looks 20 ms ahead keeps the sum under -0.1 dB. Mixes that stay below -3 dB are not
  touched.
- Effects are worked out before mixing with `mix::processed`, since an echo depends on what came
  before. With `looping`, one round is rendered that repeats without a seam. `Pool::load` does this
  when `Want::fx` is set.
- `mix::span_after(pcm, a, b, fx)` gives `(trim, secs)` for frames `a..b` of the original sound.

## Player: `audio::Player`

One output stream with two decks. Starting one pauses the other; each keeps its place.

| Call | |
| :-- | :-- |
| `player.mix.set(Arc<Mix>)` | New mix. While playing it takes over within 10 ms without a gap |
| `player.mix.play(from, to)` | Plays film seconds. The clock runs through silence up to `to` |
| `player.mix.pause()`, `position()`, `is_playing()` | `is_playing` is false after `to` |
| `player.sound.load(Some(pcm))` | One sound, stopped at its start. Forgets region and loop |
| `player.sound.play()`, `pause()`, `stop()`, `seek(frame)` | |
| `player.sound.set_fx(&fx)`, `set_bypass(bool)` | Live, without a click |
| `player.sound.set_region(frames)`, `set_loop(frames)` | |
| `player.sound.position()`, `is_playing()` | In frames of the sound |
| `player.status()` | The device's name, or why nothing can be heard |
| `player.take_peaks()`, `scope()` | Level and the last 4,096 samples, for meters |

### An instrument on top: `Live`

`player.set_live(Box<dyn Live>)` puts a source on top of both decks. It makes its own sound in the
callback, gets its notes by a channel of its own, and is told when each block will be heard. After
sending it something, call `player.wake()`. `player.hold(true)` keeps the device open with a short
buffer while somebody plays by hand: the first key then sounds as soon as the others. `music::Band`
is the app's one such source; it plays sheets and hands together.

With the stream held open the device is asked for blocks of 256 frames, 5 ms. Measured under PipeWire,
a block was then heard 13 to 16 ms after the callback through HDMI, and 220 ms after it through
Bluetooth headphones. `player.delay()` tells, and Music says so to the player when it is long.

### What to rely on

- The device opens when something first plays and closes after four quiet seconds. No call waits for
  it. Without a device everything runs on in silence and `status().problem` says why.
- Positions are what the ear hears: the device's delay is taken off, and they move smoothly between
  callbacks. While playing they never step back, short of a dropout of the device.
- The callback does not allocate, lock or free. Tests count allocations to keep it so.

## Sounds: `audio::Pool`

`pool.load(&Want, index, progress)` decodes on a worker and keeps the result; `pool.ready(&want)` is
quick enough for every frame. A `Want` is a source (a game sound by bank and name, or a file),
optional effects, and whether it loops. A `Sound` has `pcm`, `peaks` and `loop_points`.

Files of the user's own: WAV, Ogg Vorbis and MP3 (`files::EXTENSIONS`, `files::is_sound`). FLAC,
Opus and M4A are refused with a message that says what to do.

## The Audio section

`sections/audio/` uses `player.sound` and nothing of the mix. What others may want from it:

- `list::List` is the whole sound browser (search, filters, realm tree, arrow keys, drag to the
  film). `show` draws it into any `Ui` and returns an `Ask` when a sound is picked.
- `names::Names` turns sounds into titles and says which emotes, spirits and levels use them. It is
  built once on a worker; `Names::pick` makes a `SoundPick`.
- `wave::Wave` draws a sound with its ruler, selection and playhead.

Leaving the section lets the sound play to its end but not go round again; coming back restores the
loop. "Add to film" sends the selection with the current effects. A sound that had effects applied
is no longer the game's, so it is written to a WAV in the app's data folder (`sounds/`) and the film
refers to that file.

## The background lane

`player.bed` is a third source, for one track that goes round behind the others (the music of the
open level, `docs/level-music.md`). Unlike the single sound and the mix it is not one of the
decks: starting, pausing or seeking a deck neither cuts it nor is cut by it, and it is added under
the same volume and meter. It is `player/bed.rs`'s `Bed`: a track in frames of its own rate, read with
a cubic interpolation to the device's rate, its end blended into its start over two seconds, and a
gain that moves at the pace of the last order (a fade, or 0.4 s when it is ducked). A paused bed
keeps its place and does not count as sounding, so the output can close. Its position is told to
the control thread by one atomic. Like everything in the callback, it does not allocate: the old
track goes to the trash with the others.
