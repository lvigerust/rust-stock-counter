//! UI integration tests: the real view in a headless window, driven by
//! keys and clicks the way a counter at the scanner drives it.

use std::path::{Path, PathBuf};

use gpui_kit::component::Root;
use gpui_kit::component::table::TableDelegate as _;
use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{Action as _, AnyWindowHandle, ClipboardItem, TestAppContext, px, size};
use stocktake::{Product, Stocktake};

use super::*;

/// The first product's barcode and system quantity.
const BURANO: (&str, &str) = ("7043811520629", "49");
/// The second product's barcode and system quantity.
const VENETO: (&str, &str) = ("7043811507668", "3");

/// The third product's item number: it has no barcode, and the business
/// system says there are none of it.
const COMO: &str = "202559";

fn stocktake() -> Stocktake {
    Stocktake::new(vec![
        Product::new("152062", "Burano 120 Sort", "C4-7", BURANO.0, 49),
        Product::new("150766", "Veneto 90", "D3-1", VENETO.0, 3),
        Product::new(COMO, "Como Fronter 60 - Lys Macchiato", "A1", "", 0)
            .with_description("Como Standard - Ramtre"),
    ])
}

/// A store path of its own for each test, in a directory that starts empty.
fn store_path(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("stocktake-ui-{test}-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    dir.join("varetelling.json")
}

/// Drives the window like a counter at the keyboard. Each step is its own
/// update, so subscriptions and deferred focus run before the next step.
struct Counter<'a> {
    cx: &'a mut TestAppContext,
    window: AnyWindowHandle,
    view: Entity<StocktakeView>,
}

impl<'a> Counter<'a> {
    /// Opens the window on whatever is saved at `store_path`.
    fn open(cx: &'a mut TestAppContext, store_path: PathBuf) -> Self {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::init(cx);
        });
        let mut view = None;
        let window = cx.open_window(size(px(1040.), px(720.)), |window, cx| {
            let stocktake_view =
                cx.new(|cx| StocktakeView::with_store_path(store_path, window, cx));
            view = Some(stocktake_view.clone());
            Root::new(stocktake_view, window, cx)
        });
        cx.run_until_parked();
        Self {
            cx,
            window: window.into(),
            view: view.unwrap(),
        }
    }

    /// Opens the window on a stocktake saved before, as when the app is
    /// reopened mid-count.
    fn resume(cx: &'a mut TestAppContext, test: &str) -> Self {
        let path = store_path(test);
        store::save(&path, &stocktake()).unwrap();
        Self::open(cx, path)
    }

    fn press(&mut self, key: &str) {
        self.step(|window, cx| window.press(key, cx));
    }

    /// Types at the focus, the way the scanner does, without Enter.
    fn input(&mut self, text: &str) {
        self.step(|window, cx| window.input(text, cx));
    }

    /// Pastes `text` at the focus, as Cmd-V does.
    fn paste(&mut self, text: &str) {
        self.cx
            .write_to_clipboard(ClipboardItem::new_string(text.to_string()));
        self.press("secondary-v");
    }

    fn click(&mut self, id: &'static str) {
        self.find(id);
        self.step(|window, cx| window.click(id, cx));
    }

    /// Presses Tab until `id` has focus, or fails after a full round: the
    /// stops before it depend on what the dialog offers.
    fn tab_to(&mut self, id: &'static str) {
        for _ in 0..8 {
            self.press("tab");
            if self.is_focused(id) {
                return;
            }
        }
        panic!("Tab never reached {id}");
    }

    /// How many rows the stock list's table shows.
    fn rows(&mut self) -> usize {
        self.cx.read(|cx| {
            let table = &self.view.read(cx).open.as_ref().unwrap().table;
            table.read(cx).delegate().rows_count(cx)
        })
    }

    /// The state of the product with `item_number`, as the session holds it.
    fn state(&mut self, item_number: &str) -> stocktake::CountState {
        self.cx.read(|cx| {
            let session = self.view.read(cx).open.as_ref().unwrap().session.read(cx);
            let stocktake = session.stocktake();
            let id = stocktake.product_matching_exactly(item_number).unwrap();
            stocktake.product(id).count_state()
        })
    }

    /// The pick location of the product with `item_number`.
    fn location(&mut self, item_number: &str) -> String {
        self.cx.read(|cx| {
            let session = self.view.read(cx).open.as_ref().unwrap().session.read(cx);
            let stocktake = session.stocktake();
            let id = stocktake.product_matching_exactly(item_number).unwrap();
            stocktake.product(id).location().to_string()
        })
    }

    fn step(&mut self, f: impl FnOnce(&mut Window, &mut App)) {
        self.cx
            .update_window(self.window, |_, window, cx| f(window, cx))
            .unwrap();
        self.cx.run_until_parked();
    }

    fn find(&mut self, id: &'static str) -> Option<ElementSnapshot> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window.try_find(id)
            })
            .unwrap()
    }

    fn is_focused(&mut self, id: &'static str) -> bool {
        self.find(id).and_then(|element| element.focused()) == Some(true)
    }

    fn value(&mut self, id: &'static str) -> Option<String> {
        self.find(id)
            .and_then(|element| element.value().map(str::to_string))
    }

    /// Whether the window itself has focus, rather than a control in it.
    fn view_is_focused(&mut self) -> bool {
        let view = self.view.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                view.read(cx).focus_handle.is_focused(window)
            })
            .unwrap()
    }

    /// The counted quantity of the product with `barcode`, as the session
    /// holds it.
    fn counted(&mut self, barcode: &str) -> Option<i64> {
        self.cx.read(|cx| {
            let session = self.view.read(cx).open.as_ref().unwrap().session.read(cx);
            let stocktake = session.stocktake();
            let id = stocktake.product_with_barcode(barcode).unwrap();
            stocktake.product(id).counted_quantity()
        })
    }
}

