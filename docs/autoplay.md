# Playing in the game

The Music section can play a sheet on the game's own instrument by pressing the keys for the user,
so that their character plays it. Only two things pass between the app and the system: synthetic key
presses, as a keyboard makes them, and pictures of the user's own screen, as a screenshot is. The
app never reads the game's memory, hooks it, or looks at its network traffic, and it does not try to
hide from anything. Automating input in an online game may be against its rules; the panel says so
and it is the user's responsibility. It is off until the user clicks Play in the game.

The code is `crates/input` (the system) and `crates/music/src/autoplay` (the rest). The panel is
`src/sections/music/game.rs` and `game_ui.rs`.

## From a sheet to key presses

`autoplay::schedule` turns the chosen layers into presses with a time in microseconds. Notes of
every chosen layer are merged: those that start together press their keys together (one call to the
system), two layers playing one key at once give one press, and a key is always let go before the
same key is struck again. A note of an instrument that holds (`Instrument::sustain`) keeps its key
down for its length, a little short; the others get a tap, 45 ms by default (20 to 150). The speed
divides every time, and a start tick drops the notes before it (the playhead, the beginning or the
start of the loop). All layers sent must have the same kind of pad, since the game shows one
instrument at a time.

Keys are named by where they lie on a US keyboard, which is how the game reads them (see
`instruments.md`): fifteen keys are Y to P, H to ; and N to /. For eight and four keys the game's
letters are not known; the same rows from the left are used and can be changed in the panel. Every
place has a Linux input code (which is also the first-set scan code Windows takes) and a macOS key
code, in `crates/input/src/key.rs`.

## The state machine

`autoplay::run::Runner` is told the time, and sends what is due. It knows nothing of threads or the
system, so its rules are tested with a fake clock, keys and screen.

* Count in (3, 5 or 10 seconds): nothing is sent, so the user can bring the game forward.
* Nothing is sent while the user has paused it, while a window of the app (or the small window) has
  the keyboard, or while the instrument is not seen. It then lets go of every key and keeps its
  place; the clock of the sheet stands still and the music goes on where it was.
* One look without the instrument stops it. Two looks in a row with it start it again. At the very
  start one look is enough. A look that fails (no picture) also stops it, with the reason.
* It ends at the last note, on Stop, on Escape while the app has the keyboard, when the Music section
  is left, and when the system refuses keys. A pause of more than 200 ms between calls (the computer
  slept) is counted as 200 ms, so the missed keys do not come all at once.

A worker thread keeps time with the monotonic clock: it sleeps until 1.5 ms before the next press and
yields until it is due. Presses were within a few hundredths of a millisecond of their time in the
test on a quiet machine.

## Seeing the instrument

`autoplay::detect` learns what the instrument looks like from the user, and knows nothing of the
game's pictures. In **Learn the instrument** the user shows the instrument, and after five seconds
the app takes a picture; then hides it, and five seconds later takes another. What changed between
them is the keys. Specks are dropped, nearby changed pixels are joined, shapes of the wrong size are
dropped, and what is left must be exactly as many shapes as the pad has keys, lying in rows and
columns. Each key is kept as its set of pixels with how much brighter or darker it was than the
pixels 3 to 7 px away. That is saved in the app's data folder (`autoplay/keys-15.json`, 8 and 4 for
the other pads), a few tens of kilobytes.

When looking, the app takes a picture of just the part with the keys. A key counts as there when its
pixels differ from the ring round them in the same direction by a third of what they did when
learnt (and at least 5 on a scale to 255), and 60% of its pixels stand out by a quarter. Two thirds
of the keys there is "shown"; a fifth or fewer is "not shown"; between is "partly covered", which
also stops it. The test is against the pixels right next to each key, so the scene behind may be
anything. In synthetic scenes (a thousand random ones without keys, hundreds with) a scene without
keys passed at most 2 of 15 keys and one with them at least 11.

Limits: the game window must be where it was and as large as it was when learning, or the keys are
not found and it stays paused (learn again). An instrument drawn very faintly over a bright scene
may be missed. Another picture with the same shapes in the same places would be taken for it. It has
only been tested on pictures made by the tests (`cargo test -p music autoplay`), never on the game.

## What each system gives

| | Key presses | Looking at the screen | Window above the game |
| :-- | :-- | :-- | :-- |
| Windows | `SendInput` with scan codes. A game that runs as administrator needs the app to as well | A GDI copy of the desktop: works for a window and borderless full screen, exclusive full screen may be black | Yes |
| macOS | Quartz events, after allowing the app under Privacy and Security, Accessibility | Quartz image of the main display, after allowing Screen Recording. Only the main display | Yes |
| Linux, X11 | XTEST | The root window | Yes, if the window manager keeps it |
| Linux, Wayland | XTEST through XWayland: the game must run there, as Steam's Proton does by default | `grim`, on desktops that allow it (Hyprland, Sway). Not GNOME or KDE | No: the compositor decides. Hyprland and Sway can pin a floating window by a rule |

Where something cannot work the panel says why in plain words and keeps what does. Without a way to
look at the screen the pause for a missing instrument is off and the user pauses by hand; without a
way to send keys it cannot start. On Windows and macOS the code was checked to compile for those
systems (`cargo check --target`) but was not run there.

## The small window

An optional window of the app with the state, the layers, the place, Pause and Stop. It is a
borderless, partly transparent window of its own, asked to stay on top, and can be dragged over a
corner of the game; it opens where it was last. Nothing is drawn into the game. Clicking it gives it
the keyboard, so the keys wait until the game is clicked again. The app window must stay open (not
minimised) while it is used, because the window belongs to it.

## Not verified

None of this has been tried against the real game. The key codes follow the usual tables and the
detector is only tested on made-up pictures; the first thing to check with the game is that
Learn the instrument finds all the keys and that Check now says the instrument is shown.
