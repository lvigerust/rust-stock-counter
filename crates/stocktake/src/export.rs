//! Writes the counted stock list for entering adjustments into the business
//! system, and reads it back so a stocktake can go on from it.

mod read;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike as _, Local, Utc};
use rust_xlsxwriter::{
    Color, ExcelDateTime, Format, FormatAlign, FormatBorder, Workbook, Worksheet, XlsxError,
};

use crate::stock_list::column;
use crate::{CountState, Product, Stocktake};

pub use read::{ReadError, read};

/// The name of the sheet with one row per product.
pub const COUNTS_SHEET: &str = "Varetelling";

/// The name of the sheet with one row per location of a product split
/// across locations.
pub const LOCATIONS_SHEET: &str = "Lokasjoner";

/// Heads the column with a product's counted quantity.
pub const COUNTED_QUANTITY: &str = "Talt antall";

/// Heads the column with a product's difference.
pub const DIFFERENCE: &str = "Differanse";

/// Heads the column with how far a product has been counted, so a
/// stocktake read back from the file knows which products were marked
/// counted.
pub const STATUS: &str = "Status";

/// Written in the status column for a product marked counted.
pub const COUNTED_MARK: &str = "Talt";

/// Written in the status column for a partly counted product.
pub const PARTLY_COUNTED_MARK: &str = "Delvis talt";

/// Written in place of a counted quantity for uncounted products, and in the
/// status column for them.
pub const UNCOUNTED_MARK: &str = "Ikke talt";

/// Marks a location on the locations sheet as the product's pick location.
pub const PICK_LOCATION_MARK: &str = "Plukklokasjon";

/// Marks a location on the locations sheet as one of the product's overflow
/// locations.
pub const OVERFLOW_LOCATION_MARK: &str = "Overflyt";

/// Heads the column with the day a product was last counted.
pub const DATE_COUNTED: &str = "Dato talt";

/// Heads the column with a product's pick location when a counter moved it.
pub const NEW_PICK_LOCATION: &str = "Ny plukklokasjon";

/// Heads the column with what was counted at the pick location of a product
/// split across locations.
pub const PICK_LOCATION_QUANTITY: &str = "Antall i plukklokasjon";

/// Heads, numbered from 1, the columns with a product's overflow locations.
pub const OVERFLOW_LOCATION: &str = "Buffer";

/// Heads the column after each overflow location with what was counted there.
pub const OVERFLOW_QUANTITY: &str = "Antall";

/// What the status column says for a product in `state`.
fn status_mark(state: CountState) -> &'static str {
    match state {
        CountState::Uncounted => UNCOUNTED_MARK,
        CountState::PartlyCounted => PARTLY_COUNTED_MARK,
        CountState::Counted => COUNTED_MARK,
    }
}

/// Which products the file lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Every product, the uncounted ones marked.
    All,
    /// Only products marked counted. A partly counted product isn't, so its
    /// counts are left out with it.
    Counted,
}

impl Rows {
    fn includes(self, product: &Product) -> bool {
        match self {
            Self::All => true,
            Self::Counted => product.is_counted(),
        }
    }
}

/// The formats the sheets share.
struct Formats {
    header: Format,
    /// A header over a column of short codes.
    header_centered: Format,
    /// A short code, such as a location or an item number.
    centered: Format,
    /// Highlights what's missing for an uncounted product.
    uncounted: Format,
    /// A day, as the counters write dates.
    date: Format,
    /// A moved pick location, red so it stands out on paper too.
    moved: Format,
}

impl Formats {
    fn new() -> Self {
        Self {
            header: Format::new()
                .set_bold()
                .set_border_bottom(FormatBorder::Thin),
            header_centered: Format::new()
                .set_bold()
                .set_border_bottom(FormatBorder::Thin)
                .set_align(FormatAlign::Center),
            centered: Format::new().set_align(FormatAlign::Center),
            uncounted: Format::new().set_background_color(Color::RGB(0xFFF2CC)),
            date: Format::new().set_num_format("dd.mm.yyyy"),
            moved: Format::new().set_font_color(Color::Red),
        }
    }
}

