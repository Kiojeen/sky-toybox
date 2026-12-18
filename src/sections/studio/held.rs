//! What a held prop lets a kid do: take it out, hold it, play it, put it away. Each is a clip of
//! the game's own that the prop names.

use crate::core::{Action, Cx};
use data::kid::catalog::OutfitItem;
use film::ClipRef;
use ui::theme::Type;

/// The clips for each button of `item`, as the game chains them. A step without a clip in this
/// version of the game is left out.
pub fn steps(lib: &data::kid::anim::AnimLibrary, item: &OutfitItem) -> Vec<(&'static str, Vec<ClipRef>)> {
    let a = item.raw.prop_actions();
    let clip = |name: &Option<String>| {
        let n = name.as_deref()?;
        lib.kid_clip(n).map(crate::stage::clips::of_entry)
    };
    let (take, hold, play, put) = (clip(&a.take_out), clip(&a.hold), clip(&a.play), clip(&a.put_back));
    let chain = |parts: [Option<&ClipRef>; 2]| parts.into_iter().flatten().cloned().collect::<Vec<_>>();
    [
        ("Take out", chain([take.as_ref(), hold.as_ref()])),
        ("Hold", chain([hold.as_ref(), None])),
        ("Play", chain([play.as_ref(), None])),
        ("Put away", chain([put.as_ref(), None])),
    ]
    .into_iter()
    .filter(|(_, c)| !c.is_empty())
    .collect()
}

/// A line on what the prop is for and buttons for its clips, under the prop's row.
pub fn show(ui: &mut egui::Ui, cx: &mut Cx, item: &OutfitItem) {
    let Some(anims) = cx.lib.anims.as_ref() else { return };
    let steps = steps(anims, item);
    let what = item.raw.prop_use();
    if steps.is_empty() && what.is_none() {
        return;
    }
    ui.indent("held-prop", |ui| {
        if let Some(what) = what {
            ui.label(Type::Caption.weak(what.label()));
        }
        if steps.is_empty() {
            return;
        }
        let mut play = None;
        ui.horizontal_wrapped(|ui| {
            for (label, clips) in &steps {
                if ui.button(*label).on_hover_text("The game's own movement for it, played on the kid").clicked() {
                    play = Some((format!("{}: {}", item.display_name, label.to_lowercase()), clips.clone()));
                }
            }
        });
        if let Some((label, clips)) = play {
            cx.act(Action::Emote { label, clips, effects: true });
        }
    });
}
