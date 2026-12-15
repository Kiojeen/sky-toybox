# Shared spaces, memories and messages

How the game keeps them, what Sky Toybox does with that, and what is still a guess. Sources: one
install (its tables, levels and strings), the requests the community has written down
(TheSR007/That_Sky_Requests; facts only, its samples hold other people's accounts and none of them
are here), the game's official help pages. **No request has been sent to the live service while
this was built**; points that only the live game can settle are marked *unproven*.

Code: `crates/spaces` (items, places, limits, files; no window, no network), `crates/account`
(session and requests; no window), `src/sections/spaces` (the section), `src/stage/build.rs`
(placing things the way the game does on the shared stage).

## Items

`Resources/PlaceableDefs.json` lists what can be put down, 461 rows.

| Field | What it is |
| :-- | :-- |
| `name` | Short name, used by levels, for example in the list of things a shrine lends |
| `outfit_name` | The item's name in a layout |
| `mesh`, `scale`, `shader` | How it looks. Drawn at `scale` times the mesh, in level units, with the mesh's zero point at the item's position |
| `diffuse1Tex`, `diffuse2Tex` | The grain (stone, wood, or plain white) and the colours. The second is read at the mesh's fourth set of texture coordinates and multiplied with the first, as on objects of levels. 351 items have one |
| `volume` | Points it takes, 2 to 40 |
| `shared_space_default_count` | Copies allowed at first. 11 items have 0 and cannot be placed |
| `shared_space_placement_count` | Copies allowed after all upgrades |
| `shared_space_free_in_levels`, `_realms` | Where everyone may use it |
| `allow_scale` | Only the cube, cylinder and sphere of the building set may be stretched |
| `allow_roll` | May lean. Everything else turns about the vertical only |
| `force_floor`, `requires_water` | Stands on the ground only, in water only |
| `face_away` | 12 items (pianos, boats, floats, the snowman): turned away from whoever puts them down, all others towards them |
| `face_down` | 38 items whose underside goes against what they are put on: what hangs on walls, and the middle part of the snowman |
| `placement_rot_offset` | The turn an item starts with, in degrees. The ten rows with one are mostly paintings, which are modelled upright and laid on their back this way |
| `yOffset` | 14 for kites, 0.25 for one book, 0.03 for murals. What the game does with it is *unproven*; the app only mentions it |

**Which way things face.** At no turn, chairs, beds and drawers look towards -Z. Things for walls lie
on their back: their face is +Y and their top edge +Z. This was seen by drawing them from both
sides. The app therefore hangs a thing with +Y along the way out of the wall and +Z up. That the
game's own layouts turn them in exactly this way is *unproven*; a loaded layout is shown and kept
as it came.

The categories in the file are many and uneven, so the app sorts them onto shelves of its own
(`spaces::Shelf`).

## Places

Objects of class `SharedSpaceShrine` in `Objects.level.bin`, 25 of them, each in a level of its own:

- `sharedSpaceId`: the name the service knows the space by (`stage_id`).
- `totalVolume`: the points it holds.
- `isHome`: one of the two nests, in the levels behind Home and the Nesting Workshop.
- `enabled`: open as soon as the level loads. The others wait for an event or a quest.
- `space`: a `Marker` with position, turn and full size of the area. The nests have none: they take
  the whole level.
- lists of `PlaceableOption.defName`: what the shrine lends.

The app reads all of this from the install when it starts (`spaces::places::load`) and keeps the
result in its cache. Nothing is written into the code, so places added by an update appear by
themselves.

Nests can be raised to hold more points in the game. The tables do not say by how much, so the
user types the number their nest shows.

## Layouts: the game's form

```
{ "level_id": "<level>", "stage_id": "<sharedSpaceId>", "sequence": 1, "version": 0,
  "props": [ { "name": "<outfit_name>", "pos": "(x,y,z)", "ori": "(x,y,z,w)", "scale": "(1,1,1)",
               "type": "unlock", "userDataBool": false, "version": 0 } ] }
```

Vectors are text with up to three decimals and no spaces. `ori` is a quaternion. `userDataBool` is
one spare switch per item; what it does is not documented. The app keeps it, and fields it does not
know, and writes them back.