#[gpui_kit::test]
fn a_scan_counts_the_product_and_saves_it(cx: &mut TestAppContext) {
    let path = store_path("scan");
    store::save(&path, &stocktake()).unwrap();
    let mut counter = Counter::open(cx, path.clone());

    // Reopening resumes the stocktake, ready for a scan.
    assert!(counter.is_focused("search"));
    counter.input(BURANO.0);
    counter.press("enter");

    // The count dialog opens with an empty quantity, ready for typing.
    assert!(counter.is_focused("count"));
    assert_eq!(counter.value("count").as_deref(), Some(""));
    counter.input("47");
    counter.press("enter");

    assert!(counter.find("count").is_none());
    assert_eq!(counter.counted(BURANO.0), Some(47));
    // Saved at once, and back in an empty search for the next scan.
    let saved = store::load(&path).unwrap().unwrap();
    let id = saved.product_with_barcode(BURANO.0).unwrap();
    assert_eq!(saved.product(id).counted_quantity(), Some(47));
    assert!(counter.is_focused("search"));
    assert_eq!(counter.value("search").as_deref(), Some(""));

    // Counting it again starts empty too, and Enter alone saves nothing.
    counter.input(BURANO.0);
    counter.press("enter");
    assert_eq!(counter.value("count").as_deref(), Some(""));
    counter.press("enter");
    assert!(counter.is_focused("count"));
    assert_eq!(counter.counted(BURANO.0), Some(47));
}

#[gpui_kit::test]
fn counts_at_overflow_locations_add_up(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "overflow");
    /// Counts Burano at `location` (the pick location if `None`), saved
    /// with Enter or the button `save`.
    fn count(counter: &mut Counter, location: Option<&str>, quantity: &str, save: &'static str) {
        counter.input(BURANO.0);
        counter.press("enter");
        assert!(counter.is_focused("count"));
        if let Some(location) = location {
            counter.press("shift-tab");
            assert!(counter.is_focused("location"));
            counter.press("secondary-a");
            counter.input(location);
            counter.press("tab");
            // Past Erstatt plukklokasjon, left unchecked.
            assert!(counter.is_focused("move-pick-location"));
            counter.press("tab");
        }
        counter.input(quantity);
        // The dialog slides in, so its buttons are reached from the keyboard
        // rather than clicked where they were a frame ago.
        if save == "enter" {
            counter.press("enter");
        } else {
            counter.tab_to(save);
            counter.press("space");
        }
        assert!(counter.find("count").is_none());
    }

    // The location starts as the pick location, so a plain count lands there.
    counter.input(BURANO.0);
    counter.press("enter");
    assert_eq!(counter.value("location").as_deref(), Some("C4-7"));
    counter.press("escape");
    count(&mut counter, None, "40", "enter");
    assert_eq!(counter.counted(BURANO.0), Some(40));

    // Units found at an overflow location add to the total.
    count(&mut counter, Some("d2-1"), "6", "enter");
    assert_eq!(counter.counted(BURANO.0), Some(46));

    // At a location already counted, Enter adds to that location's count…
    count(&mut counter, Some("D2-1"), "2", "enter");
    assert_eq!(counter.counted(BURANO.0), Some(48));
    // …and Erstatt replaces it: zero removes the overflow location.
    count(&mut counter, Some("D2-1"), "0", "replace-count");
    assert_eq!(counter.counted(BURANO.0), Some(40));
    count(&mut counter, None, "39", "replace-count");
    assert_eq!(counter.counted(BURANO.0), Some(39));
    count(&mut counter, None, "1", "add-count");
    assert_eq!(counter.counted(BURANO.0), Some(40));
}

#[gpui_kit::test]
fn a_buffer_count_can_be_removed_from_the_dialog(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "remove-overflow");
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("40");
    counter.press("enter");
    // Six counted at the wrong buffer location.
    counter.input(BURANO.0);
    counter.press("enter");
    counter.press("shift-tab");
    counter.press("secondary-a");
    counter.input("D2-1");
    counter.press("tab");
    counter.press("tab");
    counter.input("6");
    counter.press("enter");
    assert_eq!(counter.counted(BURANO.0), Some(46));

    // Its × removes it, without retyping the location, and the dialog
    // stays open with focus back in the quantity.
    counter.input(BURANO.0);
    counter.press("enter");
    assert!(counter.find("remove-overflow:D2-1").is_some());
    for _ in 0..4 {
        counter.press("shift-tab");
        if counter.is_focused("remove-overflow:D2-1") {
            break;
        }
    }
    assert!(counter.is_focused("remove-overflow:D2-1"));
    counter.press("space");
    assert_eq!(counter.counted(BURANO.0), Some(40));
    assert!(counter.find("remove-overflow:D2-1").is_none());
    assert!(counter.is_focused("count"));

    // The count goes on at the right location.
    counter.press("shift-tab");
    counter.press("secondary-a");
    counter.input("D2-2");
    counter.press("tab");
    counter.press("tab");
    counter.input("6");
    counter.press("enter");
    assert!(counter.find("count").is_none());
    assert_eq!(counter.counted(BURANO.0), Some(46));
}

