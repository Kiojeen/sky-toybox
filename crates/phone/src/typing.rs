//! What an ordinary text field of the system went through, as the app wants to be told.
//!
//! The keyboard types into a field nobody sees. Reading that field after each change, and not each
//! key, is what lets every language's keyboard work: some put a word together before they enter it,
//! and the Korean one takes the last letter back and enters another.

use super::Typed;

/// The field as it was last read.
#[derive(Default)]
pub struct Follow {
    held: String,
    draft: bool,
}

impl Follow {
    /// The field now has this text. `draft` is the part of it that is still being put together.
    pub fn read(&mut self, text: &str, draft: Option<&str>) -> Vec<Typed> {
        let draft = draft.filter(|d| !d.is_empty());
        // The draft is where the cursor is, and that is the end: nobody can move it in a field that
        // is not seen.
        let entered = draft.and_then(|d| text.strip_suffix(d)).unwrap_or(if draft.is_some() { &self.held } else { text }).to_owned();
        let same: usize = self.held.chars().zip(entered.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
        let gone = self.held[same..].chars().count();
        let mut out = Vec::new();
        if gone > 0 {
            out.push(Typed::Erase(gone));
        }
        if same < entered.len() {
            out.push(Typed::Text(entered[same..].to_owned()));
        } else if self.draft && draft.is_none() {
            // Given up, or taken back letter by letter.
            out.push(Typed::Draft(String::new()));
        }
        if let Some(d) = draft {
            out.push(Typed::Draft(d.to_owned()));
        }
        (self.held, self.draft) = (entered, draft.is_some());
        out
    }

    /// The field was emptied by the app.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Typed::*;

    #[test]
    fn letters_come_and_go() {
        let mut f = Follow::default();
        assert_eq!(f.read("k", None), [Text("k".into())]);
        assert_eq!(f.read("kids", None), [Text("ids".into())]);
        assert_eq!(f.read("kid", None), [Erase(1)]);
        assert_eq!(f.read("kid", None), []);
        assert_eq!(f.read("kit", None), [Erase(1), Text("t".into())]);
        f.clear();
        assert_eq!(f.read("a", None), [Text("a".into())]);
    }

    #[test]
    fn korean_letters_are_replaced() {
        let mut f = Follow::default();
        f.read("하", None);
        assert_eq!(f.read("한", None), [Erase(1), Text("한".into())]);
        // One sign for the eye, two characters for the app's fields, which take back one at a time.
        f.read("한👍🏽", None);
        assert_eq!(f.read("한", None), [Erase(2)]);
    }

    #[test]
    fn a_word_being_put_together_is_a_draft() {
        let mut f = Follow::default();
        f.read("a", None);
        assert_eq!(f.read("ani", Some("ni")), [Draft("ni".into())]);
        assert_eq!(f.read("ani hao", Some("ni hao")), [Draft("ni hao".into())]);
        assert_eq!(f.read("a你好", None), [Text("你好".into())]);
        assert_eq!(f.read("a你好x", Some("x")), [Draft("x".into())]);
        assert_eq!(f.read("a你好", None), [Draft(String::new())]);
    }
}
