use super::layout::{Shape, engrave, pages};
use super::pitch::{Clef, fifths, signature, sounding, spell};
use super::*;
use crate::sheet::{BEAT, LONGEST, Layer, Note, Sheet};

fn sheet(instrument: &str, notes: &[(u32, u8, u32)]) -> Sheet {
    let mut s = Sheet { layers: vec![Layer::of(instrument)], ..Sheet::default() };
    s.layers[0].notes = notes.iter().map(|&(t, k, l)| Note::new(t, k, l)).collect();
    s.layers[0].settle();
    s
}

fn score(s: &Sheet, arrange: Arrange) -> Score {
    convert(s, &Options::every(s, arrange))
}

/// Every voice of every bar fills it exactly, in order, with values that add up.
fn check(score: &Score) {
    let bar = BEAT * u32::from(score.beats);
    for staff in score.parts.iter().flat_map(|p| &p.staves) {
        assert_eq!(staff.measures.len(), score.bars);
        for (n, m) in staff.measures.iter().enumerate() {
            assert!((1..=2).contains(&m.voices.len()), "bar {n}");
            for v in &m.voices {
                let mut at = 0;
                for e in v {
                    assert_eq!(e.start, at, "bar {n}: {v:?}");
                    at += e.len;
                    if e.kind == Kind::BarRest {
                        continue;
                    }
                    let base = (BEAT * 4) >> e.value.base as u32;
                    let dotted = base + if e.value.dots > 0 { base / 2 } else { 0 };
                    assert_eq!(e.len, if e.value.triplet { dotted * 2 / 3 } else { dotted }, "bar {n}: {e:?}");
                }
                assert_eq!(at, bar, "bar {n}: {v:?}");
            }
        }
    }
}

/// The first voice of a staff as short words: `C4q`, `rest h.`, tied notes with `~`.
fn words(score: &Score, staff: usize) -> Vec<String> {
    let staff = score.parts.iter().flat_map(|p| &p.staves).nth(staff).unwrap();
    staff.measures.iter().map(|m| voice_words(&m.voices[0])).collect()
}

fn voice_words(v: &[Event]) -> String {
    let word = |e: &Event| {
        let mut w = match &e.kind {
            Kind::Notes(h) => h.iter().map(|h| format!("{}{}{}{}", h.pitch.letter(), ["b", "", "#"][(h.pitch.alter + 1) as usize], h.pitch.octave, if h.tie_out { "~" } else { "" })).collect::<Vec<_>>().join("+"),
            Kind::Rest => "r".into(),
            Kind::BarRest => return "bar".into(),
            Kind::Space => "_".into(),
        };
        w.push(' ');
        w.push_str(["w", "h", "q", "8", "16", "32"][e.value.base as usize]);
        w.push_str(&".".repeat(e.value.dots.into()));
        if e.value.triplet {
            w.push('t');
        }
        w
    };
    v.iter().map(word).collect::<Vec<_>>().join(", ")
}