#[gpui_kit::test]
fn a_count_can_move_the_pick_location(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "move-pick");
    let location = |counter: &mut Counter| {
        counter.cx.read(|cx| {
            let session = counter
                .view
                .read(cx)
                .open
                .as_ref()
                .unwrap()
                .session
                .read(cx);
            let stocktake = session.stocktake();
            let id = stocktake.product_with_barcode(VENETO.0).unwrap();
            stocktake.product(id).location().to_string()
        })
    };
    counter.input(VENETO.0);
    counter.press("enter");
    counter.press("shift-tab");
    assert!(counter.find("move-pick-location").is_none());

    // Another location offers to replace the pick location; the pick
    // location again, typed loosely, doesn't.
    counter.press("secondary-a");
    counter.input("e5");
    assert!(counter.find("move-pick-location").is_some());
    counter.press("secondary-a");
    counter.input(" d3-1");
    assert!(counter.find("move-pick-location").is_none());

    counter.press("secondary-a");
    counter.input("E5");
    counter.press("tab");
    assert!(counter.is_focused("move-pick-location"));
    counter.press("space");
    counter.press("tab");
    counter.input("3");
    counter.press("enter");
    assert!(counter.find("count").is_none());
    assert_eq!(location(&mut counter), "E5");
    assert_eq!(counter.counted(VENETO.0), Some(3));

    // A counted pick location can still be replaced, and its count moves
    // with it: Enter adds to it there.
    counter.input(VENETO.0);
    counter.press("enter");
    assert_eq!(counter.value("location").as_deref(), Some("E5"));
    counter.press("shift-tab");
    counter.press("secondary-a");
    counter.input("F1");
    assert!(counter.find("add-count").is_none());
    counter.press("tab");
    assert!(counter.is_focused("move-pick-location"));
    counter.press("space");
    assert!(counter.find("add-count").is_some());
    counter.press("tab");
    counter.input("2");
    counter.press("enter");
    assert_eq!(location(&mut counter), "F1");
    assert_eq!(counter.counted(VENETO.0), Some(5));
}

#[gpui_kit::test]
fn a_scan_into_the_count_dialog_counts_the_scanned_product_next(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "rescan");
    counter.input(BURANO.0);
    counter.press("enter");
    assert!(counter.is_focused("count"));

    // The counter scans the next product without confirming this one.
    counter.input(VENETO.0);
    counter.press("enter");

    // Nothing is saved for the first, and the second is up for counting.
    assert_eq!(counter.counted(BURANO.0), None);
    assert!(counter.is_focused("count"));
    assert_eq!(counter.value("count").as_deref(), Some(""));
    counter.input(VENETO.1);
    counter.press("enter");
    assert_eq!(counter.counted(VENETO.0), Some(3));
}

#[gpui_kit::test]
fn cancelling_a_count_saves_nothing(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "cancel");
    counter.input(VENETO.0);
    counter.press("enter");
    counter.input("12");
    counter.press("escape");

    assert!(counter.find("count").is_none());
    assert_eq!(counter.counted(VENETO.0), None);
    assert!(counter.is_focused("search"));
    assert_eq!(counter.value("search").as_deref(), Some(""));
}

#[gpui_kit::test]
fn importing_a_stock_list_starts_a_saved_stocktake(cx: &mut TestAppContext) {
    let store = store_path("import");
    let dir = store.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();

    // A stock list shaped like the business system's export, and a workbook that isn't one.
    let stock_list = dir.join("Vareliste.xlsx");
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let sheet = workbook.add_worksheet();
    let header = [
        "VareNR",
        "ProduktDesc1",
        "PrdEAN",
        "Lokasjon",
        "FysiskPaaLager",
    ];
    for (col, name) in (0u16..).zip(header) {
        sheet.write_string(0, col, name).unwrap();
    }
    sheet.write_string(1, 0, "152062").unwrap();
    sheet.write_string(1, 1, "Burano 120 Sort").unwrap();
    sheet.write_string(1, 2, BURANO.0).unwrap();
    sheet.write_string(1, 3, "C4-7").unwrap();
    sheet.write_number(1, 4, 49.).unwrap();
    workbook.save(&stock_list).unwrap();
    let other = dir.join("Annet.xlsx");
    let mut workbook = rust_xlsxwriter::Workbook::new();
    workbook.add_worksheet().write_string(0, 0, "Navn").unwrap();
    workbook.save(&other).unwrap();

    let mut counter = Counter::open(cx, store.clone());
    let view = counter.view.clone();
    let import = |counter: &mut Counter, path: &Path| {
        let path = path.to_path_buf();
        counter.step(|window, cx| {
            view.update(cx, |view, cx| {
                view.import_stock_list(ImportSource::File(path), window, cx)
            })
        });
    };

    // A file without the export's columns is turned away.
    import(&mut counter, &other);
    assert!(counter.find("search").is_none());
    assert_eq!(store::load(&store).unwrap(), None);

    // The export opens for counting, already saved and remembered.
    counter.press("escape");
    import(&mut counter, &stock_list);
    assert!(counter.is_focused("search"));
    assert_eq!(counter.counted(BURANO.0), None);
    assert_eq!(store::load(&store).unwrap().unwrap().len(), 1);
    let recent = recent::load(&recent::path_beside(&store)).unwrap();
    assert_eq!(recent.iter().next(), Some(stock_list.as_path()));
}

