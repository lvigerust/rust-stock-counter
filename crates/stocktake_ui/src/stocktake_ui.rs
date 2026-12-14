//! The counting window: importing a stock list, counting it and exporting
//! the result, or going on from a result exported before.
//!
//! This crate is one feature, kept together: the model that keeps the counts,
//! the view that owns the workflow, the table and dialogs it opens, and the
//! small components that only make sense with stocktake words in them. Its
//! public seam is [`init`], the actions, and [`StocktakeView`]; the shell
//! needs nothing else.
//!
//! | Module           | Owns                                                   |
//! | ---------------- | ------------------------------------------------------ |
//! | `session`        | The stocktake in progress and saving it (the model)    |
//! | `stocktake_view` | The workflow: focus, commands, files, the layout       |
//! | `product_table`  | How the stock list renders as rows                     |
//! | `count_dialog`   | Counting one product, and what a quantity is           |
//! | `settings`       | The settings both windows read, saved as they change   |
//! | `settings_window`| The settings window                                    |
//! | `welcome`        | The screen before any stock list is imported           |
//! | `count_status`   | A product's uncounted/partly counted/counted marker    |
//! | `path_display`   | Showing file paths to the counter                      |

mod count_dialog;
mod count_status;
mod path_display;
mod product_table;
mod session;
mod settings;
mod settings_window;
mod stocktake_view;
mod welcome;

use gpui_kit::{App, KeyBinding, actions};

pub use stocktake_view::StocktakeView;

actions!(
    stocktake,
    [
        /// Replaces the stock list, starting a new stocktake.
        ImportStockList,
        /// Starts a stocktake from a counted stock list exported before, to
        /// go on counting where it left off.
        ImportCountedStockList,
        /// Writes the counted stock list to an Excel file.
        ExportStocktake,
        /// Moves focus to the search field, ready for a scan.
        FocusSearch,
        /// Moves focus to the next control, skipping the table.
        FocusNext,
        /// Moves focus to the previous control, skipping the table.
        FocusPrevious,
        /// Hides the sidebar, or shows it again.
        ToggleSidebar,
        /// Shows the stock list for counting.
        ShowCounting,
        /// Shows the products whose counted quantity differs from the
        /// system quantity.
        ShowDifferences,
        /// Opens the settings window, or brings it to the front.
        OpenSettings,
        /// Closes the settings window.
        CloseSettings
    ]
);

/// The application's name, in the menu bar and the window's title. It must
/// match `CFBundleName` in the shell's `Info.plist`.
pub const APP_NAME: &str = "Scala Bad";

/// Key context of the whole window.
const CONTEXT: &str = "Stocktake";

/// Key context of the settings window.
const SETTINGS_CONTEXT: &str = "StocktakeSettings";

/// Registers the feature's key bindings. Call once at startup, after
/// `gpui_kit::init`.
pub fn init(cx: &mut App) {
    cx.bind_keys([
        // `secondary` is Cmd on macOS and Ctrl elsewhere.
        KeyBinding::new("secondary-o", ImportStockList, Some(CONTEXT)),
        KeyBinding::new("secondary-e", ExportStocktake, Some(CONTEXT)),
        KeyBinding::new("secondary-f", FocusSearch, Some(CONTEXT)),
        // The shortcut editors use for showing and hiding a sidebar.
        KeyBinding::new("secondary-b", ToggleSidebar, Some(CONTEXT)),
        KeyBinding::new("secondary-1", ShowCounting, Some(CONTEXT)),
        KeyBinding::new("secondary-2", ShowDifferences, Some(CONTEXT)),
        // In both windows: from the settings window it brings it forward.
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-w", CloseSettings, Some(SETTINGS_CONTEXT)),
        KeyBinding::new("escape", CloseSettings, Some(SETTINGS_CONTEXT)),
        // The table binds Tab to moving between columns, which traps focus in
        // it. These replace that, and also take precedence over the window's
        // own Tab handling so focus can skip the table.
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some("DataTable")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("DataTable")),
    ]);
}
