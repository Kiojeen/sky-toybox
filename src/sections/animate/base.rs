//! What lies under the poses: a still stance, an emote of the game's, or movement from a file.

use super::Animate;
use crate::core::Cx;
use crate::sections::studio::tiles;
use crate::stage::clips;
use data::kid::motion::{Base, BaseKind, ClipName, MAX_FRAMES, RATE};
use film::ClipRef;
use ui::icon::Icon;
use ui::theme::space;
use ui::widgets::{ValueFormat, empty_state, hint, property, section_label, segmented, slider_row, toggle_row};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Standing,
    TPose,
    Emote,
    File,
}

fn refs(clips: &[ClipName]) -> Vec<ClipRef> {
    clips.iter().map(|c| ClipRef { pack: c.pack.clone(), name: c.name.clone() }).collect()
}

impl Animate {
    pub(super) fn underneath(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        let Some(m) = self.motion(cx) else {
            empty_state(ui, Icon::Animate, "Nothing to start", "Make or open an animation first.", None);
            return;
        };
        let was = m.base.clone();
        let mut base = was.clone();
        let mut length = None;
        let playing = match &was.kind {
            BaseKind::Emote { clips, .. } => refs(clips),
            _ => Vec::new(),
        };
        tiles::margin(ui, |ui| {
            let now = match &base.kind {
                BaseKind::Standing => Kind::Standing,
                BaseKind::TPose => Kind::TPose,
                BaseKind::Emote { .. } => Kind::Emote,
                BaseKind::Track(_) => Kind::File,
            };
            let mut kind = now;
            let mut kinds = vec![(Kind::Standing, "Standing"), (Kind::TPose, "T-pose")];
            match now {
                Kind::Emote => kinds.push((Kind::Emote, "Emote")),
                Kind::File => kinds.push((Kind::File, "From a file")),
                _ => {}
            }
            if segmented(ui, &mut kind, &kinds) {
                match kind {
                    Kind::Standing => base = Base::default(),
                    Kind::TPose => base = Base { kind: BaseKind::TPose, ..Base::default() },
                    Kind::Emote | Kind::File => {}
                }
            }
            let natural = match &was.kind {
                BaseKind::Emote { label, .. } => {
                    property(ui, "Emote", label.as_str());
                    Some(clips::emote_secs(&playing, true, 1.0, cx.lib))
                }
                BaseKind::Track(t) => {
                    property(ui, "Movement", format!("{:.1} s, {} joints", t.frames as f32 / RATE, t.bones().count()));
                    Some(t.frames.saturating_sub(1) as f32 / RATE)
                }
                _ => None,
            };
            if let Some(secs) = natural.filter(|s| *s > 0.15) {
                let mut moves = !base.held;
                toggle_row(ui, "Moves", &mut moves);
                base.held = !moves;
                slider_row(ui, if moves { "Begins at" } else { "Moment" }, &mut base.from, 0.0..=secs, 0.0, ValueFormat::unit(2, " s"));
                if moves {
                    slider_row(ui, "Speed", &mut base.speed, 0.1..=3.0, 1.0, ValueFormat::plain(2));
                    if let BaseKind::Track(t) = &was.kind
                        && t.travels()
                    {
                        toggle_row(ui, "Stays on the spot", &mut base.in_place);
                    }
                    let whole = ((secs / base.speed * RATE).round() as u32).clamp(1, MAX_FRAMES);
                    if cx.session.project.animation(self.open).is_some_and(|m| m.frames != whole) && ui.button("Make the animation as long").on_hover_text("As long as one round of what lies underneath").clicked() {
                        length = Some(whole);
                    }
                }
            }
            section_label(ui, "Start from an emote");
            if let Some(pick) = self.emotes.browse(ui, cx, &playing, true) {
                let secs = clips::emote_secs(&pick.clips, true, 1.0, cx.lib);
                let label = pick.label;
                let clips = pick.clips.into_iter().map(|c| ClipName { pack: c.pack, name: c.name }).collect();
                base = Base { kind: BaseKind::Emote { label, clips }, ..Base::default() };
                // Nothing made yet: the animation takes the emote's length.
                if cx.session.project.animation(self.open).is_some_and(|m| m.keys.iter().all(|k| k.pose.is_empty())) && secs > 0.15 {
                    length = Some(((secs * RATE).round() as u32).clamp(1, MAX_FRAMES));
                }
            }
            if cx.lib.anims.is_none() {
                ui.add_space(space::S);
                hint(ui, "Emotes come from your copy of the game.");
            }
        });
        if let Some(m) = cx.session.project.animation_mut(self.open) {
            if base != was {
                m.base = base;
            }
            if let Some(n) = length {
                m.set_frames(n, false);
                self.line.fit();
            }
        }
    }
}

/// What an animation lies on, for the timeline.
pub(super) fn name(b: &Base) -> String {
    let what = match &b.kind {
        BaseKind::Standing => "Standing".to_owned(),
        BaseKind::TPose => "T-pose".to_owned(),
        BaseKind::Emote { label, .. } => label.clone(),
        BaseKind::Track(_) => "Movement from a file".to_owned(),
    };
    if b.held && !matches!(b.kind, BaseKind::Standing | BaseKind::TPose) { format!("{what}, held") } else { what }
}

/// Seconds one round of it takes as it plays, when it moves.
pub(super) fn round(b: &Base, cx: &mut Cx) -> Option<f32> {
    let secs = match &b.kind {
        _ if b.held => return None,
        BaseKind::Emote { clips, .. } => clips::emote_secs(&refs(clips), true, 1.0, cx.lib),
        BaseKind::Track(t) => t.frames.saturating_sub(1) as f32 / RATE,
        _ => return None,
    };
    (secs > 0.15).then_some(secs / b.speed)
}