#[gpui_kit::test]
fn importing_a_counted_stock_list_goes_on_from_it(cx: &mut TestAppContext) {
    let store = store_path("import-counted");
    let dir = store.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();

    // What an earlier stocktake exported: Burano counted and marked,
    // Veneto partly counted, Como not counted.
    let mut earlier = stocktake();
    let burano = earlier.product_matching_exactly(BURANO.0).unwrap();
    let veneto = earlier.product_matching_exactly(VENETO.0).unwrap();
    earlier.set_count(burano, "C4-7", 47);
    earlier.set_counted(burano, true);
    earlier.set_count(veneto, "E1", 2);
    let exported = dir.join("Varetelling.xlsx");
    stocktake::export::write(&earlier, stocktake::export::Rows::All, &exported).unwrap();

    let mut counter = Counter::open(cx, store.clone());
    let view = counter.view.clone();
    counter.step(|window, cx| {
        view.update(cx, |view, cx| {
            view.import_counted_stock_list(ImportSource::File(exported.clone()), window, cx)
        })
    });

    assert!(counter.is_focused("search"));
    assert_eq!(counter.state("152062"), stocktake::CountState::Counted);
    assert_eq!(
        counter.state("150766"),
        stocktake::CountState::PartlyCounted
    );
    assert_eq!(counter.state(COMO), stocktake::CountState::Uncounted);
    assert_eq!(counter.counted(BURANO.0), Some(47));
    // Saved at once, but not among the recent stock lists, which open
    // afresh.
    let saved = store::load(&store).unwrap().unwrap();
    let id = saved.product_matching_exactly(BURANO.0).unwrap();
    assert_eq!(saved.product(id).counted_quantity(), Some(47));
    let recent = recent::load(&recent::path_beside(&store)).unwrap();
    assert_eq!(recent.iter().next(), None);
}

#[gpui_kit::test]
fn the_discard_alert_cancels_and_confirms_with_its_buttons(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "discard-alert");
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("47");
    counter.press("enter");

    let missing = store_path("discard-alert").with_file_name("Borte.xlsx");
    let view = counter.view.clone();
    let import = |counter: &mut Counter| {
        let path = missing.clone();
        counter.step(|window, cx| {
            view.update(cx, |view, cx| {
                view.import_stock_list(ImportSource::File(path), window, cx)
            })
        });
    };
    let tried = |counter: &mut Counter| {
        counter
            .cx
            .read(|cx| counter.view.read(cx).unavailable.contains(&missing))
    };

    // The alert slides in, so its buttons are reached from the keyboard
    // rather than clicked where they were a frame ago.
    let press = |counter: &mut Counter, button: &'static str| {
        counter.tab_to(button);
        counter.press("space");
    };

    // Avbryt leaves the stocktake as it was, without trying the file.
    import(&mut counter);
    press(&mut counter, "close");
    assert!(counter.find("alert-confirm").is_none());
    assert!(!tried(&mut counter));
    assert_eq!(counter.counted(BURANO.0), Some(47));

    // Confirming goes on to read it; it's missing, which the next alert says.
    import(&mut counter);
    press(&mut counter, "alert-confirm");
    assert!(tried(&mut counter));
    press(&mut counter, "alert-confirm");
    assert!(counter.find("alert-confirm").is_none());
}

#[gpui_kit::test]
fn clearing_the_stocktake_asks_first(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "clear-alert");
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("47");
    counter.press("enter");
    // Not store_path, which would delete what resume saved.
    let store = std::env::temp_dir()
        .join(format!("stocktake-ui-clear-alert-{}", std::process::id()))
        .join("varetelling.json");

    // The alert slides in, so its buttons are reached from the keyboard.
    let press = |counter: &mut Counter, button: &'static str| {
        counter.tab_to(button);
        counter.press("space");
    };
    let open = |counter: &mut Counter| counter.cx.read(|cx| counter.view.read(cx).open.is_some());

    // Avbryt keeps the stocktake, on screen and on disk.
    counter.click("discard-stocktake");
    press(&mut counter, "close");
    assert!(counter.find("alert-confirm").is_none());
    assert!(open(&mut counter));
    assert_eq!(counter.counted(BURANO.0), Some(47));
    assert!(store::load(&store).unwrap().is_some());

    // Confirming deletes it.
    counter.click("discard-stocktake");
    press(&mut counter, "alert-confirm");
    assert!(counter.find("alert-confirm").is_none());
    assert!(!open(&mut counter));
    assert!(store::load(&store).unwrap().is_none());
}

#[gpui_kit::test]
fn the_export_alert_offers_to_leave_out_the_uncounted(cx: &mut TestAppContext) {
    use calamine::{Reader as _, open_workbook_auto};

    let mut counter = Counter::resume(cx, "export-counted");
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("47");
    counter.press("enter");
    counter.input(BURANO.0);
    counter.press("enter");
    counter.tab_to("mark-counted");
    counter.press("space");

    let view = counter.view.clone();
    counter.step(|window, cx| view.update(cx, |view, cx| view.export_stocktake(window, cx)));
    counter.tab_to("alert-alternative");
    counter.press("space");
    assert!(counter.find("alert-confirm").is_none());

    // A name typed without the extension gets it.
    let dir = store_path("export-counted-file").with_file_name("");
    std::fs::create_dir_all(&dir).unwrap();
    counter
        .cx
        .simulate_new_path_selection(|_| Some(dir.join("Telling")));
    counter.cx.run_until_parked();

    let mut workbook = open_workbook_auto(dir.join("Telling.xlsx")).unwrap();
    let counts = workbook.worksheet_range_at(0).unwrap().unwrap();
    let names: Vec<String> = counts
        .rows()
        .skip(1)
        .map(|row| row[2].to_string())
        .collect();
    assert_eq!(names, ["Burano 120 Sort"]);
}