**Measured from.** For a shrine with an area, positions count from the middle of its marker, and
items sit on a grid of one sixth of a level unit that is laid out along the level's axes. This was
checked with the office level, where the marker's position plus the positions of a documented
layout give whole sixths. *Unproven*: whether a turned marker turns the positions with it, and what
the nests, which have no marker, are measured from (the level's zero point or the shrine). The app
therefore tries the candidates on a layout from the game and takes the one that puts most items
on the ground (`Place::fit`); if that does not tell, the user decides under Notes, and until then
posting is off.

Turns go in steps of 22.5 degrees in the app. The game's own step is *unproven*.

## Design files

What players trade with each other: `<name>.design.json`, UTF-8 JSON, at most 4 MB.

| Field | |
| :-- | :-- |
| `format`, `version` | `"toybox-design"`, `1` |
| `title`, `notes` | Text of the maker's |
| `level`, `space` | The level's folder name and the `sharedSpaceId` |
| `items[]` | `item` (name in the game), `at` (level units from the middle of the place, along the level's axes), `turn` (quaternion, left out for none), `stretch`, `name`, `group`, `locked`, `hidden` (left out when plain) |
| `memory` | `prompt`, `notes` and `steps[]`: `emote` (as the interface calls it), `clips` (animation pack and clip), `secs`, `say`, `at`, `yaw` (degrees) |
| `from` | For a memory: the level point its steps are measured from. Their `at` is in tenths of a level unit |
| `message` | `paper` (`Boat`, `Candle`, `Stone`, `Lantern`, `Crane`, `Gondola`, `Lotus`, `Rose`), `text`, `prompt`, `level` |

For a place, "the middle" is the middle of its area, or the shrine in a nest. Nothing in a file
says who made it. Readers check sizes, counts and numbers and refuse versions they do not know.

## Shared memories

19 objects of class `RecordingShrine`; `socialFeedPoolName` is the pool a memory goes into.
A recording holds, for each player in it, what they wear, what was said, and a list of states, each
beginning with a bit mask that says which values follow. The first position is absolute and the
later ones are steps from the one before. The time between two states and the meaning of several
fields are not known, and neither is the longest recording, so the app does not write recordings.
It plans them: steps with a spot, an emote, a length and words, played back on the stage, filmed
like any other scene, and copied as a cue sheet to act out at the shrine.

`Resources/SocialFeedPrompts.json` has the themes: 70 for memories and 28 for building.

## Messages

Boats, candles, stones, lanterns, cranes, gondolas, lotus flowers and roses carry text. The service
keeps what players leave behind in pools; the documented ones are `MessageBoat`, `RecordingCandle`,
`SharedSpaceCandle`, `SocialFeedComment` and `SocialFeedPenpal`. What the official help says: everything disappears after 14 days; one
message candle at each shrine and one boat in each area, a new one takes the place of the old; one
free spell of each kind a day, more for candles. The questions at message shrines are the strings
that begin with `meditation_shrine_`.

The longest text is in none of the files. The app shows the length and says that it does not know
the limit.

## Requests

Host `live.radiance.thatgamecompany.com`, HTTPS, POST with JSON. `account::Route` is the complete
list of what the app can ask for:

| Path | Body besides the account | Answer | Used for |
| :-- | :-- | :-- | :-- |
| `/service/stage/api/v1/get` | `level_id`, `stage_id` | a layout with `status: "OK"`, or `status: "no result"` | Check, Load, Compare |
| `/service/stage/api/v1/set` | a layout | `status: "OK"` | Post |
| `/service/social-feed/api/v1/get_user_feeds` | `pool_name` (level), `pool_type` `MessageBoat`, `batch_size`, `skip` | `feeds[]` with `message`, `extra_data.prompt_used` | Read your own boats |

The account is in the body (`user`, `user_id`, `session`) and in headers (`user-id`, `session`,
`x-user-id`, `x-session-token`). The game also sends a device number, a trace number, a level
header and its own program name. The app sends none of these: it says who it is
(`SkyToybox/<version> (unofficial)`) and invents nothing. *Unproven*: whether the service takes
such requests, what it answers to an ended session, and whether a space at a shrine changes for
others as soon as `set` is answered.

Left out on purpose:

| What | Why |
| :-- | :-- |
| Sending boats, candles and other messages | Uses up a spell or candles, and only a comment is documented |
| Posting a memory | The same, and the recording format is only partly known |
| Making a space where none is, with a spell | Uses up a spell. The app changes a space that exists |
| Closed shrines | The game opens them; the app does not go around that |
| The list of items an account owns | Not a creative request. The app learns from a loaded layout, and the user marks the rest. One read-only request would do this by itself |
| Currency, candles, hearts, quests, friends, anyone else's things | Never |

Around each post: compare first (a look is good for two minutes), show every change, keep a copy of
what was there in the app's data folder, send one request, read it back. At least two seconds
lie between requests, never two run at once, and 60 seconds pass between posts. Time-outs, a limit
on the size of answers, certificate checks, no redirects and no proxy are in `account::http`.

## User id and session

The session is what the game's service gives out when the game signs in, and works like a password
for a while. The app keeps both in memory only (`account::Secret`): they cannot be printed, are wiped
when dropped, and are cut out of any answer that is shown.

What the game leaves in the user's profile (looked at by file names and key names, never values):
`preferences.sav` in `AppData/Roaming/ThatGameCompany/com.tgc.sky.win`, on Linux inside the game's
Proton prefix, is a list of names and values with a zero byte after each. One name begins with
`user_id` and the value after it is the user id. No file there holds a session under a readable
name, so the app fills in the user id on request and the session has to be pasted. Where the macOS
version keeps its settings is not known, so both are pasted there.

An operating system keyring was considered and left out: the usual crate brings 129 others on Linux
and needs a running secret service, for a value that ends by itself after a while.
