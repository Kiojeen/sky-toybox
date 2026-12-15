//! A score as MusicXML 4.0, which MuseScore and other notation programs open.

use std::fmt::Write;

use super::pitch::Clef;
use super::{Base, Event, Kind, Part, Score, Staff};
use crate::sheet::BEAT;

/// Text of an element or attribute. Characters that XML cannot hold are left out.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

fn kind(base: Base) -> &'static str {
    match base {
        Base::Whole => "whole",
        Base::Half => "half",
        Base::Quarter => "quarter",
        Base::Eighth => "eighth",
        Base::Sixteenth => "16th",
        Base::ThirtySecond => "32nd",
    }
}

const STEPS: [char; 7] = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];

pub fn write(score: &Score) -> String {
    let mut x = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">\n<score-partwise version=\"4.0\">\n",
    );
    let _ = writeln!(x, "<work><work-title>{}</work-title></work>", escape(&score.title));
    x.push_str("<identification>");
    if !score.credits.is_empty() {
        let _ = write!(x, "<creator type=\"composer\">{}</creator>", escape(&score.credits));
    }
    x.push_str("<encoding><software>Sky Toybox</software></encoding></identification>\n<part-list>\n");
    let mut channel = 0;
    for (n, p) in score.parts.iter().enumerate() {
        let id = format!("P{}", n + 1);
        let name = escape(&p.name);
        // Channel 10 is the drums'.
        let at = if p.percussion {
            10
        } else {
            channel += 1;
            (channel - 1) % 15 + 1 + u8::from((channel - 1) % 15 >= 9)
        };
        let _ = writeln!(x, "<score-part id=\"{id}\"><part-name>{name}</part-name><score-instrument id=\"{id}-I1\"><instrument-name>{name}</instrument-name></score-instrument><midi-instrument id=\"{id}-I1\"><midi-channel>{at}</midi-channel><midi-program>{}</midi-program></midi-instrument></score-part>", u16::from(p.program) + 1);
    }
    x.push_str("</part-list>\n");
    for (n, p) in score.parts.iter().enumerate() {
        part(&mut x, score, p, n);
    }
    x.push_str("</score-partwise>\n");
    x
}

fn part(x: &mut String, score: &Score, p: &Part, n: usize) {
    let bar = BEAT * u32::from(score.beats);
    let _ = writeln!(x, "<part id=\"P{}\">", n + 1);
    for m in 0..score.bars {
        let _ = writeln!(x, "<measure number=\"{}\">", m + 1);
        if m == 0 {
            let _ = write!(x, "<attributes><divisions>{BEAT}</divisions>");
            if !p.percussion {
                let _ = write!(x, "<key><fifths>{}</fifths></key>", score.fifths);
            }
            let _ = write!(x, "<time><beats>{}</beats><beat-type>4</beat-type></time>", score.beats);
            if p.staves.len() > 1 {
                let _ = write!(x, "<staves>{}</staves>", p.staves.len());
            }
            for (s, staff) in p.staves.iter().enumerate() {
                clef(x, staff, s + 1);
            }
            x.push_str("</attributes>\n");
            if n == 0 {
                let bpm = (f64::from(score.bpm) * 100.0).round() / 100.0;
                let _ = writeln!(x, "<direction placement=\"above\"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{bpm}</per-minute></metronome></direction-type><sound tempo=\"{bpm}\"/></direction>");
            }
        }
        let mut written = false;
        for (s, staff) in p.staves.iter().enumerate() {
            let Some(measure) = staff.measures.get(m) else { continue };
            for (v, events) in measure.voices.iter().enumerate() {
                if written {
                    let _ = writeln!(x, "<backup><duration>{bar}</duration></backup>");
                }
                written = true;
                // Voices of the second staff are numbered from 5, as notation programs do.
                let voice = s * 4 + v + 1;
                let two = measure.voices.len() > 1;
                for i in 0..events.len() {
                    note(x, events, i, &Where { voice, staff: (p.staves.len() > 1).then_some(s + 1), bar, stem: two.then_some(v == 0), percussion: p.percussion });
                }
            }
        }
        if m + 1 == score.bars {
            x.push_str("<barline location=\"right\"><bar-style>light-heavy</bar-style></barline>\n");
        }
        x.push_str("</measure>\n");
    }
    x.push_str("</part>\n");
}

fn clef(x: &mut String, staff: &Staff, number: usize) {
    let (sign, line) = match staff.clef {
        Clef::Percussion => ("percussion", 2),
        c if c.is_bass() => ("F", 4),
        _ => ("G", 2),
    };
    let _ = write!(x, "<clef number=\"{number}\"><sign>{sign}</sign><line>{line}</line>");
    if staff.clef.octave() != 0 {
        let _ = write!(x, "<clef-octave-change>{}</clef-octave-change>", staff.clef.octave());
    }
    x.push_str("</clef>");
}