/// Remembers `stock_lists` as the recent ones beside `store`.
fn remember(store: &Path, stock_lists: &[&Path]) {
    let mut recent = RecentStockLists::default();
    for stock_list in stock_lists.iter().rev() {
        recent.add(stock_list.to_path_buf());
    }
    recent::save(&recent::path_beside(store), &recent).unwrap();
}

#[gpui_kit::test]
fn tab_reaches_the_welcome_buttons(cx: &mut TestAppContext) {
    let path = store_path("welcome");
    let stock_list = path.with_file_name("Vareliste.xlsx");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&stock_list, "").unwrap();
    remember(&path, &[&stock_list]);
    let id: &'static str = format!("open-recent:{}", stock_list.display()).leak();
    let mut counter = Counter::open(cx, path);

    counter.press("tab");
    assert!(counter.is_focused("import-first"));
    counter.press("tab");
    assert!(counter.is_focused("import-counted"));
    counter.press("tab");
    assert!(counter.is_focused(id));
}

#[gpui_kit::test]
fn a_missing_recent_stock_list_is_kept_but_cannot_be_opened(cx: &mut TestAppContext) {
    let path = store_path("welcome-missing");
    let stock_list = path.with_file_name("Vareliste.xlsx");
    remember(&path, &[&stock_list]);
    let id: &'static str = format!("open-recent:{}", stock_list.display()).leak();
    let mut counter = Counter::open(cx, path.clone());

    // Listed, but Tab passes it by, and it stays remembered.
    assert!(counter.find(id).is_some());
    counter.press("tab");
    counter.press("tab");
    counter.press("tab");
    assert!(!counter.is_focused(id));
    let recent = recent::load(&recent::path_beside(&path)).unwrap();
    assert_eq!(recent.iter().next(), Some(stock_list.as_path()));

    // Back where it was, it can be opened once the window is looked at again.
    std::fs::write(&stock_list, "").unwrap();
    let view = counter.view.clone();
    counter.step(|_, cx| view.update(cx, |view, cx| view.check_recent(cx)));
    assert!(counter.is_focused("import-first"));
    counter.press("tab");
    assert!(counter.is_focused("import-counted"));
    counter.press("tab");
    assert!(counter.is_focused(id));
}

#[gpui_kit::test]
fn hides_and_shows_the_sidebar(cx: &mut TestAppContext) {
    let mut counter = Counter::open(cx, store_path("sidebar"));

    // Without a stocktake there's no sidebar, and no way to show it.
    assert!(counter.find("hide-sidebar").is_none());
    counter.click("show-sidebar");
    assert!(counter.find("hide-sidebar").is_none());
    counter.press("secondary-b");
    assert!(counter.find("hide-sidebar").is_none());

    // With one, the sidebar comes, and the window keeps focus.
    let view = counter.view.clone();
    counter.step(|window, cx| {
        view.update(cx, |view, cx| {
            let session = cx.new(|_| Session::new(stocktake(), view.store_path.clone()));
            view.open_stocktake(session, window, cx);
            view.focus_handle.focus(window, cx);
        })
    });

    // Each state offers only the way to the other: hiding from the
    // sidebar's bar, showing from the main pane's.
    let shown = |counter: &mut Counter| {
        let hide = counter.find("hide-sidebar").is_some();
        let show = counter.find("show-sidebar").is_some();
        assert_ne!(hide, show);
        hide
    };

    assert!(shown(&mut counter));
    counter.click("hide-sidebar");
    assert!(!shown(&mut counter));
    counter.click("show-sidebar");
    assert!(shown(&mut counter));

    // The shortcut does the same.
    counter.press("secondary-b");
    assert!(!shown(&mut counter));
    counter.press("secondary-b");
    assert!(shown(&mut counter));

    // From the keyboard, focus survives its button going away: the next
    // Tab reaches the twin in the other bar.
    counter.press("tab");
    assert!(counter.is_focused("hide-sidebar"));
    counter.press("space");
    assert!(!shown(&mut counter));
    counter.press("tab");
    assert!(counter.is_focused("show-sidebar"));
    counter.press("space");
    assert!(shown(&mut counter));
    counter.press("tab");
    assert!(counter.is_focused("hide-sidebar"));
}

#[gpui_kit::test]
fn tab_skips_lagre_while_it_is_disabled(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "tab-lagre");
    counter.input(BURANO.0);
    counter.press("enter");

    // With no quantity, Lagre is disabled, and a full round of Tab never
    // lands on it: the two fields and Avbryt are the only stops.
    for _ in 0..3 {
        counter.press("tab");
        assert!(!counter.is_focused("save-count"));
    }
    assert!(counter.is_focused("count"));
    // Nor does a round of Shift-Tab.
    for _ in 0..3 {
        counter.press("shift-tab");
        assert!(!counter.is_focused("save-count"));
    }
    assert!(counter.is_focused("count"));

    // A quantity enables it, and Tab reaches it again.
    counter.input("12");
    counter.press("tab");
    counter.press("tab");
    assert!(counter.is_focused("save-count"));
}

