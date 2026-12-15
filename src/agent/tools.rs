//! The tools on offer, with the shape of what each one takes.

use serde_json::{Value, json};

fn num(about: &str) -> Value {
    json!({"type": "number", "description": about})
}

fn text(about: &str) -> Value {
    json!({"type": "string", "description": about})
}

fn yes(about: &str) -> Value {
    json!({"type": "boolean", "description": about})
}

fn one_of(all: &[&str], about: &str) -> Value {
    json!({"type": "string", "enum": all, "description": about})
}

/// A thing by name or number.
fn named(about: &str) -> Value {
    json!({"type": ["string", "integer"], "description": format!("{about}, by name or number")})
}

fn place(about: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 3, "description": format!("{about}: [x, z] on the ground, or [x, y, z]")})
}

fn point(about: &str) -> Value {
    json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": format!("{about}: [x, y, z]")})
}

fn object(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
}

fn list_of(items: Value, about: &str) -> Value {
    json!({"type": "array", "items": items, "description": about})
}

fn pose(key: bool) -> Value {
    let mut p = json!({
        "eye": point("Where the camera is"),
        "target": point("What it looks at"),
        "frame": object(json!({
            "kids": list_of(named("A kid"), "Who to film; the first one's facing counts"),
            "size": one_of(&["close", "medium", "full", "wide", "far"], "How large; medium if left out"),
            "angle": num("Degrees round the kid: 0 its face, 90 its left side, 180 its back, -90 its right side"),
            "height": num("Units the camera is over what it looks at; 0 is at eye level"),
            "lift": num("Units to raise what it looks at, or lower it when below 0: about -6 for one that sits, -10 for one that lies"),
            "side": num("Where the kids are across the picture, -1 left to 1 right; -0.33 and 0.33 are the thirds"),
            "t": num("Moment of the shot to frame the kids at; the start for `from`, the end for `to`"),
        }), &["kids"]),
        "lens": num("Focal length in mm; 35 if left out"),
        "roll": num("Degrees the picture is tilted"),
        "f_stop": num("Blur before and behind the focus: 1.4 much, 4 little, 0 none"),
        "focus": num("Units to what is sharp; 0 is the target"),
        "ease": one_of(&["Smooth", "Even", "Ease in", "Ease out", "Hold"], "How the move to the next place runs"),
    });
    if key {
        p["t"] = num("Seconds into the shot");
    }
    object(p, if key { &["t"] } else { &[] })
}

fn camera() -> Value {
    object(
        json!({
            "from": pose(false),
            "to": pose(false),
            "move": one_of(&["Push in", "Pull out", "Orbit left", "Orbit right", "Crane up", "Crane down", "Truck left", "Truck right", "Pan across", "Tilt up", "Dolly zoom", "Rack focus"], "A ready move from `from`, instead of `to`"),
            "keys": list_of(pose(true), "Places over time, instead of `from`, `to` and `move`. What a key leaves out stays as in the one before"),
            "follow": named("A kid the camera travels along with"),
            "look_at": named("A kid it keeps turning to"),
            "shake": num("A hand's movement: 0 none, 0.2 gentle, 1 strong"),
        }),
        &[],
    )
}

fn light() -> Value {
    object(
        json!({
            "area": text("The light of one of the level's areas, as find lights lists them; `areas` for the game's own mix, `base` for the level's own"),
            "sun_height": num("Degrees over the horizon"),
            "sun_direction": num("Compass degrees of the sun"),
            "brightness": num("Stops, 0 as it is"),
            "haze": num("Times the fog there is"),
            "fog": yes("Show fog at all"),
        }),
        &[],
    )
}

fn wind() -> Value {
    object(
        json!({
            "kind": one_of(&["Calm", "Breeze", "Windy", "Storm", "none"], "How it blows"),
            "strength": num("0 to 3"),
            "towards": num("Degrees; 0 blows towards +Z, 90 towards +X"),
        }),
        &[],
    )
}