#[test]
fn keys_are_spelled_in_their_musical_key() {
    let names = |tonic: u8| {
        (0..7)
            .map(|k| {
                let p = spell(sounding("Piano", k, tonic).unwrap(), tonic);
                format!("{}{}{}", p.letter(), ["b", "", "#"][(p.alter + 1) as usize], p.octave)
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(names(0), "C4 D4 E4 F4 G4 A4 B4");
    assert_eq!(names(1), "Db4 Eb4 F4 Gb4 Ab4 Bb4 C5");
    // Six flats: the fourth of G flat is a C flat, which sounds as B3 and is written in octave 4.
    assert_eq!(names(6), "Gb4 Ab4 Bb4 Cb5 Db5 Eb5 F5");
    assert_eq!(names(11), "B4 C#5 D#5 E5 F#5 G#5 A#5");
    assert_eq!((spell(61, 0).letter(), spell(61, 0).alter, spell(61, 5).letter(), spell(61, 5).alter), ('C', 1, 'D', -1));
    // Every note of every key is one that the signature writes without an accidental.
    for tonic in 0..12 {
        for key in 0..15 {
            let p = spell(sounding("Flute", key, tonic).unwrap(), tonic);
            assert_eq!(p.alter, signature(fifths(tonic), p.step), "{tonic} {key}");
        }
    }
}

#[test]
fn instruments_sound_where_the_game_has_them() {
    assert_eq!(sounding("Contrabass", 0, 0), Some(24));
    assert_eq!(sounding("MicAurora", 0, 2), Some(48 + 2 + 12));
    assert_eq!(sounding("MicAurora", 0, 3), Some(48 + 3));
    assert_eq!((sounding("APBell1", 1, 2), sounding("Handpan", 0, 0)), (Some(76), Some(50)));
    assert_eq!(sounding("Percussion", 3, 4), None);
    let clef = |id: &str| score(&sheet(id, &[(0, 0, 960), (960, 7, 960), (1920, 14, 960)]), Arrange::Parts).parts[0].staves[0].clef;
    assert_eq!(["Piano", "Cello", "Contrabass", "Glock", "Percussion"].map(clef), [Clef::Treble, Clef::Bass, Clef::BassDown, Clef::TrebleUp, Clef::Percussion]);
}

#[test]
fn an_empty_sheet_is_one_bar_of_rest_on_two_staves() {
    let s = score(&Sheet::default(), Arrange::Hands);
    check(&s);
    assert_eq!((s.bars, s.parts.len(), s.parts[0].staves.len()), (1, 1, 2));
    assert_eq!((words(&s, 0), words(&s, 1)), (vec!["bar".to_owned()], vec!["bar".to_owned()]));
    assert_eq!(pages(&s, &|_| false).len(), 1);
}

#[test]
fn one_note_rings_to_the_end_of_its_bar() {
    let s = score(&sheet("Piano", &[(0, 0, 100)]), Arrange::Hands);
    check(&s);
    assert_eq!(words(&s, 0), ["C4 w"]);
    assert_eq!(words(&s, 1), ["bar"]);
    // A held instrument is written as long as it was held.
    let s = score(&sheet("Flute", &[(0, 0, 960)]), Arrange::Parts);
    assert_eq!(words(&s, 0), ["C4 q, r q, r h"]);
}

#[test]
fn a_note_over_the_barline_is_tied() {
    let s = score(&sheet("Flute", &[(3 * BEAT, 0, 2 * BEAT)]), Arrange::Parts);
    check(&s);
    assert_eq!(words(&s, 0), ["r h, r q, C4~ q", "C4 q, r q, r h"]);
    let second = &s.parts[0].staves[0].measures[1].voices[0][0];
    assert!(second.heads()[0].tie_in);
}

#[test]
fn lengths_keep_the_beats_visible() {
    // Eighth, quarter, eighth; then a dotted quarter and an eighth.
    let t = |eighths: u32| eighths * BEAT / 2;
    let s = score(&sheet("Flute", &[(0, 0, t(1)), (t(1), 1, t(2)), (t(3), 2, t(1)), (t(4), 3, t(3)), (t(7), 4, t(1))]), Arrange::Parts);
    check(&s);
    assert_eq!(words(&s, 0), ["C4 8, D4 q, E4 8, F4 q., G4 8"]);
    // Off the beat a long note is split and tied at the beat.
    let s = score(&sheet("Flute", &[(BEAT / 4, 0, BEAT * 2)]), Arrange::Parts);
    assert_eq!(words(&s, 0), ["r 16, C4~ 16, C4~ 8, C4~ q, C4 16, r 16, r 8, r q"]);
}

#[test]
fn triplets_are_heard_as_triplets() {
    let third = BEAT / 3;
    let notes: Vec<(u32, u8, u32)> = (0..3).map(|i| (i * third, i as u8, third)).chain([(BEAT, 3, BEAT / 2), (BEAT + BEAT / 2, 4, BEAT / 2)]).collect();
    let s = score(&sheet("Flute", &notes), Arrange::Parts);
    check(&s);
    assert_eq!(words(&s, 0), ["C4 8t, D4 8t, E4 8t, F4 8, G4 8, r h"]);
    let first = &s.parts[0].staves[0].measures[0].voices[0];
    assert_eq!(first.iter().map(|e| e.beam).collect::<Vec<_>>(), [1, 1, 1, 2, 2, 0]);
}

#[test]
fn notes_held_under_others_make_a_second_voice() {
    let s = score(&sheet("Cello", &[(0, 7, 4 * BEAT), (BEAT, 9, BEAT), (2 * BEAT, 11, BEAT)]), Arrange::Parts);
    check(&s);
    let m = &s.parts[0].staves[0].measures[0];
    assert_eq!(voice_words(&m.voices[0]), "r q, E3 q, G3 q, r q");
    assert_eq!(voice_words(&m.voices[1]), "C3 w");
    // Plucked notes do not: each rings until the next.
    let s = score(&sheet("Harp", &[(0, 7, 4 * BEAT), (BEAT, 9, BEAT), (2 * BEAT, 11, BEAT)]), Arrange::Parts);
    assert_eq!(words(&s, 0), ["C4 q, E4 q, G4 h"]);
}

#[test]
fn dense_chords_and_very_fast_notes_stay_readable() {
    // All fifteen keys at once, then a key every tick for a beat.
    let mut notes: Vec<(u32, u8, u32)> = (0..15).map(|k| (0, k, BEAT)).collect();
    notes.extend((0..960).map(|t| (BEAT + t, (t % 15) as u8, 1)));
    let s = score(&sheet("Piano", &notes), Arrange::Parts);
    check(&s);
    let v = &s.parts[0].staves[0].measures[0].voices;
    assert_eq!(v[0][0].heads().len(), 15);
    assert!(v.iter().map(Vec::len).sum::<usize>() <= 24, "nothing finer than a 32nd");
    // Far more voices than a staff can show.
    let many: Vec<(u32, u8, u32)> = (0..15u32).map(|k| (k * BEAT / 4, k as u8, 8 * BEAT)).collect();
    check(&score(&sheet("Cello", &many), Arrange::Parts));
}

#[test]
fn the_hands_are_shared_at_middle_c() {
    // A melody high up and chords low down, as two layers.
    let mut s = sheet("Piano", &[(0, 7, 960), (960, 9, 960)]);
    let mut low = Layer::of("Harp");
    low.notes = vec![Note::new(0, 0, 960), Note::new(0, 4, 960)];
    s.layers.push(low);
    let got = score(&s, Arrange::Hands);
    check(&got);
    assert_eq!((got.parts.len(), words(&got, 0), words(&got, 1)), (1, vec!["C5 q, E5 h.".to_owned()], vec!["C3+G3 w".to_owned()]));
    // One layer over both is cut note by note.
    let got = score(&sheet("Guitar", &[(0, 0, 960), (960, 14, 960)]), Arrange::Hands);
    assert_eq!((words(&got, 0), words(&got, 1)), (vec!["r q, C5 h.".to_owned()], vec!["C3 w".to_owned()]));
    assert_eq!(score(&s, Arrange::Parts).parts.len(), 2);
}

#[test]
fn drums_have_a_staff_of_their_own() {
    let mut s = sheet("Piano", &[(0, 7, 960)]);
    let mut drums = Layer::of("Percussion");
    drums.notes = vec![Note::new(0, 0, 100), Note::new(960, 7, 100)];
    s.layers.push(drums);
    let got = score(&s, Arrange::Hands);
    check(&got);
    assert_eq!(got.parts.len(), 2);
    assert!(got.parts[1].percussion && got.legend.is_some());
    let heads: Vec<i8> = got.parts[1].staves[0].measures[0].voices[0].iter().flat_map(|e| e.heads()).map(|h| h.pos).collect();
    assert_eq!(heads, [DRUMS_8[0], DRUMS_8[7]]);
}

#[test]
fn bar_and_tempo_and_key_come_from_the_sheet() {
    let mut s = sheet("Piano", &[(0, 0, 960), (3 * BEAT, 1, 960)]);
    (s.beats_per_bar, s.bpm, s.tonic) = (3, 92.0, 2);
    let got = score(&s, Arrange::Hands);
    check(&got);
    assert_eq!((got.beats, got.bpm, got.fifths, got.bars), (3, 92.0, 2, 2));
}

#[test]
fn a_very_long_sheet_is_cut_off_and_says_so() {
    let s = sheet("Piano", &[(0, 0, 10), (LONGEST, 1, 10)]);
    let got = score(&s, Arrange::Parts);
    assert!(got.cut);
    assert_eq!(got.bars, 1);
    let got = score(&sheet("Flute", &[(0, 0, LONGEST)]), Arrange::Parts);
    assert!(got.cut && got.bars == MOST_BARS);
}

/// Times that are not round, in every bar length.
#[test]
fn any_times_give_whole_bars() {
    let mut seed = 7u32;
    let mut next = move |n: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 8) % n
    };
    for round in 0..60 {
        let notes: Vec<(u32, u8, u32)> = (0..60).map(|_| (next(16 * BEAT), next(15) as u8, 1 + next(4 * BEAT))).collect();
        let mut s = sheet(["Piano", "Flute", "Cello", "Percussion"][round % 4], &notes);
        s.beats_per_bar = 1 + (round % 7) as u8;
        for arrange in [Arrange::Hands, Arrange::Parts] {
            let got = score(&s, arrange);
            check(&got);
            assert_eq!(got, score(&s, arrange), "the same every time");
            let engraved = engrave(&got, 90.0, &|_| false);
            assert_eq!(engraved.systems.last().unwrap().bars.1, got.bars);
            musicxml::write(&got);
        }
    }
}

#[test]
fn systems_fill_the_width_in_order_and_time_can_be_found_on_them() {
    let s = &crate::tunes::all()[1];
    let got = score(s, Arrange::Hands);
    for width in [40.0, 80.0, 180.0] {
        let e = engrave(&got, width, &|_| false);
        let mut bar = 0;
        for system in &e.systems {
            assert_eq!(system.bars.0, bar);
            bar = system.bars.1;
            assert!(system.anchors.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1), "{:?}", system.anchors);
            let right = system.items.iter().map(|i| layout::bounds(&i.shape)[2]).fold(0.0f32, f32::max);
            assert!(right * system.scale <= width + 0.6, "{right} of {width}");
            let tick = system.anchors[1].0;
            assert_eq!(system.tick(system.x(f64::from(tick)).unwrap()), tick);
        }
        assert_eq!(bar, got.bars);
        // Every note has a head that knows when it sounds.
        let heads = e.systems.iter().flat_map(|s| &s.items).filter(|i| i.when.is_some() && matches!(i.shape, Shape::Glyph { .. })).count();
        let written: usize = got.parts.iter().flat_map(|p| &p.staves).flat_map(|s| &s.measures).flat_map(|m| m.voices.iter().flatten()).map(|e| e.heads().len()).sum();
        assert_eq!(heads, written);
    }
    assert!(engrave(&got, 40.0, &|_| false).systems.len() > engrave(&got, 180.0, &|_| false).systems.len());
}