#[gpui_kit::test]
fn the_mode_menu_switches_what_the_window_shows(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "mode-menu");
    let mode = |counter: &mut Counter| counter.cx.read(|cx| counter.view.read(cx).mode);
    assert_eq!(mode(&mut counter), Mode::Counting);

    // Opened with a click and picked from the keyboard, the second item
    // shows the differences: its action reaches the view from the menu.
    counter.click("mode-menu");
    counter.press("down");
    counter.press("down");
    counter.press("enter");
    assert_eq!(mode(&mut counter), Mode::Differences);
    assert!(counter.find("search").is_none());

    // The shortcut goes back.
    counter.press("secondary-1");
    assert_eq!(mode(&mut counter), Mode::Counting);
    assert!(counter.find("search").is_some());

    // With the menu open, a shortcut moves its check, and it stays open.
    let checked = |counter: &mut Counter, id| counter.find(id).and_then(|item| item.checked());
    counter.click("mode-menu");
    assert_eq!(checked(&mut counter, "menu-item:Varetelling"), Some(true));
    assert_eq!(checked(&mut counter, "menu-item:Differanse"), Some(false));
    counter.press("secondary-2");
    assert_eq!(mode(&mut counter), Mode::Differences);
    assert_eq!(checked(&mut counter, "menu-item:Varetelling"), Some(false));
    assert_eq!(checked(&mut counter, "menu-item:Differanse"), Some(true));
}

#[gpui_kit::test]
fn the_differences_list_counted_products_that_differ(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "differences");
    let differences = |counter: &mut Counter| {
        counter.cx.read(|cx| {
            let table = &counter.view.read(cx).open.as_ref().unwrap().differences;
            table.read(cx).delegate().rows_count(cx)
        })
    };
    // Nothing is counted, so nothing differs yet.
    assert_eq!(differences(&mut counter), 0);

    // Burano counted short differs; Veneto counted as expected doesn't.
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("40");
    counter.press("enter");
    counter.input(VENETO.0);
    counter.press("enter");
    counter.input(VENETO.1);
    counter.press("enter");
    counter.press("secondary-2");
    assert_eq!(differences(&mut counter), 1);

    // Picking it counts it again, and focus returns to the window, as
    // there's no search to go back to. Once it matches, it's gone.
    counter.cx.update(|cx| {
        let table = counter
            .view
            .read(cx)
            .open
            .as_ref()
            .unwrap()
            .differences
            .clone();
        table.update(cx, |table, cx| table.set_selected_row(0, cx));
    });
    counter.cx.run_until_parked();
    assert!(counter.is_focused("count"));
    counter.input(BURANO.1);
    // Enter would add to the count already there; Erstatt replaces it.
    counter.tab_to("replace-count");
    counter.press("space");
    assert!(counter.find("count").is_none());
    assert_eq!(counter.counted(BURANO.0), Some(49));
    assert_eq!(differences(&mut counter), 0);
    assert!(counter.find("search").is_none());
    assert!(counter.view_is_focused());
}

#[gpui_kit::test]
fn switching_mode_moves_focus_off_the_search(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "mode-focus");
    assert!(counter.is_focused("search"));

    // The search goes away with the stock list. Focus returns to the window,
    // so the shortcut back still has somewhere to land.
    counter.press("secondary-2");
    assert!(counter.find("search").is_none());
    assert!(counter.view_is_focused());
    counter.press("secondary-1");
    assert!(counter.find("search").is_some());
}

#[gpui_kit::test]
fn the_columns_menu_hides_and_shows_columns(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "columns");
    let checked = |counter: &mut Counter, id| counter.find(id).and_then(|item| item.checked());
    let columns_count = |counter: &mut Counter| {
        counter.cx.read(|cx| {
            let table = &counter.view.read(cx).open.as_ref().unwrap().table;
            table.read(cx).delegate().columns_count(cx)
        })
    };
    assert!(counter.find("menu-item:Lokasjon").is_none());

    // Every column is listed, and shown but the overflow ones.
    counter.click("columns");
    for id in ["menu-item:Bufferlokasjon", "menu-item:Buffer"] {
        assert_eq!(checked(&mut counter, id), Some(false), "{id}");
    }
    for id in [
        "menu-item:Lokasjon",
        "menu-item:Varenummer",
        "menu-item:Produkt",
        "menu-item:I lagersystemet",
        "menu-item:Talt",
        "menu-item:Differanse",
        "menu-item:Status",
    ] {
        assert_eq!(checked(&mut counter, id), Some(true), "{id}");
    }
    assert_eq!(columns_count(&mut counter), 7);

    // Clicking one hides it, and the menu stays open with it unchecked.
    counter.click("menu-item:Varenummer");
    assert_eq!(columns_count(&mut counter), 6);
    assert_eq!(checked(&mut counter, "menu-item:Varenummer"), Some(false));

    // The product name always shows: picking it does nothing, and the menu
    // stays open.
    counter.click("menu-item:Produkt");
    assert_eq!(columns_count(&mut counter), 6);

    // Clicking the hidden column again shows it.
    counter.click("menu-item:Varenummer");
    assert_eq!(columns_count(&mut counter), 7);
    assert_eq!(checked(&mut counter, "menu-item:Varenummer"), Some(true));

    // Picked from the keyboard, a column still toggles, and the menu closes.
    // The menu is closed and opened again first, for a fresh selection.
    counter.click("columns");
    counter.click("columns");
    counter.press("down");
    counter.press("down");
    counter.press("enter");
    assert_eq!(columns_count(&mut counter), 6);
    assert!(counter.find("menu-item:Varenummer").is_none());
}

