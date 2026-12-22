//! Words a timeline puts on the screen, and how the game shows them.
//!
//! Six node classes show words. What each field means comes from the names the game gives its own
//! settings (`docs/timelines.md`): a speech bubble over a character (`Npc_Chat`, `AvatarSpeak`), a
//! line at the foot of the screen (`Npc_Chat` as a subtitle, `DialogHintTimed` as one), a hint at
//! the top (`DialogHintTimed`), a realm's title card (`DisplayTitleCard`), and text placed on the
//! screen or in the level (`DisplayText`, `DisplayTextStandard`).

use super::Who;
use crate::game::tgcl::{Fields, FieldsExt};
use glam::Vec3;

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    /// A key of the game's strings, or the text itself when it is not one.
    pub key: String,
    /// A second line under the first: a title card's subtitle.
    pub second: Option<String>,
    /// Who says it, when someone does.
    pub who: Option<Who>,
    /// A key of the strings or a name, shown over the words; empty for none.
    pub speaker: String,
    pub look: Look,
    /// Seconds shown, fades included; 0 is for as long as the game decides.
    pub secs: f32,
    /// Seconds to come in and to go.
    pub fade_in: f32,
    pub fade_out: f32,
    /// Seconds after the step that the words come.
    pub delay: f32,
    /// Letters appear one by one, as typed.
    pub typed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// A bubble over the one who speaks; `clamp` keeps it on the screen when they are not.
    Bubble { clamp: bool },
    /// A line at the foot of the screen.
    Subtitle,
    /// A hint at the top of the screen.
    Hint,
    /// A realm's title card: a large line at the middle and a smaller one under it.
    Title,
    /// Placed by the step.
    Placed(Placed),
}

/// Text the step places itself, on the screen or in the level.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub at: Anchor,
    /// -1 left, 0 centre, 1 right of the anchor; and -1 under, 0 centred on, 1 over it.
    pub align: [i8; 2],
    /// Height of a line, as a share of the screen's height.
    pub size: f32,
    /// Linear RGBA.
    pub colour: [f32; 4],
    pub shadow: bool,
    /// A soft dark ground behind the words.
    pub ground: bool,
    /// Lines wrap at this share of the screen's width.
    pub wrap: f32,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// -1 to 1 across the screen, left to right and bottom to top.
    Screen([f32; 2]),
    /// A place in the level, in metres.
    Level(Vec3),
}

/// `DisplayTextStandard`'s styles, in the game's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    Narration,
    Dialogue,
    Typewriter,
    Credits,
    TitleCard,
}

/// How tall a line of text placed with `usePixelSizeFont` is: the game's sizes for it run from 8
/// to 50 with 15 the most common, against shares of the screen from 0.04 to 0.15 for the others.
/// Taking it as points on a screen 360 points high puts both in the same range.
const POINTS: f32 = 360.0;
/// Seconds `DisplayTextStandard` takes to come and go when the level does not say.
const STANDARD_FADE: f32 = 0.5;
/// Seconds a bubble takes to come and go.
const BUBBLE_FADE: f32 = 0.25;
/// A title card comes in, stays and goes over these seconds; the node gives no times.
const TITLE: (f32, f32, f32) = (1.5, 4.0, 1.5);

impl Words {
    fn new(key: String, look: Look, secs: f32, fade: f32) -> Self {
        Self { key, second: None, who: None, speaker: String::new(), look, secs, fade_in: fade, fade_out: fade, delay: 0.0, typed: false }
    }
}

