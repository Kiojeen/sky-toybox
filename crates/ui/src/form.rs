//! What shape the window has: a desktop's, or a phone's held upright or sideways.
//!
//! It follows from the size alone, so a narrow window on a computer is the same thing as a phone,
//! and a tablet has room for what a computer shows.

use egui::Vec2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Room for panels on both sides.
    Wide,
    /// A phone held upright: one panel at a time, below the view.
    Tall,
    /// A phone held sideways: one panel at a time, beside the view.
    Low,
}

impl Form {
    /// For a window of this size, in points.
    pub fn of(size: Vec2) -> Self {
        if size.y < 460.0 && size.x > size.y * 1.2 {
            Self::Low
        } else if size.x < 700.0 {
            Self::Tall
        } else {
            Self::Wide
        }
    }

    /// Of the whole window, whatever the keyboard covers of it.
    pub fn now(ctx: &egui::Context) -> Self {
        Self::of(ctx.input(|i| i.viewport_rect()).size())
    }

    pub fn is_small(self) -> bool {
        self != Self::Wide
    }
}

/// Whether fingers are used: always on a phone, elsewhere once the screen was touched.
pub fn touch(ctx: &egui::Context) -> bool {
    phone::HERE || ctx.input(|i| i.has_touch_screen())
}

/// What rows and tiles of a list take. A mouse can drag them into the view; a finger that moves
/// over them scrolls the list, which egui leaves to a widget that takes drags.
pub fn row_sense(ctx: &egui::Context) -> egui::Sense {
    if touch(ctx) { egui::Sense::click() } else { egui::Sense::click_and_drag() }
}

thread_local!(static FLOWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Whether the panel being drawn scrolls as a whole, so that what is in it has no scroll area of
/// its own.
pub fn flows() -> bool {
    FLOWS.get()
}

/// Draws `add` in one scroll area with everything in it: on a phone, search and filters above a
/// list would leave no room for the list itself.
pub fn flowing<R>(ui: &mut egui::Ui, salt: impl std::hash::Hash + std::fmt::Debug, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink(false)
        .show(ui, |ui| {
            let before = FLOWS.replace(true);
            let r = add(ui);
            FLOWS.set(before);
            r
        })
        .inner
}

thread_local!(static HEAD: std::cell::Cell<Option<egui::Rect>> = const { std::cell::Cell::new(None) });

/// Names the free room in the head of the sheet being drawn.
pub(crate) fn set_head(room: Option<egui::Rect>) -> Option<egui::Rect> {
    HEAD.replace(room)
}

/// Whether the panel is in a sheet, which has its name and room for buttons above what scrolls.
pub fn has_head() -> bool {
    HEAD.get().is_some()
}

/// Draws buttons into the head of the sheet, from the right. Only where there [is one](has_head).
pub fn in_head<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> Option<R> {
    let room = HEAD.get()?;
    let mut c = ui.new_child(egui::UiBuilder::new().id_salt("head").max_rect(room).layout(egui::Layout::right_to_left(egui::Align::Center)));
    // The panel itself is cut off below its head.
    c.set_clip_rect(room);
    c.spacing_mut().item_spacing.x = 2.0;
    Some(add(&mut c))
}

/// A row of buttons. On a phone it slides sideways, since a finger's buttons rarely all fit.
pub fn bar<R>(ui: &mut egui::Ui, salt: &str, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if !Form::now(ui.ctx()).is_small() {
        return ui.horizontal(add).inner;
    }
    egui::ScrollArea::horizontal()
        .id_salt(salt)
        .auto_shrink([false, true])
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| ui.horizontal(add).inner)
        .inner
}

/// The far end of a [`bar`]: against the right edge, or simply next where the bar slides.
pub fn bar_end<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    if Form::now(ui.ctx()).is_small() {
        return add(ui);
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner
}

/// A row of its own with buttons at its right end, the first one outermost.
pub fn buttons<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add).inner).inner
}

/// A question in the middle of the window, `width` wide or as wide as a phone allows. What does
/// not fit in the height scrolls.
pub fn dialog<R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> egui::ModalResponse<R> {
    dialog_with(ctx, id, width, add, |_, r| r)
}

/// A [`dialog`] with the button it is for: on a phone `foot` stays in sight below what scrolls. It
/// gets what `add` returned.
pub fn dialog_with<A, R>(ctx: &egui::Context, id: &str, width: f32, add: impl FnOnce(&mut egui::Ui) -> A, foot: impl FnOnce(&mut egui::Ui, A) -> R) -> egui::ModalResponse<R> {
    let frame = crate::widgets::dialog_frame();
    let room = ctx.content_rect().size() - frame.total_margin().sum() - egui::Vec2::splat(16.0);
    egui::Modal::new(egui::Id::unique(id)).frame(frame).show(ctx, |ui| {
        ui.set_width(width.min(room.x));
        if !Form::now(ctx).is_small() {
            let a = add(ui);
            return foot(ui, a);
        }
        ui.set_max_height(room.y);
        // As tall as the foot was in the last frame.
        let id = ui.scope_id().with("foot");
        let low: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.0);
        let a = egui::ScrollArea::vertical().max_height((room.y - low).max(80.0)).show(ui, add).inner;
        let top = ui.cursor().top();
        let r = foot(ui, a);
        let used = (ui.min_rect().bottom() - top).max(0.0);
        if (used - low).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_repaint();
        }
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_are_small_and_tablets_and_computers_are_not() {
        for (size, form) in [
            ([325.0, 703.0], Form::Tall),
            ([703.0, 325.0], Form::Low),
            ([533.0, 300.0], Form::Low),
            ([1066.0, 667.0], Form::Wide),
            ([667.0, 1066.0], Form::Tall),
            ([960.0, 600.0], Form::Wide),
        ] {
            assert_eq!(Form::of(size.into()), form, "{size:?}");
        }
    }
}