#[gpui_kit::test]
fn pasting_a_barcode_opens_its_count_dialog(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "paste-barcode");
    counter.paste(BURANO.0);

    // As a scan does, without Enter.
    assert!(counter.is_focused("count"));
    counter.input("47");
    counter.press("enter");
    assert_eq!(counter.counted(BURANO.0), Some(47));
    assert_eq!(counter.value("search").as_deref(), Some(""));
}

#[gpui_kit::test]
fn pasting_an_item_number_opens_its_count_dialog(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "paste-item-number");
    counter.paste(" 150766\n");

    assert!(counter.is_focused("count"));
}

#[gpui_kit::test]
fn pasting_part_of_a_number_only_searches(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "paste-part");
    counter.paste("15206");
    assert!(counter.find("count").is_none());
    assert!(counter.is_focused("search"));
    assert_eq!(counter.value("search").as_deref(), Some("15206"));

    // Completing it by hand isn't a paste, and waits for Enter as before.
    counter.input("2");
    assert!(counter.find("count").is_none());
    counter.press("enter");
    assert!(counter.is_focused("count"));
}

#[gpui_kit::test]
fn a_paste_into_typed_text_only_searches(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "paste-into-text");
    counter.input("15");
    counter.paste("2062");
    assert!(counter.find("count").is_none());
    assert_eq!(counter.value("search").as_deref(), Some("152062"));
}

#[gpui_kit::test]
fn pasting_waits_for_enter_when_the_setting_is_off(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "paste-off");
    let settings = counter
        .view
        .read_with(counter.cx, |view, _| view.settings.clone());
    counter
        .cx
        .update(|cx| settings.update(cx, |state, cx| state.set_open_count_on_paste(false, cx)));

    counter.paste(BURANO.0);
    assert!(counter.find("count").is_none());
    assert_eq!(counter.value("search").as_deref(), Some(BURANO.0));
    counter.press("enter");
    assert!(counter.is_focused("count"));
}

#[gpui_kit::test]
fn the_settings_window_turns_the_paste_off_and_remembers_it(cx: &mut TestAppContext) {
    let path = store_path("settings-window");
    store::save(&path, &stocktake()).unwrap();
    let mut counter = Counter::open(cx, path.clone());

    // Asking twice brings the same window forward.
    for _ in 0..2 {
        counter.step(|window, cx| window.dispatch_action(OpenSettings.boxed_clone(), cx));
    }
    let settings_window = counter
        .view
        .read_with(counter.cx, |view, _| view.settings_window)
        .expect("the settings window is open");
    assert_eq!(counter.cx.windows().len(), 2);

    counter
        .cx
        .update_window(settings_window, |_, window, cx| {
            window.render_frame(cx);
            window.click("open-count-on-paste", cx);
        })
        .unwrap();
    counter.cx.run_until_parked();

    let saved = settings::load(&settings::path_beside(&path)).unwrap();
    assert!(!saved.open_count_on_paste());
    counter.paste(BURANO.0);
    assert!(counter.find("count").is_none());

    // Escape closes it.
    counter
        .cx
        .update_window(settings_window, |_, window, cx| window.press("escape", cx))
        .unwrap();
    counter.cx.run_until_parked();
    assert_eq!(counter.cx.windows().len(), 1);
}

#[gpui_kit::test]
fn the_zero_stock_filter_hides_what_the_system_has_none_of(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "zero-stock");
    assert_eq!(counter.rows(), 3);

    // Off by default; checked, the product the system says is empty goes.
    assert_eq!(
        counter
            .find("hide-zero-stock")
            .and_then(|box_| box_.checked()),
        Some(false)
    );
    counter.click("hide-zero-stock");
    assert_eq!(counter.rows(), 2);
    counter.click("hide-zero-stock");
    assert_eq!(counter.rows(), 3);
}

#[gpui_kit::test]
fn only_talt_marks_a_product_counted(cx: &mut TestAppContext) {
    use stocktake::CountState;
    let mut counter = Counter::resume(cx, "mark-counted");

    // Nothing counted, the button is there but can't be pressed: Tab passes
    // it by.
    counter.input(BURANO.0);
    counter.press("enter");
    assert!(counter.find("mark-counted").is_some());
    counter.press("tab");
    assert!(!counter.is_focused("mark-counted"));
    counter.press("shift-tab");
    // Saving a count doesn't mark the product counted.
    counter.input(BURANO.1);
    counter.press("enter");
    assert_eq!(counter.state("152062"), CountState::PartlyCounted);

    // The button marks it counted and ends the count.
    counter.input(BURANO.0);
    counter.press("enter");
    counter.tab_to("mark-counted");
    counter.press("space");
    assert!(counter.find("count").is_none());
    assert_eq!(counter.state("152062"), CountState::Counted);
    assert!(counter.is_focused("search"));

    // Counting again leaves the mark alone; the same button removes it.
    counter.input(BURANO.0);
    counter.press("enter");
    counter.input("1");
    counter.tab_to("add-count");
    counter.press("space");
    assert_eq!(counter.counted(BURANO.0), Some(50));
    assert_eq!(counter.state("152062"), CountState::Counted);
    counter.input(BURANO.0);
    counter.press("enter");
    counter.tab_to("mark-counted");
    counter.press("space");
    assert_eq!(counter.state("152062"), CountState::PartlyCounted);
}