struct Tool {
    name: &'static str,
    title: &'static str,
    about: &'static str,
    takes: Value,
    /// Changes nothing.
    reads: bool,
}

fn all() -> Vec<Tool> {
    let t = |name, title, reads, about, takes| Tool { name, title, about, takes, reads };
    vec![
        t("guide", "Guide", true, "How to make a film here: units, directions, cameras, light, and a way of working. Read it once before anything else.", object(json!({}), &[])),
        t("find", "Find material", true,
            "Searches what the game has. levels, emotes, clips (single movements, as pack/name), clothes, props and sounds (as Bank/name) need no scene. spots (the game's own camera places), lights and things (buildings and objects, with where they stand) belong to a scene's level.",
            object(json!({
                "what": one_of(&["levels", "emotes", "clips", "clothes", "props", "sounds", "spots", "lights", "things"], "What to search"),
                "query": text("Words that all have to fit: part of a name, a slot such as Wing, a season, a realm, Music"),
                "scene": named("For spots, lights and things: the scene"),
                "near": place("For spots and things: nearest to here first"),
                "limit": json!({"type": "integer", "description": "Most to list; 40 if left out"}),
            }), &["what"])),
        t("set_film", "Film settings", false, "Names the film and sets its shape. With `new` it starts an empty film; save the old one first.",
            object(json!({
                "new": yes("Start an empty film"),
                "name": text("The film's name"),
                "aspect": one_of(&["16:9", "2.39:1", "1:1", "9:16", "4:3"], "Shape of the picture"),
                "fps": json!({"type": "integer", "description": "Frames a second; 30 if never set"}),
                "fade_in": num("Seconds to fade up from black at the start"),
                "fade_out": num("Seconds to fade down at the end"),
            }), &[])),
        t("film", "Read the film", true, "The whole film in words: scenes, kids, shots with their times, titles and sounds, with their numbers.", object(json!({}), &[])),
        t("set_scene", "Scene", false, "Makes a scene in one of Sky's levels or a studio backdrop, or changes one. Loading a level takes from a second to half a minute.",
            object(json!({
                "scene": named("The scene to change; leave out for a new one"),
                "name": text("Its name"),
                "level": text("A level by its id or title. It cannot be changed once something stands there"),
                "backdrop": text("A studio backdrop by id, for a scene without a level"),
                "style": text("Drawing style, such as Original or Watercolor"),
                "lighting": one_of(&["Map Matched", "Daylight Prairie", "Golden Sunset", "Starlight Vault", "Studio Neutral"], "Light on the kids; Map Matched takes the level's"),
                "light": light(),
                "wind": wind(),
                "events": list_of(json!({"type": "string"}), "Events of the game that are on in the level"),
            }), &[])),
        t("set_kid", "Kid", false, "Puts a kid into a scene, or changes one: clothes, colours, height, where it stands and what it does when a shot says nothing.",
            object(json!({
                "scene": named("The scene"),
                "kid": named("The kid to change; leave out for a new one"),
                "name": text("Its name. A new kid takes the looks of the last kid of this name in another scene"),
                "like": named("Dress like this kid"),
                "wear": list_of(json!({"type": "string"}), "Pieces from find clothes; each goes to its own slot. CharSkyKid_..._None takes a piece off where there is one"),
                "dye": json!({"type": "object", "additionalProperties": {"type": "array", "items": {"type": "string"}, "minItems": 1, "maxItems": 2}, "description": "Slot (Body, Wing, Hair, Hat, Mask, Face, Horn, Neck, Feet, Prop) to one or two colours, such as {\"Wing\": [\"#c02020\"]}"}),
                "height": num("-2 short to 2 tall"),
                "chibi": yes("The small, large-headed shape"),
                "at": place("Where it stands"),
                "facing": num("Degrees; 0 looks towards -Z, 90 towards -X"),
                "emote": text("What it does when a shot gives it nothing"),
            }), &["scene"])),
        t("set_prop", "Prop", false, "Places a piece of scenery or a closet prop in a scene, or changes one.",
            object(json!({
                "scene": named("The scene"),
                "prop": named("The prop to change; leave out for a new one"),
                "mesh": text("What it is, from find props"),
                "name": text("A name for it"),
                "at": place("Where it stands"),
                "turn": num("Degrees round its own axis"),
                "height": num("Units tall"),
                "tint": text("A colour to multiply with, such as #ffffff"),
            }), &["scene"])),
        t("look", "Look around", true, "A picture from inside a scene, without making a shot: eight views around a place, one from above, or through a camera as a shot would have it.",
            object(json!({
                "scene": named("The scene"),
                "around": place("Look all round from here"),
                "above": place("Look down on here"),
                "camera": camera(),
                "height": num("Units over the ground, for around (10) and above (250)"),
                "width": json!({"type": "integer", "description": "Pixels across each picture"}),
            }), &["scene"])),
        t("set_shot", "Shot", false, "Makes a shot, or changes one, and tells where each kid is in the picture.",
            object(json!({
                "shot": named("The shot to change; leave out for a new one"),
                "name": text("Its name: what happens in it"),
                "scene": named("Where it is filmed; a new shot needs one"),
                "position": json!({"type": "integer", "description": "Place in the film, from 1; a new shot goes last"}),
                "secs": num("How long it is"),
                "join": object(json!({"kind": one_of(&["cut", "crossfade", "black", "white"], "How it takes over from the shot before"), "secs": num("How long that takes; a crossfade makes the film shorter by this")}), &["kind"]),
                "camera": camera(),
                "kids": list_of(object(json!({
                    "kid": named("A kid of the scene"),
                    "hidden": yes("Not in this shot"),
                    "at": place("Where it stands in this shot"),
                    "facing": num("Degrees it faces, with `at` or where it stands in the scene"),
                    "path": list_of(object(json!({"t": num("Seconds into the shot"), "at": place("Where it is then"), "facing": num("Degrees; along the path if left out")}), &["t", "at"]), "Where it goes, instead of `at`"),
                    "walk": yes("Walk and run along the path; false to glide along it, for flying"),
                    "acts": list_of(object(json!({
                        "emote": text("From find emotes; or pack/name from find clips; or stand, walk, run, jump, flap, glide, dive"),
                        "start": num("Seconds into the shot"),
                        "secs": num("How long; to the shot's end if left out"),
                        "speed": num("1 is the game's pace"),
                        "loop": yes("Repeat (true), or hold the last pose (false)"),
                        "trim": num("Seconds of it to skip at its beginning"),
                    }), &["emote"]), "What it does"),
                }), &["kid"]), "What the kids do; those left out stand as in the scene"),
                "look": object(json!({
                    "style": text("Drawing style for this shot only"),
                    "lighting": text("As for a scene"),
                    "light": light(),
                    "wind": wind(),
                    "exposure": num("Stops, -2 to 2"),
                    "contrast": num("-1 to 1"),
                    "saturation": num("-1 grey to 1"),
                    "warmth": num("-1 cool to 1 warm"),
                    "vignette": num("Dark corners, 0 to 1"),
                    "grain": num("Film grain, 0 to 1"),
                }), &[]),
            }), &[])),
        t("set_title", "Title", false, "Puts words over the picture, or changes them.",
            object(json!({
                "title": json!({"type": "integer", "description": "The title to change; leave out for a new one"}),
                "text": text("The words"),
                "under": text("A smaller second line"),
                "start": num("Seconds into the film"),
                "secs": num("How long; 3 if left out"),
                "place": one_of(&["centre", "Lower third", "Caption", "Top"], "Where"),
                "size": num("Letter height as a share of the picture's shorter side; 0.085 is a title, 0.045 a caption"),
                "color": text("Such as #fff8ee"),
                "fade": num("Seconds to fade in, and out"),
            }), &[])),
        t("listen", "Listen", true, "How loud a sound is as it goes on, and where it suddenly swells, so that cuts can fall on the music.",
            object(json!({"game": text("A sound as Bank/name, from find sounds"), "file": text("Or a sound file's full path")}), &[])),
        t("set_sound", "Sound", false, "Adds music or a sound to the film, or changes one.",
            object(json!({
                "sound": json!({"type": "integer", "description": "The sound to change; leave out for a new one"}),
                "game": text("A sound as Bank/name, from find sounds"),
                "file": text("Or a sound file's full path"),
                "start": num("Seconds into the film"),
                "secs": num("How long; all of it if left out"),
                "trim": num("Seconds to skip at its beginning"),
                "volume": num("1 is as it is"),
                "fade_in": num("Seconds"),
                "fade_out": num("Seconds"),
                "loop": yes("Repeat it when it is shorter than `secs`"),
            }), &[])),
        t("remove", "Remove", false, "Takes something out of the film. Removing a scene takes its shots along.",
            object(json!({
                "what": one_of(&["scene", "kid", "prop", "shot", "title", "sound"], "What sort of thing"),
                "which": named("The thing; titles and sounds by number"),
                "scene": named("For a kid or a prop: its scene"),
            }), &["what", "which"])),
        t("undo", "Undo", false, "Takes back the last change to the film.", object(json!({}), &[])),
        t("preview", "Preview", true, "Pictures of the film as it will be, on one sheet: the whole film, one shot, or chosen moments.",
            object(json!({
                "shot": named("Only this shot"),
                "times": list_of(json!({"type": "number"}), "Moments in seconds, of the shot if one is given, else of the film"),
                "count": json!({"type": "integer", "description": "How many pictures, evenly spread, up to 24"}),
                "width": json!({"type": "integer", "description": "Pixels across each picture"}),
            }), &[])),
        t("save_film", "Save", false, "Saves the film as a project the person can open in Sky Toybox.",
            object(json!({"path": text("A full path, or a name in the app's projects folder; the film's name if left out"), "overwrite": yes("Replace a file that is there")}), &[])),
        t("open_film", "Open", false, "Opens a saved project in place of the film at hand.", object(json!({"path": text("Full path of a .skytoy file")}), &["path"])),
        t("export", "Export the video", false, "Starts writing the video, with sound. It goes on by itself; ask export_status. Meanwhile scenes and shots cannot be changed or looked at.",
            object(json!({
                "path": text("A full path, or a name in the app's export folder; the film's name if left out"),
                "overwrite": yes("Replace a file that is there"),
                "format": one_of(&["mp4", "h265", "webm", "prores", "gif"], "mp4 if left out; h265, webm and prores need ffmpeg"),
                "size": json!({"type": "integer", "description": "480, 720, 1080, 1440 or 2160; 1080 if left out"}),
                "quality": one_of(&["draft", "good", "best"], "good if left out"),
            }), &[])),
        t("export_status", "Export status", true, "How far the video is, or where it was saved.", object(json!({"wait": num("Seconds to wait for it to finish first, up to 50")}), &[])),
        t("export_stop", "Stop the export", false, "Stops writing the video and removes the unfinished file.", object(json!({}), &[])),
    ]
}

pub fn list() -> Vec<Value> {
    let one = |t: Tool| {
        json!({
            "name": t.name,
            "title": t.title,
            "description": t.about,
            "inputSchema": t.takes,
            "annotations": {"readOnlyHint": t.reads, "destructiveHint": matches!(t.name, "remove" | "save_film" | "export"), "openWorldHint": false},
        })
    };
    all().into_iter().map(one).collect()
}

pub fn is_known(name: &str) -> bool {
    all().iter().any(|t| t.name == name)
}