#[test]
fn musicxml_holds_the_score() {
    let mut s = sheet("Flute", &[(3 * BEAT, 0, 2 * BEAT)]);
    s.name = "A <tune> & more".into();
    let xml = musicxml::write(&score(&s, Arrange::Parts));
    for part in ["<work-title>A &lt;tune&gt; &amp; more</work-title>", "<tie type=\"start\"/>", "<tie type=\"stop\"/>", "<rest measure=\"yes\"/>", "<per-minute>120</per-minute>"] {
        assert_eq!(xml.contains(part), part != "<rest measure=\"yes\"/>", "{part}\n{xml}");
    }
    assert_eq!(xml.matches("<measure ").count(), 2);
}

#[test]
fn the_pdf_has_its_pages_and_tables() {
    let mut s = crate::tunes::all().swap_remove(0);
    s.name = "Twinkle \u{2014} \u{661f}".into();
    let got = score(&s, Arrange::Hands);
    let p = pages(&got, &|_| false);
    let (bytes, unset) = pdf::write(&p, &got.title);
    assert_eq!(unset, 1, "the Chinese letter is not in Helvetica");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.starts_with("%PDF-1.4") && text.ends_with("%%EOF\n"));
    assert!(text.contains(&format!("/Count {} ", p.len())));
    // Every object starts where the table says.
    let table: usize = text.rsplit_once("startxref\n").unwrap().1.lines().next().unwrap().parse().unwrap();
    assert!(bytes[table..].starts_with(b"xref"));
    let rows = std::str::from_utf8(&bytes[table..]).unwrap();
    for (n, row) in rows.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
        let at: usize = row[..10].parse().unwrap();
        assert!(bytes[at..].starts_with(format!("{} 0 obj", n + 1).as_bytes()), "object {}", n + 1);
    }
}

