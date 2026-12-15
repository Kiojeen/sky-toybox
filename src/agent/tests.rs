//! The server as its client sees it.

use super::*;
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