/// The words of a node of these classes, `who` reading a reference to a character and `place` one
/// to a place; `None` for a node that shows none. Enums are read by their first byte, as the levels
/// keep some in one byte and some in four.
pub fn read(class: &str, f: &Fields, who: impl Fn(&str) -> Option<Who>, place: impl Fn(&str) -> Option<Vec3>) -> Option<Words> {
    let text = |k: &str| f.str(k).map(str::trim).filter(|s| !s.is_empty() && *s != "null").map(str::to_owned);
    let secs = |k: &str| f.f32(k).filter(|s| s.is_finite()).unwrap_or(0.0).max(0.0);
    let speaker = text("speakerName").unwrap_or_default();
    Some(match class {
        "Npc_Chat" => {
            // `kChatType_ChatBubble`, `kChatType_Subtitle`, `kChatType_ChatBubbleClampToView`.
            let look = match f.u8("chatType").unwrap_or(0) {
                1 => Look::Subtitle,
                2 => Look::Bubble { clamp: true },
                _ => Look::Bubble { clamp: false },
            };
            Words { who: who("npc"), speaker, ..Words::new(text("message")?, look, secs("displayTime"), BUBBLE_FADE) }
        }
        "AvatarSpeak" => Words { who: Some(Who::Player), ..Words::new(text("message")?, Look::Bubble { clamp: false }, 0.0, BUBBLE_FADE) },
        "DialogHintTimed" => {
            // `kHintType_Hint`, `kHintType_Tooltip`, `kHintType_Subtitle`.
            let look = if f.u8("hintType") == Some(2) { Look::Subtitle } else { Look::Hint };
            Words::new(text("text")?, look, secs("lifeTime"), STANDARD_FADE)
        }
        "DisplayTitleCard" => {
            let (main, second) = (text("mainTitle"), text("subTitle"));
            let mut w = Words::new(main.clone().or_else(|| second.clone())?, Look::Title, TITLE.0 + TITLE.1 + TITLE.2, TITLE.0);
            w.fade_out = TITLE.2;
            w.second = second.filter(|_| main.is_some());
            w
        }
        "DisplayText" => {
            let size = f.f32("scale").filter(|s| *s > 0.0).unwrap_or(0.07);
            let size = if f.bool("usePixelSizeFont") == Some(true) { size / POINTS } else { size };
            let at = match f.bool("worldSpace") == Some(true) {
                true => Anchor::Level(place("worldSpaceAnchor").or_else(|| f.mat4("transform").map(|m| m.w_axis.truncate()))?),
                false => Anchor::Screen([f.f32("x").unwrap_or(0.0), f.f32("y").unwrap_or(0.0)]),
            };
            let colour = f.vec4("color").map_or([1.0; 4], |c| c.to_array());
            let alpha = f.f32("alpha").unwrap_or(1.0).clamp(0.0, 1.0);
            let placed = Placed {
                at,
                align: align(f, "hAlign", "vAlign"),
                size: size.clamp(0.01, 0.3),
                colour: [colour[0], colour[1], colour[2], colour[3] * alpha],
                shadow: f.bool("shadow").unwrap_or(true),
                ground: f.bool("background").unwrap_or(false),
                wrap: f.f32("wrapScreenWidth").filter(|w| *w > 0.05 && *w <= 1.0).unwrap_or(0.9),
                style: if f.bool("isCreditsText") == Some(true) { Style::Credits } else { Style::Narration },
            };
            let mut w = Words::new(text("text")?, Look::Placed(placed), 0.0, secs("fadeInTime"));
            w.fade_out = secs("fadeOutTime");
            w.delay = secs("delay");
            // `duration` is how long it stays between its fades; 999999 is for good.
            let stay = secs("duration");
            w.secs = if stay > 9999.0 { 0.0 } else { w.fade_in + stay + w.fade_out };
            w
        }
        "DisplayTextStandard" => {
            let style = match f.u8("style").unwrap_or(0) {
                1 => Style::Dialogue,
                2 => Style::Typewriter,
                3 => Style::Credits,
                4 => Style::TitleCard,
                _ => Style::Narration,
            };
            let speaker_at = who("npc");
            // `WorldSpace`, `ScreenSpace`, `Subtitle`.
            let look = match f.u8("posType").unwrap_or(1) {
                2 => Look::Subtitle,
                0 if speaker_at.is_some() => Look::Bubble { clamp: true },
                0 => {
                    let at = place("worldAnchor").or_else(|| f.mat4("transform").map(|m| m.w_axis.truncate()))?;
                    Look::Placed(standard(f, Anchor::Level(at), style))
                }
                _ if style == Style::TitleCard => Look::Title,
                _ => Look::Placed(standard(f, Anchor::Screen([f.f32("x").unwrap_or(0.0), f.f32("y").unwrap_or(0.0)]), style)),
            };
            let mut w = Words::new(text("text")?, look, secs("duration"), STANDARD_FADE);
            w.who = speaker_at;
            w.speaker = speaker;
            w.second = text("textSecondary");
            w.typed = style == Style::Typewriter || f.bool("animateTyping") == Some(true);
            w
        }
        _ => return None,
    })
}

/// `DisplayTextStandard` placed on the screen or in the level.
fn standard(f: &Fields, at: Anchor, style: Style) -> Placed {
    // `FullScreenWidth`, `TwoThirdsScreenWidth`, `HalfScreenWidth`, `OneThirdScreenWidth`.
    let wrap = match f.u8("wrapWidth").unwrap_or(0) {
        1 => 0.66,
        2 => 0.5,
        3 => 0.33,
        _ => 0.9,
    };
    let size = match style {
        Style::TitleCard => 0.075,
        Style::Credits => 0.04,
        _ => 0.045,
    };
    Placed { at, align: align(f, "alignH", "alignV"), size, colour: [1.0; 4], shadow: true, ground: false, wrap, style }
}

/// `ALIGN_H_LEFT`, `ALIGN_H_CENTER`, `ALIGN_H_RIGHT`; `ALIGN_V_BOTTOM`, `ALIGN_V_CENTER`,
/// `ALIGN_V_TOP`, as -1, 0 and 1.
fn align(f: &Fields, h: &str, v: &str) -> [i8; 2] {
    let one = |k: &str| match f.u8(k).unwrap_or(1) {
        0 => -1,
        2 => 1,
        _ => 0,
    };
    [one(h), one(v)]
}
