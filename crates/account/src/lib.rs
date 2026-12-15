//! The player's own session with the game's service, and the few requests this app makes with it:
//! reading and saving the layout of one of the player's spaces, and reading the player's own
//! messages. Nothing else can be asked for: the routes are a closed list ([`Route`]).
//!
//! The session is as good as a password. It lives in memory while the app runs, is wiped when it
//! is forgotten, and has no way into text: [`Secret`] cannot be printed or saved.

pub mod find;
pub mod http;
pub mod service;
pub mod session;

pub use service::{Fault, Note, Pool, Reply, Route, Service, Transport};
pub use session::{Secret, Session};
