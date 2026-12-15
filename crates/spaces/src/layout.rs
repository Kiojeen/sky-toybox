//! A layout as the game keeps it: a list of items with their places, in text form.
//!
//! The game writes vectors and turns as text, `"(x,y,z)"`, with three decimals. What this
//! reader does not know about an item is kept and written back unchanged.

use anyhow::{Context, Result, bail, ensure};
use glam::{Quat, Vec3};
use serde_json::{Map, Value, json};

/// Largest reply or file that is read, in bytes.
pub const MAX_BYTES: usize = 4 << 20;
/// Most items one layout may hold. The game's largest place takes 5000 points.
pub const MAX_ITEMS: usize = 5000;
const MAX_NAME: usize = 160;
/// Farthest a position may be from its origin, in level units.
const FARTHEST: f32 = 1.0e5;

/// One item of a layout, measured from the origin the game uses for the place.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub name: String,
    pub pos: Vec3,
    pub turn: Quat,
    pub stretch: Vec3,
    /// `unlock` in every layout seen so far.
    pub kind: String,
    /// The game's one spare switch per item; what it does differs by item.
    pub flag: bool,
    pub version: i64,
    /// Fields this app does not know.
    pub extra: Map<String, Value>,
}

impl Placed {
    pub fn new(name: impl Into<String>, pos: Vec3, turn: Quat) -> Self {
        Self { name: name.into(), pos, turn, stretch: Vec3::ONE, kind: "unlock".into(), flag: false, version: 0, extra: Map::new() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub level: String,
    pub stage: String,
    pub props: Vec<Placed>,
}

impl Layout {
    /// Reads the game's reply or a saved copy of one. Account fields in it are ignored.
    /// `None` when the game says there is nothing there.
    pub fn parse(text: &str) -> Result<Option<Self>> {
        ensure!(text.len() <= MAX_BYTES, "the layout is larger than {} MB", MAX_BYTES >> 20);
        let v: Value = serde_json::from_str(text).context("this is not a layout")?;
        let Some(o) = v.as_object() else { bail!("this is not a layout") };
        if !o.contains_key("props") {
            let status = o.get("status").and_then(Value::as_str).unwrap_or_default();
            ensure!(status.eq_ignore_ascii_case("no result"), "this is not a layout");
            return Ok(None);
        }
        let text = |k: &str| o.get(k).and_then(Value::as_str).unwrap_or_default().chars().take(MAX_NAME).collect::<String>();
        let props = match &o["props"] {
            Value::Array(a) => a.as_slice(),
            // An empty table, as some writers put it.
            Value::Object(m) if m.is_empty() => &[],
            Value::Null => &[],
            _ => bail!("the list of items is damaged"),
        };
        ensure!(props.len() <= MAX_ITEMS, "the layout has more than {MAX_ITEMS} items");
        let props = props.iter().enumerate().map(|(i, p)| placed(p).with_context(|| format!("item {}", i + 1))).collect::<Result<_>>()?;
        Ok(Some(Self { level: text("level_id"), stage: text("stage_id"), props }))
    }

    /// The items in the form the game takes. Who they belong to is not part of it.
    pub fn props_json(&self) -> Value {
        Value::Array(self.props.iter().map(to_json).collect())
    }

    /// The whole layout in the game's form, without any account in it.
    pub fn to_json(&self) -> Value {
        json!({ "level_id": self.level, "stage_id": self.stage, "props": self.props_json(), "sequence": 1, "version": 0 })
    }
}

fn placed(v: &Value) -> Result<Placed> {
    let o = v.as_object().context("is not an item")?;
    let text = |k: &str| o.get(k).and_then(Value::as_str);
    let name = text("name").context("has no name")?;
    ensure!(!name.is_empty() && name.len() <= MAX_NAME, "has no usable name");
    let pos = Vec3::from(numbers::<3>(text("pos").context("has no position")?)?);
    ensure!(pos.abs().max_element() <= FARTHEST, "is too far away");
    let turn = match text("ori") {
        Some(t) => whole(numbers::<4>(t)?),
        None => Quat::IDENTITY,
    };
    let stretch = match text("scale") {
        Some(t) => Vec3::from(numbers::<3>(t)?),
        None => Vec3::ONE,
    };
    ensure!(stretch.min_element() > 0.0 && stretch.max_element() <= 1000.0, "has no usable size");
    const KNOWN: [&str; 7] = ["name", "pos", "ori", "scale", "type", "userDataBool", "version"];
    Ok(Placed {
        name: name.to_owned(),
        pos,
        turn,
        stretch,
        kind: text("type").unwrap_or("unlock").chars().take(MAX_NAME).collect(),
        flag: o.get("userDataBool").and_then(Value::as_bool).unwrap_or(false),
        version: o.get("version").and_then(Value::as_i64).unwrap_or(0),
        extra: o.iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect(),
    })
}

fn to_json(p: &Placed) -> Value {
    let mut o = p.extra.clone();
    o.insert("name".into(), p.name.clone().into());
    o.insert("ori".into(), tuple(&p.turn.to_array()).into());
    o.insert("pos".into(), tuple(&p.pos.to_array()).into());
    o.insert("scale".into(), tuple(&p.stretch.to_array()).into());
    o.insert("type".into(), p.kind.clone().into());
    o.insert("userDataBool".into(), p.flag.into());
    o.insert("version".into(), p.version.into());
    Value::Object(o)
}

/// A turn of length one; no turn for numbers that are not one.
pub fn whole(v: [f32; 4]) -> Quat {
    let q = Quat::from_array(v);
    if q.length_squared() > 1e-8 && q.is_finite() { q.normalize() } else { Quat::IDENTITY }
}

/// `(1,0.5,-2.333)`.
pub fn tuple(v: &[f32]) -> String {
    let one = |v: &f32| {
        let n = (f64::from(*v) * 1000.0).round() / 1000.0;
        // Without the minus sign of a tiny negative number.
        if n == 0.0 { "0".to_owned() } else { n.to_string() }
    };
    format!("({})", v.iter().map(one).collect::<Vec<_>>().join(","))
}

fn numbers<const N: usize>(text: &str) -> Result<[f32; N]> {
    let inner = text.trim().strip_prefix('(').and_then(|t| t.strip_suffix(')')).with_context(|| format!("{N} numbers in brackets are missing"))?;
    let mut out = [0.0; N];
    let mut parts = inner.split(',');
    for v in &mut out {
        *v = parts.next().and_then(|p| p.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).with_context(|| format!("{N} numbers are missing"))?;
    }
    ensure!(parts.next().is_none(), "there are more than {N} numbers");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = r#"{"level_id":"Some_Level","stage_id":"some_stage","sequence":1,"status":"OK","user_id":"nobody","props":[
        {"name":"Item_Chair","ori":"(0,-0.383,0,0.924)","pos":"(1.835,-2.46,-4.121)","scale":"(1,1,1)","type":"unlock","userDataBool":true,"version":0,"later":[1,2]}]}"#;

