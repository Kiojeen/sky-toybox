//! Who the player is to the game's service.

use std::fmt;
use zeroize::{Zeroize, Zeroizing};

/// Text that must not be seen. It shows itself as dots and is wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    fn new(s: &str) -> Self {
        Self(Zeroizing::new(s.to_owned()))
    }

    /// For the request itself. Keep it out of anything that is shown, saved or logged.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("(hidden)")
    }
}

/// Empties a text field and wipes what it held.
pub fn wipe(text: &mut String) {
    text.zeroize();
}

/// A user id and a session that belongs to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub(crate) user: Secret,
    pub(crate) token: Secret,
}

/// What is wrong with pasted text. Never repeats the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pasted {
    NoUser,
    NoToken,
    OddUser,
    OddToken,
    Swapped,
}

impl fmt::Display for Pasted {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::NoUser => "Paste your user id.",
            Self::NoToken => "Paste your session.",
            Self::OddUser => "That is not a user id. It is 36 letters and digits in five groups with dashes between them.",
            Self::OddToken => "That is not a session. It is one long word of letters and digits.",
            Self::Swapped => "The two seem to be swapped: the user id is the one with dashes.",
        })
    }
}

/// Eight, four, four, four and twelve hexadecimal digits with dashes between.
pub fn is_user_id(s: &str) -> bool {
    let mut groups = s.split('-');
    [8, 4, 4, 4, 12].iter().all(|n| groups.next().is_some_and(|g| g.len() == *n && g.bytes().all(|b| b.is_ascii_hexdigit()))) && groups.next().is_none()
}

impl Session {
    /// From what the player pasted. Quotes and spaces around it, as from a copied file, are taken
    /// off.
    pub fn new(user: &str, token: &str) -> Result<Self, Pasted> {
        let tidy = |s: &str| s.trim().trim_matches(['"', '\'', ',']).trim().to_owned();
        let (user, token) = (Zeroizing::new(tidy(user)), Zeroizing::new(tidy(token)));
        if user.is_empty() {
            return Err(Pasted::NoUser);
        }
        if token.is_empty() {
            return Err(Pasted::NoToken);
        }
        if !is_user_id(&user) {
            return Err(if is_user_id(&token) { Pasted::Swapped } else { Pasted::OddUser });
        }
        // Goes into a header: nothing but plain characters may pass.
        let plain = token.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'=' | b'+' | b'/'));
        if !plain || !(16..=2048).contains(&token.len()) || is_user_id(&token) {
            return Err(Pasted::OddToken);
        }
        Ok(Self { user: Secret::new(&user), token: Secret::new(&token) })
    }

    /// The last four characters of the user id, to tell accounts apart.
    pub fn ending(&self) -> &str {
        let u = self.user.expose();
        &u[u.len().saturating_sub(4)..]
    }

    /// `text` with the session and the user id taken out, for replies shown to the player.
    pub(crate) fn scrub(&self, text: &str) -> String {
        text.replace(self.token.expose(), "(hidden)").replace(self.user.expose(), "(hidden)")
    }
}

#[cfg(test)]
pub(crate) const USER: &str = "00000000-1111-2222-3333-44444444abcd";
#[cfg(test)]
pub(crate) const TOKEN: &str = "invented0invented1invented2";

#[cfg(test)]
pub(crate) fn sample() -> Session {
    Session::new(USER, TOKEN).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_never_shows_itself() {
        let s = sample();
        let shown = format!("{s:?} {s:#?}");
        assert!(!shown.contains("invented") && !shown.contains("4444"), "{shown}");
        assert_eq!(s.ending(), "abcd");
        assert_eq!(s.scrub(&format!("user {USER} with {TOKEN} is gone")), "user (hidden) with (hidden) is gone");
    }

    #[test]
    fn pasted_text_is_checked() {
        assert!(Session::new(&format!("  \"{USER}\",\n"), &format!("'{TOKEN}' ")).is_ok());
        let fault = |u: &str, t: &str| Session::new(u, t).unwrap_err();
        assert_eq!(fault("", TOKEN), Pasted::NoUser);
        assert_eq!(fault(USER, " "), Pasted::NoToken);
        assert_eq!(fault(TOKEN, USER), Pasted::Swapped);
        assert_eq!(fault("somebody", TOKEN), Pasted::OddUser);
        assert_eq!(fault(USER, "short"), Pasted::OddToken);
        assert_eq!(fault(USER, "two words that are long enough"), Pasted::OddToken);
        assert_eq!(fault(USER, "line\r\nbreaks: are not allowed"), Pasted::OddToken);
        for p in [Pasted::NoUser, Pasted::NoToken, Pasted::OddUser, Pasted::OddToken, Pasted::Swapped] {
            assert!(p.to_string().ends_with('.'));
        }
    }
}