struct Where {
    voice: usize,
    staff: Option<usize>,
    bar: u32,
    /// Stems are set where two voices share a staff.
    stem: Option<bool>,
    percussion: bool,
}

fn note(x: &mut String, events: &[Event], i: usize, at: &Where) {
    let e = &events[i];
    let staff = at.staff.map_or(String::new(), |s| format!("<staff>{s}</staff>"));
    let voice = at.voice;
    let mut shape = format!("<type>{}</type>", kind(e.value.base));
    shape.push_str(&"<dot/>".repeat(e.value.dots.into()));
    if e.value.triplet {
        shape.push_str("<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>");
    }
    // Triplets are bracketed by the beat.
    let near = |o: Option<&Event>| o.is_some_and(|o| o.value.triplet && o.start / BEAT == e.start / BEAT);
    let mut tuplet = String::new();
    if e.value.triplet {
        let (first, last) = (!near(i.checked_sub(1).and_then(|i| events.get(i))), !near(events.get(i + 1)));
        if first {
            tuplet.push_str("<tuplet type=\"start\"/>");
        }
        if last {
            tuplet.push_str("<tuplet type=\"stop\"/>");
        }
    }
    let heads = match &e.kind {
        Kind::Space => {
            let _ = writeln!(x, "<forward><duration>{}</duration><voice>{voice}</voice>{staff}</forward>", e.len);
            return;
        }
        Kind::BarRest => {
            let _ = writeln!(x, "<note><rest measure=\"yes\"/><duration>{}</duration><voice>{voice}</voice>{staff}</note>", at.bar);
            return;
        }
        Kind::Rest => {
            let notations = if tuplet.is_empty() { String::new() } else { format!("<notations>{tuplet}</notations>") };
            let _ = writeln!(x, "<note><rest/><duration>{}</duration><voice>{voice}</voice>{shape}{staff}{notations}</note>", e.len);
            return;
        }
        Kind::Notes(h) => h,
    };
    for (n, head) in heads.iter().enumerate() {
        x.push_str("<note>");
        if n > 0 {
            x.push_str("<chord/>");
        }
        if at.percussion {
            // Where it stands, told as a treble staff would name the line.
            let d = 4 * 7 + 6 + i32::from(head.pos);
            let _ = write!(x, "<unpitched><display-step>{}</display-step><display-octave>{}</display-octave></unpitched>", STEPS[d.rem_euclid(7) as usize], d.div_euclid(7));
        } else {
            let p = head.pitch;
            let _ = write!(x, "<pitch><step>{}</step>", p.letter());
            if p.alter != 0 {
                let _ = write!(x, "<alter>{}</alter>", p.alter);
            }
            let _ = write!(x, "<octave>{}</octave></pitch>", p.octave);
        }
        let _ = write!(x, "<duration>{}</duration>", e.len);
        let mut ties = String::new();
        if !at.percussion {
            for (on, side) in [(head.tie_in, "stop"), (head.tie_out, "start")] {
                if on {
                    let _ = write!(x, "<tie type=\"{side}\"/>");
                    let _ = write!(ties, "<tied type=\"{side}\"/>");
                }
            }
        }
        let _ = write!(x, "<voice>{voice}</voice>{shape}");
        if let Some(up) = at.stem.filter(|_| e.value.base != Base::Whole) {
            let _ = write!(x, "<stem>{}</stem>", if up { "up" } else { "down" });
        }
        if head.cross {
            x.push_str("<notehead>x</notehead>");
        }
        x.push_str(&staff);
        if n == 0 && e.beam != 0 {
            beams(x, events, i);
        }
        if n == 0 {
            ties.push_str(&tuplet);
        }
        if !ties.is_empty() {
            let _ = write!(x, "<notations>{ties}</notations>");
        }
        x.push_str("</note>\n");
    }
}

fn beams(x: &mut String, events: &[Event], i: usize) {
    let e = &events[i];
    let flags = |o: Option<&Event>| o.filter(|o| o.beam == e.beam).map_or(0, |o| o.value.base.flags());
    let before = flags(i.checked_sub(1).and_then(|i| events.get(i)));
    let after = flags(events.get(i + 1));
    for level in 1..=e.value.base.flags() {
        let said = match (before >= level, after >= level) {
            (true, true) => "continue",
            (false, true) => "begin",
            (true, false) => "end",
            (false, false) if before == 0 => "forward hook",
            (false, false) => "backward hook",
        };
        let _ = write!(x, "<beam number=\"{level}\">{said}</beam>");
    }
}
