//! The requests, one at a time and never close together.
//!
//! They follow what the community has written down about the game's service; `docs/spaces.md`
//! has the details. They have been tried against a stand-in, not against the live service.

use crate::session::Session;
use serde_json::{Value, json};
use spaces::{Layout, layout};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Everything this app can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The layout of a space.
    LoadSpace,
    /// Puts a layout in the place of the one that is there.
    SaveSpace,
    /// What a player left in a level.
    Feeds,
}

impl Route {
    pub fn path(self) -> &'static str {
        match self {
            Self::LoadSpace => "/service/stage/api/v1/get",
            Self::SaveSpace => "/service/stage/api/v1/set",
            Self::Feeds => "/service/social-feed/api/v1/get_user_feeds",
        }
    }
}

pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// Carries a request to the service and the answer back.
pub trait Transport: Send + Sync {
    fn post(&self, route: Route, session: &Session, body: &Value) -> Result<Reply, Fault>;
}

/// Why a request did not work, in words for the player. Holds nothing of the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    /// Could not be reached.
    Offline,
    Slow,
    /// The connection is not safe.
    Unsafe,
    /// The session is not, or no longer, valid.
    Session,
    /// Too many requests.
    Busy,
    Server(u16),
    /// The service said no, in its own words.
    Refused(String),
    /// An answer this app does not understand.
    Odd(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Offline => f.write_str("The game's service could not be reached. Check the internet connection."),
            Self::Slow => f.write_str("The game's service took too long to answer. Try again in a while."),
            Self::Unsafe => f.write_str("The connection to the game's service is not safe, so nothing was sent."),
            Self::Session => f.write_str("The game does not accept this session. It may have ended; paste a new one."),
            Self::Busy => f.write_str("The game's service asks to slow down. Wait a few minutes."),
            Self::Server(n) => write!(f, "The game's service had a problem (code {n}). It may have changed with an update."),
            Self::Refused(s) => write!(f, "The game's service said no: {s}"),
            Self::Odd(s) => write!(f, "The answer was not understood: {s}. The game may have changed with an update."),
        }
    }
}

impl std::error::Error for Fault {}

/// What the messages of a level are kept under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pool {
    Boat,
    Memory,
}

impl Pool {
    fn name(self) -> &'static str {
        match self {
            Self::Boat => "MessageBoat",
            Self::Memory => "RecordingCandle",
        }
    }
}

/// Something the player left in a level.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub prompt: String,
}

/// The time between two requests.
const GAP: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct Service {
    by: Arc<dyn Transport>,
    gap: Duration,
    /// When the last request ended. Held while one runs, so there is never a second.
    last: Arc<Mutex<Option<Instant>>>,
}

impl Service {
    /// The game's own service.
    pub fn live() -> Self {
        Self::with(Arc::new(crate::http::Https::live()), GAP)
    }

    pub fn with(by: Arc<dyn Transport>, gap: Duration) -> Self {
        Self { by, gap, last: Arc::default() }
    }

    /// Blocks until it is the request's turn and then until the answer is here: run it on a
    /// worker.
    fn ask(&self, route: Route, s: &Session, mut body: Value) -> Result<String, Fault> {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(left) = last.and_then(|t| self.gap.checked_sub(t.elapsed())) {
            std::thread::sleep(left);
        }
        if let Some(o) = body.as_object_mut() {
            o.insert("user".into(), s.user.expose().into());
            o.insert("user_id".into(), s.user.expose().into());
            o.insert("session".into(), s.token.expose().into());
        }
        let reply = self.by.post(route, s, &body);
        *last = Some(Instant::now());
        let Reply { status, body } = reply?;
        match status {
            200 => Ok(body),
            401 | 403 => Err(Fault::Session),
            429 => Err(Fault::Busy),
            n => Err(Fault::Server(n)),
        }
    }

    /// The player's own layout of a space. `None` when the game has none.
    pub fn load_space(&self, s: &Session, level: &str, stage: &str) -> Result<Option<Layout>, Fault> {
        let text = self.ask(Route::LoadSpace, s, json!({ "level_id": name(level)?, "stage_id": name(stage)? }))?;
        said_no(s, &text, &["OK", "no result"])?;
        let got = Layout::parse(&text).map_err(|e| Fault::Odd(s.scrub(&format!("{e:#}"))))?;
        let Some(l) = got else { return Ok(None) };
        if l.level != level || l.stage != stage {
            return Err(Fault::Odd("it is about another place".into()));
        }
        Ok(Some(l))
    }

