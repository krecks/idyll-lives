//! Step 3's choices: the town built again, with the town editor's slot.

use super::*;

/// The town editor's slot (`.editor-slot`): its tools, the card of the tool in hand, undo and the Problems list.
pub(super) fn editor_slot(b: &mut Build, s: &mut Setup) {
    let canvas = b.canvas()[0];
    let width = if stacked(canvas, s.step) {
        canvas - STACKED_PAD[0] - STACKED_PAD[2] - 2.0 * PAD
    } else {
        side_width(canvas) - 2.0 * PAD
    };
    if let Some(e) = &mut s.editor {
        e.width = width;
        let rule = |b: &mut Build, key: &str| {
            b.add(
                El::new()
                    .key(("rule", key))
                    .h(1.0)
                    .w_full()
                    .fixed()
                    .bg(HAIRLINE, 0.0),
            );
        };
        // (Its tools are off while "Move the town" is in hand.)
        let off = e.off;
        e.off |= s.moving;
        super::super::editor::panel(b, e, rule);
        e.off = off;
    }
}

/// Step 3's choices: the town built again.
pub(super) fn town_panel(b: &mut Build, s: &mut Setup) {
    group(b, "Your town", true, |b| {
        summary(b, s);
        let dice = b.ui.drawings.named("icon.ui.dice");
        b.with(button_row("row"), |b| {
            let again = Button::new("Build again")
                .with_icon(dice)
                .disabled(s.making.is_some())
                .tip("The same layout built with other houses and places")
                .class("btn");
            if row_button(b, again) {
                s.asks.push(Ask::BuildAgain);
            }
        });
        hint(
            b,
            "Built from your streets and zones. Change the layout in step 2; tweak the town here.",
        );
    });
    editor_slot(b, s);
}
