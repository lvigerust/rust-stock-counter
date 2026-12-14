//! Counting one product: the dialog a scan, a search or a click on a row
//! opens. It takes the location and the quantity counted there.
//!
//! The dialog only collects them. What saving or cancelling does is the
//! caller's, passed in as callbacks, so this module knows nothing about the
//! view that opens it.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui_kit::ClickEvent;
use gpui_kit::component::{
    WindowExt as _,
    button::ButtonVariants as _,
    checkbox::Checkbox,
    description_list::{DescriptionItem, DescriptionList},
    dialog::{DialogClose, DialogFooter},
    input::{Input, InputState},
};
use stocktake::Product;
use ui::{Button, Field, FocusRing, Spacing, StyledDialog as _, Text, prelude::*};

/// The system quantity's label, in the dialog and as the table's column
/// header.
pub(crate) const SYSTEM_QUANTITY: &str = "I lagersystemet";

/// A single-line input that accepts whole, non-negative numbers.
pub(crate) fn quantity_input(window: &mut Window, cx: &mut Context<InputState>) -> InputState {
    InputState::new(window, cx)
        .placeholder("Antall")
        .validate(|text, _| text.chars().all(|c| c.is_ascii_digit()))
}

/// The quantity typed into a [`quantity_input`], `None` while it's empty or
/// too large to be a quantity.
pub(crate) fn parse_quantity(text: &str) -> Option<i64> {
    text.trim().parse().ok()
}

/// A single-line input for the location a count was made at, filled in with
/// the product's pick location.
pub(crate) fn location_input(
    product: &Product,
    window: &mut Window,
    cx: &mut Context<InputState>,
) -> InputState {
    InputState::new(window, cx)
        .placeholder("Lokasjon")
        .default_value(product.location().to_string())
}

/// What a save does with a count already made at the same location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Save {
    /// The new quantity takes the earlier one's place.
    Replace,
    /// The new quantity is added to the earlier one.
    Add,
}

/// What the dialog's buttons and keys do.
pub(crate) type Callback = Rc<dyn Fn(&mut Window, &mut App)>;
pub(crate) type SaveCallback = Rc<dyn Fn(Save, bool, &mut Window, &mut App)>;
pub(crate) type MarkCountedCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub(crate) type PickCallback = Rc<dyn Fn(&str, &mut Window, &mut App)>;
pub(crate) type RemoveCallback = Rc<dyn Fn(&str, &mut Window, &mut App) -> Option<Product>>;

/// What the dialog hands back to whoever opened it. Each closes the dialog
/// itself once it's done, so the dialog never acts on a stale product.
pub(crate) struct CountActions {
    /// Enter and the save buttons: the kind of save, and whether the typed
    /// location should become the pick location.
    pub on_save: SaveCallback,
    /// The Talt button: whether the product is now marked counted.
    pub on_mark_counted: MarkCountedCallback,
    /// One of the locations the stock list also listed the product at was
    /// picked as its pick location.
    pub on_pick_listed: PickCallback,
    /// A buffer location's × button: its count is removed, and the product
    /// comes back as it now stands, for the dialog to show. `None` if the
    /// count had already ended.
    pub on_remove_overflow: RemoveCallback,
    /// Escape or Avbryt closed the dialog.
    pub on_cancel: Callback,
}