#[test]
fn symbols_fill_their_pictures() {
    let m = raster::mask(&glyph::HEAD_BLACK, 20.0, 20.0);
    let ink: f32 = m.cover.iter().map(|&c| f32::from(c) / 255.0).sum();
    // An ellipse of about 23.6 by 20 pixels.
    assert!((300.0..420.0).contains(&ink), "{ink}");
    assert_eq!(m.cover.len(), m.w * m.h);
    assert_eq!(m.cover[m.w / 2 + m.h / 2 * m.w], 255);
    assert_eq!(m.cover[0], 0);
}

#[test]
fn layers_keep_their_voices_and_their_beats() {
    // A flute over a harp that rings on: at the third beat both start together and end together.
    let mut s = sheet("Flute", &[(0, 7, BEAT * 3 / 2), (BEAT * 3 / 2, 8, BEAT / 2), (2 * BEAT, 9, 2 * BEAT)]);
    let mut harp = Layer::of("Piano");
    harp.notes = vec![Note::new(0, 8, 100), Note::new(2 * BEAT, 8, 100)];
    s.layers.push(harp);
    s.settle();
    let got = score(&s, Arrange::Hands);
    check(&got);
    let m = &got.parts[0].staves[0].measures[0];
    assert!(m.voices.iter().flatten().all(|e| e.kind != Kind::Rest), "{m:?}");
    // Two layers in one register that fall to one hand stay there; far apart, one moves.
    assert_eq!(words(&got, 1), ["bar"]);
    let mut apart = sheet("Flute", &[(0, 14, 960)]);
    let mut low = Layer::of("Piano");
    low.notes = vec![Note::new(0, 1, 100)];
    apart.layers.push(low);
    let got = score(&apart, Arrange::Hands);
    assert_eq!((words(&got, 0), words(&got, 1)), (vec!["C6 q, r q, r h".to_owned()], vec!["D4 w".to_owned()]));
    assert_eq!(got.parts[0].staves[1].clef, Clef::Treble);
    // Triplets of one layer leave a drum's eighths as they are.
    let mut s = sheet("Flute", &[(0, 0, 320), (320, 1, 320), (640, 2, 320)]);
    let mut drum = Layer::of("Percussion");
    drum.notes = vec![Note::new(0, 0, 100), Note::new(480, 1, 100)];
    s.layers.push(drum);
    let got = score(&s, Arrange::Hands);
    check(&got);
    assert!(got.parts[1].staves[0].measures[0].voices[0].iter().all(|e| !e.value.triplet));
}

#[test]
fn a_long_drum_stroke_is_one_note_and_then_rest() {
    let s = score(&sheet("Percussion", &[(0, 0, 100), (5 * BEAT, 1, 100)]), Arrange::Parts);
    check(&s);
    let heads = s.parts[0].staves[0].measures.iter().flat_map(|m| &m.voices[0]).flat_map(|e| e.heads());
    assert_eq!(heads.clone().count(), 2);
    assert!(heads.into_iter().all(|h| !h.tie_in && !h.tie_out));
}