    #[test]
    fn a_reply_comes_back_the_same() {
        let l = Layout::parse(REPLY).unwrap().unwrap();
        assert_eq!((l.level.as_str(), l.stage.as_str(), l.props.len()), ("Some_Level", "some_stage", 1));
        let out = l.to_json();
        assert_eq!(out["props"][0]["pos"], "(1.835,-2.46,-4.121)");
        assert_eq!(out["props"][0]["ori"], "(0,-0.383,0,0.924)");
        assert_eq!(out["props"][0]["later"], json!([1, 2]));
        assert_eq!(out["props"][0]["userDataBool"], true);
        assert!(!out.to_string().contains("nobody"), "the account is not part of a layout");
        assert_eq!(Layout::parse(&out.to_string()).unwrap().unwrap().to_json(), out);
    }

    #[test]
    fn nothing_there_is_not_an_error() {
        assert_eq!(Layout::parse(r#"{"status":"no result"}"#).unwrap(), None);
        assert!(Layout::parse(r#"{"level_id":"a","stage_id":"b","props":[]}"#).unwrap().unwrap().props.is_empty());
    }

    #[test]
    fn bad_layouts_are_refused() {
        let with = |item: &str| format!(r#"{{"props":[{item}]}}"#);
        for bad in [
            "", "[]", "{}", r#"{"status":"banned"}"#, r#"{"props":7}"#,
            &with("3"),
            &with(r#"{"pos":"(0,0,0)"}"#),
            &with(r#"{"name":"a","pos":"(0,0)"}"#),
            &with(r#"{"name":"a","pos":"(0,0,nan)"}"#),
            &with(r#"{"name":"a","pos":"(0,0,0,0)"}"#),
            &with(r#"{"name":"a","pos":"(0,0,9e9)"}"#),
            &with(r#"{"name":"a","pos":"(0,0,0)","scale":"(0,1,1)"}"#),
        ] {
            assert!(Layout::parse(bad).is_err(), "{bad}");
        }
        let many = format!(r#"{{"props":[{}]}}"#, vec![r#"{"name":"a","pos":"(0,0,0)"}"#; MAX_ITEMS + 1].join(","));
        assert!(Layout::parse(&many).is_err());
    }

    #[test]
    fn numbers_are_written_like_the_game_does() {
        assert_eq!(tuple(&[1.0, 0.1666667, -0.00001]), "(1,0.167,0)");
        // A turn of nothing is made whole instead of dividing by zero.
        let l = Layout::parse(r#"{"props":[{"name":"a","pos":"(0,0,0)","ori":"(0,0,0,0)"}]}"#).unwrap().unwrap();
        assert_eq!(l.props[0].turn, Quat::IDENTITY);
    }
}