/// Opens the dialog for `product`, with `location` (a [`location_input`])
/// and `input` (a [`quantity_input`], filled in by the caller) as its
/// fields.
///
/// `on_save` runs for Enter and the save buttons. It decides what the
/// quantity field's text means (a quantity, or perhaps a scan that landed in
/// the wrong field) and closes the dialog itself once it's done with it; the
/// buttons are only enabled while the field holds a quantity. While the
/// location already has a count, Enter adds to it, and a second button
/// replaces it instead. It's also told whether the location should become
/// the pick location: while the field holds another location, a checkbox
/// asks. Checked, the pick location's count moves there too, so that's the
/// count Enter adds to.
///
/// Saving a count never marks the product counted: units may still wait at
/// a location nobody has counted. A button of its own marks it, or unmarks
/// it, once something is counted, and a product the stock list listed at several locations offers
/// the ones not picked at import, so the choice can be undone.
///
/// Each buffer location lists its count beside a button that removes it,
/// for a count that went to the wrong location. The dialog stays open, so
/// the count can be made again where it belongs.
pub(crate) fn open(
    product: Product,
    location: Entity<InputState>,
    input: Entity<InputState>,
    actions: CountActions,
    window: &mut Window,
    cx: &mut App,
) {
    let title: SharedString = product.name().to_string().into();
    let description: SharedString = product.description().to_string().into();
    let item_number = or_dash(product.item_number());
    let system_quantity: SharedString = product.system_quantity().to_string().into();
    // Only once the pick location itself has been counted.
    let pick_count = product.count_at(product.location());
    let other_listed: Vec<SharedString> = product
        .other_listed_locations()
        .map(|location| location.to_string().into())
        .collect();
    let CountActions {
        on_save,
        on_mark_counted,
        on_pick_listed,
        on_remove_overflow,
        on_cancel,
    } = actions;
    // Removing a buffer count changes the product while the dialog is open.
    let product = Rc::new(RefCell::new(product));
    // The checkbox's state, kept while it's hidden so it comes back as the
    // counter left it.
    let moves_pick_location = Rc::new(Cell::new(false));

    window.open_dialog(cx, move |dialog, window, cx| {
        let shown = product.clone();
        let product = product.borrow();
        // Built again every frame, so the buttons follow the typing.
        let valid = parse_quantity(&input.read(cx).value()).is_some();
        let typed_location = location.read(cx).value();
        // What's left for the pick location once the buffer is counted.
        let expected = product
            .expected_at_pick_location()
            .filter(|_| product.is_pick_location(&typed_location));
        let offers_move = !product.is_pick_location(&typed_location);
        let moves = offers_move && moves_pick_location.get();
        let earlier = if moves {
            product.count_at_moved(&typed_location)
        } else {
            product.count_at(&typed_location)
        };
        let on_ok = {
            let on_save = on_save.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                on_save(Save::Add, moves, window, cx);
                // `on_save` closes the dialog when it's done with it.
                false
            }
        };
        let on_click = |save: Save| {
            let on_save = on_save.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                on_save(save, moves, window, cx)
            }
        };
        let save_button =
            |id: &'static str, label: &'static str| Button::new(id).label(label).disabled(!valid);
        let on_cancel = {
            let on_cancel = on_cancel.clone();
            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                on_cancel(window, cx);
                true
            }
        };
        let counted = product.is_counted();
        let mark_counted_button = {
            let on_mark_counted = on_mark_counted.clone();
            Button::new("mark-counted")
                .outline()
                .icon(IconName::CircleCheck)
                .label(if counted { "Angre talt" } else { "Talt" })
                // Nothing counted anywhere yet, there's nothing to mark.
                .disabled(!counted && !product.has_counts())
                .on_click(move |_, window, cx| on_mark_counted(!counted, window, cx))
        };
        let muted = cx.theme().muted_foreground;

        dialog
            .title(
                v_flex()
                    .gap_1()
                    .child(title.clone())
                    // What tells this product from one with the same name.
                    .when(!description.is_empty(), |this| {
                        this.child(
                            Text::new(description.clone())
                                .text_sm()
                                .font_normal()
                                .text_color(muted),
                        )
                    }),
            )
            // Avbryt and Escape already cancel. The × would be one more Tab
            // stop, and gpui-kit gives it no way to show focus here.
            .close_button(false)
            .on_ok(on_ok)
            .on_cancel(on_cancel)
            .child(
                v_flex()
                    .mt_6()
                    .gap_6()
                    .child(
                        DescriptionList::new()
                            .bordered(false)
                            .columns(1)
                            .item("Varenummer", item_number.clone(), 1)
                            .item(SYSTEM_QUANTITY, system_quantity.clone(), 1),
                    )
                    .when_some(pick_count, |this, pick_count| {
                        this.child(location_counts(
                            "Lager",
                            [("Plukklokasjon", pick_count)].into_iter(),
                        ))
                    })
                    .when(product.overflow_len() > 0, |this| {
                        this.child(overflow_counts(
                            &product,
                            &shown,
                            &input,
                            &on_remove_overflow,
                        ))
                    })
                    .when(!other_listed.is_empty(), |this| {
                        this.child(listed_locations(&other_listed, &on_pick_listed))
                    })
                    .child(
                        Field::new()
                            .label("Lokasjon")
                            .child(Input::new(&location).id("location"))
                            .when(offers_move, |this| {
                                let moves_pick_location = moves_pick_location.clone();
                                this.child(
                                    Checkbox::new("move-pick-location")
                                        .label("Erstatt plukklokasjon")
                                        .small()
                                        .checked(moves)
                                        .on_click(move |checked, window, _| {
                                            moves_pick_location.set(*checked);
                                            window.refresh();
                                        }),
                                )
                            }),
                    )
                    .child(
                        Field::new()
                            .label("Talt antall")
                            .child(Input::new(&input).id("count"))
                            .when_some(earlier, |this, earlier| {
                                this.description(format!(
                                    "Allerede talt {earlier} her. Enter legger til."
                                ))
                            })
                            .when_some(expected, |this, expected| {
                                this.description(format!(
                                    "Forventet {expected} her, med det som er talt i buffer."
                                ))
                            }),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .gap_3()
                    // Apart from the saves, at the leading edge: it ends the
                    // count rather than recording one.
                    .child(mark_counted_button)
                    // A spacer, not an auto margin: the footer is
                    // `justify_end`, and GPUI's layout gives the free space
                    // to both, which pushes the saves out past the dialog.
                    .child(div().flex_1())
                    // `DialogClose` fills its container; this keeps Avbryt
                    // as wide as its label, like the button beside it. A
                    // ghost button would take the faint ring; beside the
                    // solid buttons it takes theirs, so focus looks the
                    // same wherever it lands in the row.
                    .child(
                        div()
                            .flex_none()
                            .child(DialogClose::new().trigger(|button| {
                                Button::from(button)
                                    .ghost()
                                    .label("Avbryt")
                                    .with_focus_ring(FocusRing::Solid)
                            })),
                    )
                    .map(|footer| match earlier {
                        None => footer.child(
                            save_button("save-count", "Lagre")
                                .primary()
                                .on_click(on_click(Save::Replace)),
                        ),
                        Some(_) => footer
                            .child(
                                save_button("replace-count", "Erstatt")
                                    .outline()
                                    .on_click(on_click(Save::Replace)),
                            )
                            .child(
                                save_button("add-count", "Legg til")
                                    .primary()
                                    .on_click(on_click(Save::Add)),
                            ),
                    }),
            )
            .dialog_frame(cx)
            // Catalyst's `lg` dialog. Never wider than the window, less a
            // margin; the dialog sees to that itself.
            .w(Spacing(128.).to_pixels(window.rem_size()))
    });
}

