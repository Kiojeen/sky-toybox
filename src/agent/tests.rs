//! The server as its client sees it.

use super::*;
use glam::Vec3;
use serde_json::json;

fn director(name: &str) -> Option<Director> {
    let root = data::testing::game_root(name)?;
    let gpu = render::headless::gpu()?;
    Some(Director::new(&root, gpu, Prefs { game_path: Some(root.clone()), ..Prefs::default() }))
}

/// One request and its answer, as they go over the line.
fn ask(d: &mut Director, method: &str, params: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string();
    let answer = rpc::handle(d, line.as_bytes()).expect("a request is answered");
    assert_eq!(answer["id"], 7);
    answer
}

/// Calls a tool. `Err` holds what the model would be told.
fn tool(d: &mut Director, name: &str, args: Value) -> std::result::Result<(String, usize), String> {
    let answer = ask(d, "tools/call", json!({"name": name, "arguments": args}));
    let r = &answer["result"];
    let content = r["content"].as_array().unwrap_or_else(|| panic!("{answer}"));
    let text = content[0]["text"].as_str().unwrap().to_owned();
    if r["isError"] == true { Err(text) } else { Ok((text, content.len() - 1)) }
}

#[test]
fn every_tool_is_described() {
    let list = tools::list();
    assert!(list.len() >= 20);
    for t in &list {
        let name = t["name"].as_str().unwrap();
        assert!(tools::is_known(name));
        assert!(t["description"].as_str().is_some_and(|d| d.len() > 20), "{name}");
        assert_eq!(t["inputSchema"]["type"], "object", "{name}");
        // What is required has to be there.
        for r in t["inputSchema"]["required"].as_array().into_iter().flatten() {
            assert!(t["inputSchema"]["properties"].get(r.as_str().unwrap()).is_some(), "{name}: {r}");
        }
    }
}