#[gpui_kit::test]
fn the_partly_counted_products_shown_are_marked_counted_together(cx: &mut TestAppContext) {
    use stocktake::CountState;
    let mut counter = Counter::resume(cx, "mark-shown-counted");
    // Nothing partly counted, nothing to mark.
    assert!(counter.find("mark-shown-counted").is_none());

    for (barcode, quantity) in [(BURANO.0, "40"), (VENETO.0, "2")] {
        counter.input(barcode);
        counter.press("enter");
        counter.input(quantity);
        counter.press("enter");
    }
    // Filtered to Delvis talt, as after a large count.
    counter.click("status-uncounted");
    assert_eq!(counter.rows(), 2);
    assert!(counter.find("mark-shown-counted").is_some());

    // The alert slides in, so its buttons are reached from the keyboard.
    let press = |counter: &mut Counter, button: &'static str| {
        counter.tab_to(button);
        counter.press("space");
    };

    // Avbryt marks nothing.
    counter.click("mark-shown-counted");
    press(&mut counter, "close");
    assert_eq!(counter.state("152062"), CountState::PartlyCounted);

    // Confirming marks both, and leaves the uncounted product alone.
    counter.click("mark-shown-counted");
    press(&mut counter, "alert-confirm");
    assert!(counter.find("alert-confirm").is_none());
    assert_eq!(counter.state("152062"), CountState::Counted);
    assert_eq!(counter.state("150766"), CountState::Counted);
    assert_eq!(counter.state(COMO), CountState::Uncounted);
    assert!(counter.find("mark-shown-counted").is_none());
    assert!(counter.is_focused("search"));
}

#[gpui_kit::test]
fn an_ambiguous_search_opens_nothing(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "ambiguous");
    // Both names and the description hold an "o".
    counter.input("o");
    counter.press("enter");
    assert!(counter.find("count").is_none());
    assert!(counter.is_focused("search"));
    assert_eq!(counter.value("search").as_deref(), Some("o"));
}

#[gpui_kit::test]
fn importing_a_duplicate_asks_for_its_pick_location(cx: &mut TestAppContext) {
    let store = store_path("import-duplicates");
    let dir = store.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();

    // Item number 1 on two lines, at two locations with the same stock.
    let stock_list = dir.join("Vareliste.xlsx");
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let sheet = workbook.add_worksheet();
    let header = [
        "VareNR",
        "ProduktDesc1",
        "ProduktDesc2",
        "PrdEAN",
        "Lokasjon",
        "FysiskPaaLager",
    ];
    for (col, name) in (0u16..).zip(header) {
        sheet.write_string(0, col, name).unwrap();
    }
    let rows = [
        ("1", "Como Fronter 60", "Ramtre", "", "A1", 16.),
        ("2", "Alene", "", BURANO.0, "B1", 2.),
        ("1", "Como Fronter 60", "Ramtre", "", "E2-8", 16.),
    ];
    for (row, (item, name, description, barcode, location, quantity)) in (1u32..).zip(rows) {
        sheet.write_string(row, 0, item).unwrap();
        sheet.write_string(row, 1, name).unwrap();
        sheet.write_string(row, 2, description).unwrap();
        sheet.write_string(row, 3, barcode).unwrap();
        sheet.write_string(row, 4, location).unwrap();
        sheet.write_number(row, 5, quantity).unwrap();
    }
    workbook.save(&stock_list).unwrap();

    let mut counter = Counter::open(cx, store.clone());
    let view = counter.view.clone();
    counter.step(|window, cx| {
        view.update(cx, |view, cx| {
            view.import_stock_list(ImportSource::File(stock_list), window, cx)
        })
    });

    // Nothing is imported until every duplicate has a location: the
    // button does nothing before one is picked.
    assert!(counter.find("search").is_none());
    counter.click("import-with-duplicates");
    assert!(counter.find("search").is_none());
    // The radios are reached through their group, as its second line.
    counter.step(|window, cx| {
        window.render_frame(cx);
        window.within("duplicate:1").click(1usize, cx);
    });
    let facts = format!(
        "{:?} / {:?}",
        counter.find("import-with-duplicates"),
        counter.find("duplicate:1"),
    );
    counter.click("import-with-duplicates");
    assert!(counter.is_focused("search"), "{facts}");
    assert_eq!(counter.location("1"), "E2-8");
    // The lines are one product, with the quantities added.
    assert_eq!(store::load(&store).unwrap().unwrap().len(), 2);

    // The choice can be undone from the count dialog, which offers the
    // other line's location.
    counter.input("1");
    counter.press("enter");
    assert!(counter.is_focused("count"));
    // Back past the location field to the other line's button.
    counter.press("shift-tab");
    counter.press("shift-tab");
    assert!(counter.is_focused("pick-listed-location:A1"));
    counter.press("space");
    assert!(counter.find("count").is_none());
    assert_eq!(counter.location("1"), "A1");
    assert!(counter.is_focused("search"));
}

#[gpui_kit::test]
fn the_count_dialog_keeps_its_buttons_inside_it(cx: &mut TestAppContext) {
    let mut counter = Counter::resume(cx, "footer");
    counter.input(BURANO.0);
    counter.press("enter");

    // The footer lines up with the fields above it: Talt at their leading
    // edge, Lagre at their trailing one.
    let field = counter.find("count").unwrap().bounds();
    let mark_counted = counter.find("mark-counted").unwrap().bounds();
    let save = counter.find("save-count").unwrap().bounds();
    assert_eq!(mark_counted.left(), field.left());
    assert_eq!(save.right(), field.right());
}