/// A titled list of locations, each beside what was counted there.
fn location_counts<'a>(
    title: &'static str,
    counts: impl Iterator<Item = (&'a str, i64)>,
) -> impl IntoElement {
    Field::new()
        .label(title)
        .child(
            DescriptionList::new()
                .bordered(false)
                .columns(1)
                .children(counts.map(|(location, quantity)| DescriptionItem::Item {
                    label: or_dash(location).into(),
                    value: SharedString::from(quantity.to_string()).into(),
                    span: 1,
                })),
        )
}

/// The buffer locations counted at, each beside its count and a button that
/// removes it. Removing one shows the product as it now stands in `shown`,
/// and puts focus back in the quantity field, as the button is gone.
fn overflow_counts(
    product: &Product,
    shown: &Rc<RefCell<Product>>,
    input: &Entity<InputState>,
    on_remove: &RemoveCallback,
) -> impl IntoElement {
    Field::new()
        .label("Buffer")
        .child(DescriptionList::new().bordered(false).columns(1).children(
            product.overflow_counts().map(|(location, quantity)| {
                let remove = {
                    let (shown, input, on_remove) =
                        (shown.clone(), input.clone(), on_remove.clone());
                    let location = location.to_string();
                    move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        if let Some(product) = on_remove(&location, window, cx) {
                            *shown.borrow_mut() = product;
                        }
                        input.update(cx, |input, cx| input.focus(window, cx));
                        window.refresh();
                    }
                };
                let label = or_dash(location);
                DescriptionItem::Item {
                    label: label.clone().into(),
                    value: h_flex()
                        .justify_between()
                        .gap_2()
                        .child(quantity.to_string())
                        .child(
                            Button::new(format!("remove-overflow:{location}"))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .accessibility_label(format!("Fjern tellingen på {label}"))
                                .tooltip("Fjern tellingen")
                                .on_click(remove),
                        )
                        .into_any_element()
                        .into(),
                    span: 1,
                }
            }),
        ))
}

/// The locations the stock list also listed the product at, each a button
/// that makes it the pick location instead of the one picked at import.
fn listed_locations(locations: &[SharedString], on_pick: &PickCallback) -> impl IntoElement {
    Field::new()
        .label("Også oppført på")
        .description(
            "Varelisten har varen på flere lokasjoner. Velg en for å gjøre den til plukklokasjon.",
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .children(locations.iter().map(|location| {
                    let on_pick = on_pick.clone();
                    let picked = location.clone();
                    Button::new(format!("pick-listed-location:{location}"))
                        .outline()
                        .small()
                        .icon(IconName::ArrowRightLeft)
                        .label(or_dash(location))
                        .on_click(move |_, window, cx| on_pick(&picked, window, cx))
                })),
        )
}

/// A dash rather than an empty value, for a product the list leaves blank.
fn or_dash(text: &str) -> SharedString {
    match text {
        "" => "–".into(),
        text => text.to_string().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_whole_quantities_only() {
        assert_eq!(parse_quantity("12"), Some(12));
        assert_eq!(parse_quantity(" 0 "), Some(0));
        assert_eq!(parse_quantity(""), None);
        // A scanned barcode can be longer than any quantity.
        assert_eq!(parse_quantity("99999999999999999999"), None);
    }
}