#[test]
fn the_protocol_answers_and_never_stops() {
    let Some(mut d) = director("agent protocol") else { return };
    let hello = ask(&mut d, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert!(hello["result"]["capabilities"]["tools"].is_object());
    let newer = ask(&mut d, "initialize", json!({"protocolVersion": "2099-01-01"}));
    assert_eq!(newer["result"]["protocolVersion"], "2025-11-25");
    assert!(ask(&mut d, "ping", Value::Null)["result"].is_object());
    assert_eq!(ask(&mut d, "tools/list", Value::Null)["result"]["tools"].as_array().unwrap().len(), tools::list().len());
    assert_eq!(ask(&mut d, "resources/list", Value::Null)["error"]["code"], -32601);
    assert_eq!(ask(&mut d, "tools/call", json!({"name": "nothing"}))["error"]["code"], -32602);
    // Notifications and empty lines want no answer; rubbish gets an error.
    assert!(rpc::handle(&mut d, br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());
    assert!(rpc::handle(&mut d, b"  ").is_none());
    assert_eq!(rpc::handle(&mut d, b"{oh").unwrap()["error"]["code"], -32700);
    assert_eq!(rpc::handle(&mut d, b"[]").unwrap()["error"]["code"], -32600);
    assert_eq!(rpc::handle(&mut d, b"\xff\xfe").unwrap()["error"]["code"], -32700);
}

#[test]
fn a_film_from_first_scene_to_video() {
    let Some(mut d) = director("agent film") else { return };
    let d = &mut d;
    let dir = std::env::temp_dir().join(format!("toybox-agent-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(tool(d, "guide", json!({})).unwrap().0.contains("UNITS"));
    tool(d, "set_film", json!({"new": true, "name": "Two", "aspect": "16:9", "fps": 24, "fade_in": 0, "fade_out": 0})).unwrap();
    assert!(tool(d, "export", json!({})).unwrap_err().contains("no shots"));
    tool(d, "set_scene", json!({"name": "Dawn", "level": "Dawn"})).unwrap();
    let (_, pictures) = tool(d, "look", json!({"scene": "Dawn", "around": [0, 0], "width": 160})).unwrap();
    assert_eq!(pictures, 1);
    tool(d, "set_kid", json!({"scene": "Dawn", "name": "Small", "height": -2, "at": [0, 0]})).unwrap();
    tool(d, "set_kid", json!({"scene": "Dawn", "name": "Tall", "height": 2, "at": [9, 0]})).unwrap();

    // Both heads fit, though one kid is twice as tall as the other.
    let both = json!({"frame": {"kids": ["Small", "Tall"], "size": "full"}});
    let (told, _) = tool(d, "set_shot", json!({"name": "Both", "scene": "Dawn", "secs": 0.5, "camera": {"from": both}})).unwrap();
    assert!(!told.contains("out of frame"), "{told}");
    tool(d, "set_shot", json!({"name": "Walk", "scene": "Dawn", "secs": 0.5, "camera": {"from": both, "move": "Push in"},
        "join": {"kind": "black", "secs": 0.2}, "kids": [{"kid": "Small", "path": [{"t": 0, "at": [0, 0]}, {"t": 1, "at": [0, 5]}]}]})).unwrap();

    // A shot's number is its place, and what goes wrong changes nothing.
    let was = d.project.clone();
    for (name, args, why) in [
        ("set_shot", json!({"shot": 3, "secs": 1}), "Walk (2)"),
        ("set_shot", json!({"shot": 2, "kids": [{"kid": "Small", "acts": [{"emote": "wavee"}]}]}), "wavee"),
        ("set_kid", json!({"scene": "Dawn", "kid": "Small", "colour": "red"}), "colour"),
        ("set_kid", json!({"scene": "Dawn", "kid": "Small", "height": 9, "name": "Giant"}), "height"),
        ("remove", json!({"what": "shot", "which": "Run"}), "Run"),
        ("set_sound", json!({"game": "No/Such"}), "No/Such"),
    ] {
        let e = tool(d, name, args).unwrap_err();
        assert!(e.contains(why), "{name}: {e}");
        assert!(d.project == was, "{name} left something behind");
    }
    tool(d, "set_shot", json!({"shot": 2, "name": "Away"})).unwrap();
    tool(d, "undo", json!({})).unwrap();
    assert!(d.project == was);
    assert_eq!(tool(d, "preview", json!({"count": 2, "width": 200})).unwrap().1, 1);

    // Never into the game, and not over a file unasked.
    let game = d.lib.root.clone().unwrap();
    let there = game.join("made by a test").join("film");
    assert!(tool(d, "save_film", json!({"path": there})).unwrap_err().contains("never written"));
    assert!(!game.join("made by a test").exists());
    let saved = dir.join("two.skytoy");
    tool(d, "save_film", json!({"path": saved})).unwrap();
    assert!(tool(d, "save_film", json!({"path": saved})).unwrap_err().contains("already"));
    tool(d, "set_film", json!({"new": true})).unwrap();
    assert!(tool(d, "open_film", json!({"path": saved})).unwrap().0.contains("2 shots"));

    let video = dir.join("two.mp4");
    tool(d, "export", json!({"path": video, "size": 144, "quality": "draft"})).unwrap();
    assert!(tool(d, "set_film", json!({"fps": 12})).unwrap_err().contains("being written"));
    let mut told = String::new();
    for _ in 0..20 {
        told = tool(d, "export_status", json!({"wait": 20})).unwrap().0;
        if !d.is_writing() {
            break;
        }
    }
    assert!(told.starts_with("Saved"), "{told}");
    assert!(std::fs::metadata(&video).unwrap().len() > 1000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A level once kept the exposure of whatever was drawn when it came up, so the same moment was
/// twice as bright in one film as in another.
#[test]
fn a_moment_looks_the_same_whatever_was_drawn_before() {
    let Some(mut d) = director("agent exposure") else { return };
    let d = &mut d;
    for (level, eye, target) in [("Dawn", [40, 14, 0], [0, 12, 0]), ("Rain", [0, 12, 30], [0, 8, -10])] {
        tool(d, "set_scene", json!({"name": level, "level": level})).unwrap();
        tool(d, "set_shot", json!({"name": level, "scene": level, "secs": 2, "camera": {"from": {"eye": eye, "target": target}}})).unwrap();
    }
    let film = d.project.film.clone();
    let mut seen = |t: f32| {
        let was = std::mem::replace(&mut d.stage.render.level.meter_captures, true);
        let px = d.moment(&film, t, [160, 90]).unwrap().px;
        d.stage.render.level.meter_captures = was;
        px.chunks(4).map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])).sum::<f64>() / (160.0 * 90.0 * 765.0)
    };
    let first = [seen(1.0), seen(3.0)];
    let again = [seen(1.0), seen(3.0), seen(3.0), seen(1.0)];
    for (a, b) in [(first[0], again[0]), (first[1], again[1]), (first[1], again[2]), (first[0], again[3])] {
        assert!((a - b).abs() < 0.02, "{first:?} then {again:?}");
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("agent-tests").join(format!("{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_tune_is_written_read_back_and_kept() {
    let Some(mut d) = director("agent sheet") else { return };
    let d = &mut d;
    let dir = scratch("sheet");
    assert!(tool(d, "find", json!({"what": "instruments"})).unwrap().0.to_lowercase().contains("piano"));
    assert!(tool(d, "set_notes", json!({"text": "A1"})).is_err() || d.draft.sheet().count() == 1);
    tool(d, "set_sheet", json!({"new": true, "name": "Rise", "bpm": 90, "beats_per_bar": 4, "key": "D"})).unwrap();
    let (told, _) = tool(d, "set_notes", json!({"text": "A1 B1 C1:2 @2 A2+C2:2!70 . B3"})).unwrap();
    assert!(told.contains("A1"), "{told}");
    let notes = d.draft.sheet().count();
    assert_eq!(notes, 6);
    // What is read is what can be written back.
    let (read, _) = tool(d, "sheet", json!({})).unwrap();
    assert!(read.contains("Rise") && read.contains("90"), "{read}");
    tool(d, "set_notes", json!({"clear": true, "text": "A1 B1 C1:2 @2 A2+C2:2!70 . B3"})).unwrap();
    assert_eq!(d.draft.sheet().count(), notes);

    // Edits by place, and a request that goes wrong changes nothing.
    tool(d, "set_notes", json!({"add": [{"bar": 3, "beat": 2.5, "key": "A4", "len": 0.5}]})).unwrap();
    assert_eq!(d.draft.sheet().count(), notes + 1);
    let was = d.draft.sheet().clone();
    for (args, why) in [
        (json!({"text": "A1 Z9"}), "Z9"),
        (json!({"add": [{"bar": 1, "key": "A1"}], "text": "@0 A1"}), "bar"),
        (json!({"add": [{"bar": 1, "key": "A1", "loud": 101}]}), "loud"),
        (json!({"layer": "Nothing", "text": "A1"}), "Nothing"),
    ] {
        let e = tool(d, "set_notes", args).unwrap_err();
        assert!(e.to_lowercase().contains(&why.to_lowercase()), "{e}");
        assert!(*d.draft.sheet() == was, "{why} left something behind");
    }
    tool(d, "undo", json!({"what": "sheet"})).unwrap();
    assert_eq!(d.draft.sheet().count(), notes);
    assert!(tool(d, "set_sheet", json!({"bpm": 9})).is_err());
    assert!(tool(d, "set_sheet", json!({"key": "H"})).is_err());

    // Heard, and kept in files that are not the game's.
    let (heard, _) = tool(d, "listen", json!({"sheet": true})).unwrap();
    assert!(heard.contains("dB"), "{heard}");
    let game = d.lib.root.clone().unwrap();
    assert!(tool(d, "export_sheet", json!({"format": "midi", "path": game.join("made by a test.mid")})).unwrap_err().contains("never written"));
    assert!(!game.join("made by a test.mid").exists());
    let midi = dir.join("rise.mid");
    tool(d, "export_sheet", json!({"format": "midi", "path": midi})).unwrap();
    assert!(std::fs::metadata(&midi).unwrap().len() > 20);
    let wav = dir.join("rise.wav");
    tool(d, "export_sheet", json!({"format": "wav", "path": wav})).unwrap();
    assert!(std::fs::metadata(&wav).unwrap().len() > 1000);
    assert!(tool(d, "export_sheet", json!({"format": "midi", "path": midi})).unwrap_err().contains("already"));
    let own = dir.join("rise.json");
    tool(d, "save_sheet", json!({"path": own})).unwrap();
    tool(d, "set_sheet", json!({"new": true})).unwrap();
    let (opened, _) = tool(d, "open_sheet", json!({"path": own})).unwrap();
    assert!(opened.contains("Rise"), "{opened}");
    assert_eq!(d.draft.sheet().count(), notes);
    // A MIDI file comes back as a sheet too.
    tool(d, "set_sheet", json!({"new": true})).unwrap();
    tool(d, "open_sheet", json!({"path": midi})).unwrap();
    assert!(d.draft.sheet().count() > 0);

    // As a sound in a film.
    tool(d, "set_film", json!({"new": true, "name": "Scored"})).unwrap();
    let (told, _) = tool(d, "set_sound", json!({"sheet": true, "start": 0})).unwrap_or_else(|e| panic!("{e}"));
    assert!(!told.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_kid_is_dressed_suggested_and_pictured() {
    let Some(mut d) = director("agent outfit") else { return };
    let d = &mut d;
    tool(d, "set_scene", json!({"name": "Studio"})).unwrap();
    tool(d, "set_kid", json!({"name": "Mo", "starter": true, "cape": {"level": 7}})).unwrap();
    let kid = d.project.scenes[0].kids[0].clone();
    assert_eq!(kid.cape.level, 7);
    let (told, _) = tool(d, "set_kid", json!({"kid": "Mo", "dye": {"Wing": ["#3a7bc8"]}})).unwrap();
    assert!(told.contains("dye") || told.contains("#3a7bc8") || told.contains("3a7bc8"), "{told}");
    let e = tool(d, "set_kid", json!({"kid": "Mo", "cape": {"level": 99}})).unwrap_err();
    assert!(e.contains("levels"), "{e}");
    assert_eq!(d.project.scenes[0].kids[0].cape.level, 7);

    let (told, _) = tool(d, "suggest", json!({"kid": "Mo", "by": "looks", "seed": 4, "count": 3})).unwrap();
    let (again, _) = tool(d, "suggest", json!({"kid": "Mo", "by": "looks", "seed": 4, "count": 3})).unwrap();
    assert_eq!(told, again);
    let before = d.project.scenes[0].kids[0].outfit.clone();
    tool(d, "suggest", json!({"kid": "Mo", "by": "colour", "colour": "#3a7bc8"})).unwrap();
    tool(d, "suggest", json!({"kid": "Mo", "by": "dice", "seed": 3, "lock": ["Wing"]})).unwrap();
    assert!(tool(d, "suggest", json!({"kid": "Mo", "by": "colour", "colour": "blue"})).unwrap_err().contains("colour"));
    assert!(d.project.scenes[0].kids[0].outfit == before, "suggesting changed the kid");
    tool(d, "suggest", json!({"kid": "Mo", "by": "looks", "seed": 4, "wear": 1})).unwrap();
    tool(d, "undo", json!({})).unwrap();
    assert!(d.project.scenes[0].kids[0].outfit == before);
    tool(d, "set_kid", json!({"kid": "Mo", "take_off": ["Hat"]})).unwrap();

    let (told, pictures) = tool(d, "portrait", json!({"kids": ["Mo"], "angles": [0, 90, 180], "width": 160, "lighting": "Studio Neutral"})).unwrap();
    assert_eq!(pictures, 1);
    assert!(!told.is_empty());
    assert!(tool(d, "portrait", json!({"kids": ["Nobody"]})).is_err());
}

#[test]
fn a_figure_is_checked_and_a_texture_saved() {
    let Some(mut d) = director("agent print") else { return };
    let d = &mut d;
    tool(d, "set_scene", json!({"name": "Studio"})).unwrap();
    tool(d, "set_kid", json!({"name": "Mo", "starter": true})).unwrap();
    let (told, _) = tool(d, "print_check", json!({"kid": "Mo", "height_mm": 80})).unwrap();
    assert!(told.contains("mm"), "{told}");
    assert!(tool(d, "print_check", json!({"kid": "Mo", "height_mm": 5})).is_err());

    let (found, _) = tool(d, "find", json!({"what": "textures", "limit": 3})).unwrap();
    let first = found.lines().find_map(|l| l.split_whitespace().find(|w| w.starts_with("tex:"))).map(|w| w.trim_end_matches([':', ',']).to_owned());
    let dir = scratch("texture");
    let game = d.lib.root.clone().unwrap();
    if let Some(name) = first {
        let e = tool(d, "export_texture", json!({"texture": name, "folder": game})).unwrap_err();
        assert!(e.contains("never written"), "{name}: {e}");
        tool(d, "export_texture", json!({"texture": name, "folder": dir})).unwrap();
        assert!(std::fs::read_dir(&dir).unwrap().count() >= 1);
    }
    assert!(tool(d, "export_texture", json!({"texture": "tex:NoSuchThing", "folder": dir})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spirits_are_worn_and_instruments_bring_their_clips() {
    let Some(mut d) = director("agent spirits") else { return };
    let d = &mut d;
    tool(d, "set_scene", json!({"name": "Studio"})).unwrap();
    let (list, _) = tool(d, "find", json!({"what": "spirits", "limit": 400})).unwrap();
    let first = list.lines().next().and_then(|l| l.split(" (").next()).unwrap().to_owned();
    assert!(list.lines().count() > 50, "{list}");
    let (told, _) = tool(d, "set_kid", json!({"name": "Mo", "as_spirit": first, "wear": ["CharSkyKid_Prop_Harp"]})).unwrap();
    assert!(told.contains("Harp"), "{told}");
    assert!(tool(d, "set_kid", json!({"name": "Bo", "as_spirit": "Nobody At All"})).unwrap_err().contains("no spirit"));

    let (harp, _) = tool(d, "find", json!({"what": "clothes", "query": "Prop_Harp"})).unwrap();
    let take_out = harp.split("take out ").nth(1).and_then(|r| r.split([',', ')']).next()).unwrap().to_owned();
    assert!(take_out.contains('/'), "{harp}");
    tool(d, "set_kid", json!({"kid": "Mo", "emote": take_out})).unwrap();
}

#[test]
fn levels_tell_their_music() {
    let Some(mut d) = director("agent level music") else { return };
    let (text, _) = tool(&mut d, "find", json!({"what": "music", "query": "Prairie_Cave"})).unwrap();
    assert!(text.contains("Dayhub (theme, starts by itself;"), "{text}");
    assert!(text.contains("while the level is open in the app"), "{text}");
    // The sound named there is one that set_sound takes.
    let sound = text.split("starts by itself; ").nth(1).and_then(|s| s.split(',').next()).unwrap();
    assert!(sound.contains('/'), "{sound}");
    let (all, _) = tool(&mut d, "find", json!({"what": "music", "limit": 400})).unwrap();
    assert!(all.lines().filter(|l| l.contains("no music of its own")).count() <= 5, "{all}");
}

#[test]
fn a_room_is_furnished_by_name() {
    let Some(mut d) = director("agent-items") else { return };
    let (found, _) = tool(&mut d, "find", json!({ "what": "items", "query": "armchair" })).unwrap();
    let id = found.lines().next().unwrap().split(':').next().unwrap().to_owned();
    tool(&mut d, "set_scene", json!({ "name": "Room" })).unwrap();
    tool(&mut d, "set_prop", json!({ "scene": "Room", "mesh": id, "at": [3.0, 0.0, 0.0], "turn": 90.0 })).unwrap();
    let p = d.project.scenes.last().unwrap().props.last().unwrap().clone();
    assert_eq!(p.item.as_ref().unwrap().name, id);
    let front = crate::stage::build::turn_of(&p) * -Vec3::Z;
    assert!(front.distance(-Vec3::X) < 0.01, "{front}");
    assert!(tool(&mut d, "set_prop", json!({ "scene": "Room", "prop": 1, "height": 3.0 })).is_err());
}
