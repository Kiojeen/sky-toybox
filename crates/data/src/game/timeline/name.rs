//! A name a person can read, from the game's `debugName` of a timeline.

use crate::world::source::words;

/// Words that only say it is a timeline, or how the level's builders kept their files.
const NOISE: &[&str] = &["tl", "timeline", "timelines", "seq", "tmln"];

/// `AP28_SetupPostIntroState` gives "Setup post intro state (AP28)", `DawnCaveSpiritEntrance`
/// "Dawn cave spirit entrance". Season and event codes in capitals go to the end in brackets.
/// An empty id gives an empty name; the caller numbers those.
pub fn readable(id: &str) -> String {
    let mut codes = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for w in words(id).split(' ').filter(|w| !w.is_empty()) {
        let lower = w.to_lowercase();
        if NOISE.contains(&lower.as_str()) {
            continue;
        }
        if is_code(w) && kept.is_empty() {
            codes.push(w.to_uppercase());
        } else if kept.is_empty() {
            let mut c = lower.chars();
            kept.push(c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect());
        } else if w.len() > 1 && w.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            kept.push(w.to_owned());
        } else {
            kept.push(lower);
        }
    }
    let mut out = kept.join(" ");
    if out.is_empty() {
        return codes.join(" ");
    }
    if !codes.is_empty() {
        out = format!("{out} ({})", codes.join(" "));
    }
    out
}

/// `AP28`, `Ap22`, `S12`: a few letters and a number, a season's or an event's code.
fn is_code(w: &str) -> bool {
    let letters = w.chars().take_while(char::is_ascii_alphabetic).count();
    (1..=3).contains(&letters) && w.len() > letters && w[letters..].chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::readable;

    #[test]
    fn names_read_as_words() {
        assert_eq!(readable("AP28_SetupPostIntroState"), "Setup post intro state (AP28)");
        assert_eq!(readable("DawnCaveSpiritEntrance"), "Dawn cave spirit entrance");
        assert_eq!(readable("TL_gateLightup_02"), "Gate lightup 02");
        assert_eq!(readable("intro_TGC_logo"), "Intro TGC logo");
        assert_eq!(readable("AP05"), "AP05");
        assert_eq!(readable("Ap22_Intro_Beginning"), "Intro beginning (AP22)");
        assert_eq!(readable(""), "");
    }
}