    /// Puts `l` in the place of the layout the game has.
    pub fn save_space(&self, s: &Session, l: &Layout) -> Result<(), Fault> {
        name(&l.level)?;
        name(&l.stage)?;
        if l.props.len() > layout::MAX_ITEMS {
            return Err(Fault::Odd("the layout has too many items".into()));
        }
        let text = self.ask(Route::SaveSpace, s, l.to_json())?;
        said_no(s, &text, &["OK"])
    }

    /// What the player left in `level`, newest first as the service gives it.
    pub fn my_notes(&self, s: &Session, level: &str, pool: Pool) -> Result<Vec<Note>, Fault> {
        const MOST: usize = 20;
        let text = self.ask(Route::Feeds, s, json!({ "batch_size": MOST, "pool_name": name(level)?, "pool_type": pool.name(), "skip": 0 }))?;
        said_no(s, &text, &["OK", "success"])?;
        let v: Value = serde_json::from_str(&text).map_err(|_| Fault::Odd("it is not a list".into()))?;
        let list = v.get("feeds").and_then(Value::as_array).ok_or_else(|| Fault::Odd("it is not a list".into()))?;
        let cut = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or_default().chars().take(4000).collect::<String>();
        Ok(list
            .iter()
            // Somebody else's do not belong here, whatever the service sends.
            .filter(|f| f.get("user_id").and_then(Value::as_str).is_none_or(|u| u == s.user.expose()))
            .take(MOST)
            .map(|f| Note { text: cut(f.get("message")), prompt: cut(f.get("extra_data").and_then(|d| d.get("prompt_used"))) })
            .filter(|n| !n.text.is_empty())
            .collect())
    }
}

/// Names of levels and spaces go into a request only when they look like names.
fn name(s: &str) -> Result<&str, Fault> {
    let fine = !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    if fine { Ok(s) } else { Err(Fault::Odd("the place has no usable name".into())) }
}

/// The service answers "OK" also to say no; its words are in `status`, `result` or `error`.
fn said_no(s: &Session, text: &str, fine: &[&str]) -> Result<(), Fault> {
    let v: Value = serde_json::from_str(text).map_err(|_| Fault::Odd("it is not JSON".into()))?;
    let word = |k: &str| v.get(k).and_then(Value::as_str);
    if let Some(e) = word("error").or_else(|| word("error_message")) {
        return Err(no(s, e));
    }
    match word("status").or_else(|| word("result")) {
        Some(w) if !fine.iter().any(|f| f.eq_ignore_ascii_case(w)) => Err(no(s, w)),
        _ => Ok(()),
    }
}