/// `path` ending in `.xlsx`, added when it doesn't. The Windows save dialog
/// keeps whatever name is typed, so a name typed over the suggested one is
/// saved without the extension, and Windows then can't tell it's a workbook.
pub fn xlsx_path(path: &Path) -> PathBuf {
    let is_xlsx = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xlsx"));
    if is_xlsx {
        return path.to_path_buf();
    }
    let mut name = OsString::from(path);
    name.push(".xlsx");
    PathBuf::from(name)
}

/// Writes the stock list in location order with the counted quantity, the
/// difference, the day it was counted, its count state, what was counted at each location of
/// a product split across them, and any new pick location added. Uncounted
/// products are marked and highlighted, and their difference is left empty,
/// or left out with [`Rows::Counted`].
///
/// If any product was counted at overflow locations, a second sheet lists
/// where its units were found, for updating its location in the business
/// system.
pub fn write(stocktake: &Stocktake, rows: Rows, path: &Path) -> Result<(), XlsxError> {
    let mut workbook = Workbook::new();
    let formats = Formats::new();
    write_counts(&mut workbook, stocktake, rows, &formats)?;
    if stocktake
        .products()
        .any(|(_, product)| rows.includes(product) && product.overflow_len() > 0)
    {
        write_locations(&mut workbook, stocktake, rows, &formats)?;
    }
    workbook.save(path)
}

/// A column's header, its width and whether it holds short codes to center.
struct Column<'a> {
    name: std::borrow::Cow<'a, str>,
    width: f64,
    centered: bool,
}

impl<'a> Column<'a> {
    fn new(name: impl Into<std::borrow::Cow<'a, str>>, width: f64) -> Self {
        Self {
            name: name.into(),
            width,
            centered: false,
        }
    }

    fn centered(mut self) -> Self {
        self.centered = true;
        self
    }
}

fn write_header(
    sheet: &mut Worksheet,
    columns: &[Column<'_>],
    formats: &Formats,
) -> Result<(), XlsxError> {
    for (col, column) in (0u16..).zip(columns) {
        let format = if column.centered {
            &formats.header_centered
        } else {
            &formats.header
        };
        sheet.write_string_with_format(0, col, &*column.name, format)?;
        sheet.set_column_width(col, column.width)?;
    }
    sheet.set_freeze_panes(1, 0)?;
    Ok(())
}

/// Writes the day of `counted_at` where the counters are, or nothing when
/// the count is from before counts were stamped.
fn write_date(
    sheet: &mut Worksheet,
    row: u32,
    col: u16,
    counted_at: Option<DateTime<Utc>>,
    formats: &Formats,
) -> Result<(), XlsxError> {
    let Some(counted_at) = counted_at else {
        return Ok(());
    };
    let date = counted_at.with_timezone(&Local).date_naive();
    let date = ExcelDateTime::from_ymd(
        u16::try_from(date.year()).unwrap_or_default(),
        date.month() as u8,
        date.day() as u8,
    )?;
    sheet.write_datetime_with_format(row, col, &date, &formats.date)?;
    Ok(())
}

/// Whether a counter moved the product's pick location away from the one
/// the stock list gives. A product moved back isn't moved.
fn is_moved(product: &Product) -> bool {
    product.location() != product.listed_location()
}

fn write_counts(
    workbook: &mut Workbook,
    stocktake: &Stocktake,
    rows: Rows,
    formats: &Formats,
) -> Result<(), XlsxError> {
    let sheet = workbook.add_worksheet();
    sheet.set_name(COUNTS_SHEET)?;

    let products: Vec<&Product> = stocktake
        .search("")
        .into_iter()
        .map(|id| stocktake.product(id))
        .filter(|product| rows.includes(product))
        .collect();
    // Room for the product found at the most overflow locations.
    let overflow_columns = products
        .iter()
        .map(|product| product.overflow_len())
        .max()
        .unwrap_or_default();

    // The stock list's own headers, so the file reads like the export it
    // came from.
    let mut columns = vec![
        Column::new(column::LOCATION, 12.0).centered(),
        Column::new(column::ITEM_NUMBER, 12.0).centered(),
        Column::new(column::NAME, 36.0),
        Column::new(column::DESCRIPTION, 30.0),
        Column::new(column::BARCODE, 16.0),
        Column::new(column::SYSTEM_QUANTITY, 16.0),
        Column::new(COUNTED_QUANTITY, 12.0),
        Column::new(DIFFERENCE, 12.0),
        Column::new(DATE_COUNTED, 12.0),
        Column::new(STATUS, 12.0),
    ];
    if overflow_columns > 0 {
        columns.push(Column::new(PICK_LOCATION_QUANTITY, 20.0).centered());
        for n in 1..=overflow_columns {
            columns.push(Column::new(format!("{OVERFLOW_LOCATION} {n}"), 10.0).centered());
            columns.push(Column::new(OVERFLOW_QUANTITY, 9.0).centered());
        }
    }
    let new_pick_location_col = u16::try_from(columns.len()).unwrap_or(u16::MAX);
    columns.push(Column::new(NEW_PICK_LOCATION, 18.0));
    write_header(sheet, &columns, formats)?;

    for (row, product) in (1u32..).zip(products) {
        // The stock list's own; a move goes in the last column.
        sheet.write_string_with_format(row, 0, product.listed_location(), &formats.centered)?;
        sheet.write_string_with_format(row, 1, product.item_number(), &formats.centered)?;
        sheet.write_string(row, 2, product.name())?;
        sheet.write_string(row, 3, product.description())?;
        sheet.write_string(row, 4, product.barcode())?;
        sheet.write_number(row, 5, product.system_quantity() as f64)?;
        match (product.counted_quantity(), product.difference()) {
            (Some(counted), Some(difference)) => {
                sheet.write_number(row, 6, counted as f64)?;
                sheet.write_number(row, 7, difference as f64)?;
            }
            _ => {
                sheet.write_string_with_format(row, 6, UNCOUNTED_MARK, &formats.uncounted)?;
                sheet.write_blank(row, 7, &formats.uncounted)?;
            }
        }
        write_date(sheet, row, 8, product.latest_counted_at(), formats)?;
        sheet.write_string(row, 9, status_mark(product.count_state()))?;
        // A product found only at its pick location has it all in the
        // counted quantity.
        if product.overflow_len() > 0 {
            match product.count_at(product.location()) {
                Some(quantity) => {
                    sheet.write_number_with_format(row, 10, quantity as f64, &formats.centered)?
                }
                None => {
                    sheet.write_string_with_format(row, 10, UNCOUNTED_MARK, &formats.uncounted)?
                }
            };
            for (col, (location, quantity)) in (11u16..).step_by(2).zip(product.overflow_counts()) {
                sheet.write_string_with_format(row, col, location, &formats.centered)?;
                sheet.write_number_with_format(row, col + 1, quantity as f64, &formats.centered)?;
            }
        }
        if is_moved(product) {
            sheet.write_string_with_format(
                row,
                new_pick_location_col,
                product.location(),
                &formats.moved,
            )?;
        }
    }
    Ok(())
}

/// One row for each location a product split across locations was counted
/// at, the pick location first. A pick location not yet counted is marked
/// as uncounted rather than left out, so it isn't read as empty. A moved
/// pick location's row is red.
fn write_locations(
    workbook: &mut Workbook,
    stocktake: &Stocktake,
    rows: Rows,
    formats: &Formats,
) -> Result<(), XlsxError> {
    let sheet = workbook.add_worksheet();
    sheet.set_name(LOCATIONS_SHEET)?;
    write_header(
        sheet,
        &[
            Column::new(column::ITEM_NUMBER, 12.0),
            Column::new(column::NAME, 36.0),
            Column::new(column::LOCATION, 12.0),
            Column::new("Lokasjonstype", 16.0),
            Column::new(COUNTED_QUANTITY, 12.0),
            Column::new(DATE_COUNTED, 12.0),
        ],
        formats,
    )?;
    let plain = Format::new();

    let split = stocktake
        .search("")
        .into_iter()
        .map(|id| stocktake.product(id))
        .filter(|product| rows.includes(product) && product.overflow_len() > 0);
    let mut row = 1u32;
    for product in split {
        let pick = (
            product.location(),
            PICK_LOCATION_MARK,
            product.count_at(product.location()),
        );
        let overflow = product
            .overflow_counts()
            .map(|(location, quantity)| (location, OVERFLOW_LOCATION_MARK, Some(quantity)));
        for (location, mark, quantity) in std::iter::once(pick).chain(overflow) {
            let format = if mark == PICK_LOCATION_MARK && is_moved(product) {
                &formats.moved
            } else {
                &plain
            };
            sheet.write_string_with_format(row, 0, product.item_number(), format)?;
            sheet.write_string_with_format(row, 1, product.name(), format)?;
            sheet.write_string_with_format(row, 2, location, format)?;
            sheet.write_string_with_format(row, 3, mark, format)?;
            match quantity {
                Some(quantity) => {
                    sheet.write_number_with_format(row, 4, quantity as f64, format)?
                }
                None => sheet.write_string_with_format(row, 4, UNCOUNTED_MARK, format)?,
            };
            write_date(sheet, row, 5, product.counted_at(location), formats)?;
            row += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use calamine::{Data, Reader as _, open_workbook_auto};
    use chrono::NaiveDate;

    use super::*;
    use crate::{Product, Stocktake};

    /// Today where the counters are, as Excel stores a date: days since
    /// 1899-12-30.
    fn today_as_excel_days() -> f64 {
        let epoch = NaiveDate::from_ymd_opt(1899, 12, 30).unwrap();
        (Local::now().date_naive() - epoch).num_days() as f64
    }

    fn excel_days(cell: Option<&Data>) -> Option<f64> {
        match cell {
            Some(Data::DateTime(date)) => Some(date.as_f64()),
            Some(Data::Float(days)) => Some(*days),
            _ => None,
        }
    }

    #[test]
    fn exports_counted_and_uncounted_products() {
        let mut stocktake = Stocktake::new(vec![
            Product::new("1", "Counted", "A1", "", 5).with_description("Hvit"),
            Product::new("2", "Uncounted", "A2", "", 3),
            Product::new("3", "Moved", "A3", "", 1),
        ]);
        let ids = stocktake.search("");
        stocktake.set_count(ids[0], "", 7);
        stocktake.set_count(ids[2], "B1", 1);
        assert!(stocktake.move_pick_location(ids[2], "B1"));

        let path =
            std::env::temp_dir().join(format!("stocktake-export-{}.xlsx", std::process::id()));
        write(&stocktake, Rows::All, &path).unwrap();

        let mut workbook = open_workbook_auto(&path).unwrap();
        let range = workbook.worksheet_range_at(0).unwrap().unwrap();
        std::fs::remove_file(&path).ok();

        assert_eq!(range.get((1, 3)), Some(&Data::String("Hvit".to_string())));
        assert_eq!(range.get((1, 6)), Some(&Data::Float(7.0)));
        assert_eq!(range.get((1, 7)), Some(&Data::Float(2.0)));
        assert_eq!(excel_days(range.get((1, 8))), Some(today_as_excel_days()));
        // Counted, but not marked counted.
        assert_eq!(
            range.get((1, 9)),
            Some(&Data::String(PARTLY_COUNTED_MARK.to_string()))
        );
        // Not moved, so the last column is empty.
        assert!(range.get((1, 10)).is_none_or(|cell| *cell == Data::Empty));

        assert_eq!(
            range.get((2, 6)),
            Some(&Data::String(UNCOUNTED_MARK.to_string()))
        );
        assert!(range.get((2, 8)).is_none_or(|cell| *cell == Data::Empty));
        assert_eq!(
            range.get((2, 9)),
            Some(&Data::String(UNCOUNTED_MARK.to_string()))
        );

        // The stock list's location stays; the move is its own column.
        assert_eq!(range.get((3, 0)), Some(&Data::String("A3".to_string())));
        assert_eq!(range.get((3, 10)), Some(&Data::String("B1".to_string())));
        // Nothing was found off its pick location, so there's no second sheet.
        assert_eq!(workbook.sheet_names().len(), 1);
    }

    #[test]
    fn leaves_out_uncounted_products_when_asked() {
        let mut stocktake = Stocktake::new(vec![
            Product::new("1", "Counted", "A1", "", 5),
            Product::new("2", "Uncounted", "A2", "", 3),
            Product::new("3", "Partly counted", "A3", "", 4),
            Product::new("4", "Split", "A4", "", 2),
        ]);
        let ids = stocktake.search("");
        stocktake.set_count(ids[0], "", 5);
        stocktake.set_count(ids[2], "B1", 4);
        stocktake.set_count(ids[3], "A4", 1);
        stocktake.set_count(ids[3], "C1", 1);
        stocktake.set_counted(ids[0], true);
        stocktake.set_counted(ids[3], true);

        let path = std::env::temp_dir().join(format!(
            "stocktake-export-counted-{}.xlsx",
            std::process::id()
        ));
        write(&stocktake, Rows::Counted, &path).unwrap();

        let mut workbook = open_workbook_auto(&path).unwrap();
        let counts = workbook.worksheet_range_at(0).unwrap().unwrap();
        let locations = workbook.worksheet_range("Lokasjoner").unwrap();
        std::fs::remove_file(&path).ok();

        let names = |range: &calamine::Range<Data>, col: usize| -> Vec<String> {
            range
                .rows()
                .skip(1)
                .map(|row| row[col].to_string())
                .collect()
        };
        assert_eq!(names(&counts, 2), ["Counted", "Split"]);
        // The partly counted product's overflow count goes with it.
        assert_eq!(names(&locations, 1), ["Split", "Split"]);
    }

    #[test]
    fn adds_the_extension_when_the_name_lacks_it() {
        assert_eq!(
            xlsx_path(Path::new("Telling november")),
            Path::new("Telling november.xlsx")
        );
        // A dot in the name isn't an extension to replace.
        assert_eq!(
            xlsx_path(Path::new("Telling 26.11")),
            Path::new("Telling 26.11.xlsx")
        );
        assert_eq!(
            xlsx_path(Path::new("Varetelling.XLSX")),
            Path::new("Varetelling.XLSX")
        );
    }

    #[test]
    fn lists_the_locations_of_products_split_across_them() {
        let mut stocktake = Stocktake::new(vec![
            Product::new("1", "Split", "A1", "", 5),
            Product::new("2", "In place", "A2", "", 3),
            Product::new("3", "Moved", "A3", "", 4),
        ]);
        let ids = stocktake.search("");
        stocktake.set_count(ids[0], "A1", 3);
        stocktake.set_count(ids[0], "D2-1", 2);
        stocktake.set_count(ids[1], "A2", 3);
        stocktake.set_count(ids[2], "B1", 4);

        let path = std::env::temp_dir().join(format!(
            "stocktake-export-locations-{}.xlsx",
            std::process::id()
        ));
        write(&stocktake, Rows::All, &path).unwrap();

        let mut workbook = open_workbook_auto(&path).unwrap();
        let counts = workbook.worksheet_range_at(0).unwrap().unwrap();
        let locations = workbook.worksheet_range("Lokasjoner").unwrap();
        std::fs::remove_file(&path).ok();

        // The main sheet has the totals, then each location's share.
        assert_eq!(counts.get((1, 6)), Some(&Data::Float(5.0)));
        let cells = |row: usize| -> Vec<String> {
            (10..14)
                .map(|col| {
                    counts
                        .get((row, col))
                        .map_or(String::new(), Data::to_string)
                })
                .collect()
        };
        assert_eq!(
            cells(0),
            [
                PICK_LOCATION_QUANTITY,
                "Buffer 1",
                OVERFLOW_QUANTITY,
                NEW_PICK_LOCATION
            ]
        );
        assert_eq!(cells(1), ["3", "D2-1", "2", ""]);
        // Found only at its pick location, so nothing to split.
        assert_eq!(cells(2), ["", "", "", ""]);
        assert_eq!(cells(3), [UNCOUNTED_MARK, "B1", "4", ""]);
        let rows: Vec<Vec<String>> = locations
            .rows()
            .skip(1)
            .map(|row| row.iter().take(5).map(|cell| cell.to_string()).collect())
            .collect();
        assert_eq!(
            rows,
            [
                ["1", "Split", "A1", PICK_LOCATION_MARK, "3"],
                ["1", "Split", "D2-1", OVERFLOW_LOCATION_MARK, "2"],
                ["3", "Moved", "A3", PICK_LOCATION_MARK, UNCOUNTED_MARK],
                ["3", "Moved", "B1", OVERFLOW_LOCATION_MARK, "4"],
            ]
        );
        // Each counted location has its day; the uncounted pick location
        // has none.
        assert_eq!(
            excel_days(locations.get((1, 5))),
            Some(today_as_excel_days())
        );
        assert_eq!(
            excel_days(locations.get((2, 5))),
            Some(today_as_excel_days())
        );
        assert!(
            locations
                .get((3, 5))
                .is_none_or(|cell| *cell == Data::Empty)
        );
        assert_eq!(
            excel_days(locations.get((4, 5))),
            Some(today_as_excel_days())
        );
    }
}