fn no(s: &Session, words: &str) -> Fault {
    let words: String = s.scrub(words).chars().filter(|c| !c.is_control()).take(160).collect();
    if words.to_lowercase().contains("session") { Fault::Session } else { Fault::Refused(words) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{TOKEN, USER, sample};
    use spaces::Placed;

    /// Answers with what it is given and keeps what it was asked.
    #[derive(Default)]
    struct Fake {
        answers: Mutex<Vec<Result<Reply, Fault>>>,
        asked: Mutex<Vec<(Route, Value, Instant)>>,
    }

    impl Transport for Fake {
        fn post(&self, route: Route, _: &Session, body: &Value) -> Result<Reply, Fault> {
            self.asked.lock().unwrap().push((route, body.clone(), Instant::now()));
            self.answers.lock().unwrap().remove(0)
        }
    }

    fn fake(answers: &[(u16, &str)], gap: Duration) -> (Arc<Fake>, Service) {
        let f = Arc::new(Fake::default());
        *f.answers.lock().unwrap() = answers.iter().map(|(status, body)| Ok(Reply { status: *status, body: (*body).into() })).collect();
        (f.clone(), Service::with(f, gap))
    }

    #[test]
    fn a_space_is_read_and_saved() {
        let there = r#"{"level_id":"Some_Level","stage_id":"spot","status":"OK","props":[{"name":"Item_A","pos":"(1,2,3)","ori":"(0,0,0,1)"}]}"#;
        let (f, s) = fake(&[(200, there), (200, r#"{"status":"no result"}"#), (200, r#"{"status":"OK"}"#)], Duration::ZERO);
        let who = sample();
        let mut l = s.load_space(&who, "Some_Level", "spot").unwrap().unwrap();
        assert_eq!(l.props.len(), 1);
        assert_eq!(s.load_space(&who, "Some_Level", "spot").unwrap(), None);
        l.props.push(Placed::new("Item_B", glam(0.5), l.props[0].turn));
        s.save_space(&who, &l).unwrap();
        let asked = f.asked.lock().unwrap();
        assert_eq!(asked.iter().map(|a| a.0).collect::<Vec<_>>(), [Route::LoadSpace, Route::LoadSpace, Route::SaveSpace]);
        assert_eq!((&asked[0].1["user_id"], &asked[0].1["session"]), (&json!(USER), &json!(TOKEN)));
        assert_eq!(asked[2].1["props"].as_array().unwrap().len(), 2);
    }

    fn glam(v: f32) -> glam::Vec3 {
        glam::Vec3::splat(v)
    }

    #[test]
    fn refusals_are_told_apart_and_hide_the_session() {
        let who = sample();
        let ask = |status: u16, body: &str| fake(&[(status, body)], Duration::ZERO).1.load_space(&who, "L", "s").unwrap_err();
        assert_eq!(ask(401, ""), Fault::Session);
        assert_eq!(ask(403, "{}"), Fault::Session);
        assert_eq!(ask(429, ""), Fault::Busy);
        assert_eq!(ask(500, "oh"), Fault::Server(500));
        assert_eq!(ask(302, ""), Fault::Server(302));
        assert_eq!(ask(200, r#"{"result":"invalid session"}"#), Fault::Session);
        assert_eq!(ask(200, r#"{"status":"banned"}"#), Fault::Refused("banned".into()));
        assert!(matches!(ask(200, "<html>"), Fault::Odd(_)));
        assert!(matches!(ask(200, r#"{"level_id":"Other","stage_id":"s","props":[]}"#), Fault::Odd(_)));
        let told = ask(200, &format!(r#"{{"error":"{USER} with {TOKEN} may not"}}"#)).to_string();
        assert!(told.contains("(hidden) with (hidden) may not"), "{told}");
    }

    #[test]
    fn requests_keep_their_distance() {
        let gap = Duration::from_millis(80);
        let (f, s) = fake(&[(200, r#"{"feeds":[]}"#), (200, r#"{"feeds":[]}"#), (200, r#"{"feeds":[]}"#)], gap);
        let who = sample();
        std::thread::scope(|t| {
            for _ in 0..3 {
                t.spawn(|| s.my_notes(&who, "L", Pool::Boat).unwrap());
            }
        });
        let asked = f.asked.lock().unwrap();
        assert!(asked.windows(2).all(|w| w[1].2 - w[0].2 >= gap));
    }

    #[test]
    fn only_the_players_own_messages_are_kept() {
        let body = format!(
            r#"{{"result":"ok","feeds":[{{"user_id":"{USER}","message":"Hello","extra_data":{{"prompt_used":""}}}},{{"user_id":"99999999-1111-2222-3333-444444444444","message":"Not mine"}},{{"message":""}}]}}"#
        );
        let (f, s) = fake(&[(200, &body)], Duration::ZERO);
        assert_eq!(s.my_notes(&sample(), "Some_Level", Pool::Boat).unwrap(), [Note { text: "Hello".into(), prompt: String::new() }]);
        assert_eq!(f.asked.lock().unwrap()[0].1["pool_type"], "MessageBoat");
    }

    #[test]
    fn odd_names_are_not_sent() {
        let (f, s) = fake(&[], Duration::ZERO);
        for bad in ["", "a/b", "a b", &"x".repeat(81)] {
            assert!(s.load_space(&sample(), bad, "s").is_err());
            assert!(s.save_space(&sample(), &Layout { level: "L".into(), stage: bad.into(), props: Vec::new() }).is_err());
        }
        assert!(f.asked.lock().unwrap().is_empty());
    }
}
