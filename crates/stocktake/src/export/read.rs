//! Reads a counted stock list [`write`](super::write) wrote, so a stocktake
//! can go on from it.
//!
//! Like the stock list, columns are found by header name, so a file someone
//! has rearranged in Excel still reads. What the file can't say is lost: the
//! other locations the stock list listed a product at, and the time of day
//! each count was made. A file written before the status column was added
//! reads every product with counts as partly counted, for a counter to mark
//! counted again.

use std::{error::Error, fmt, path::Path};

use calamine::{Data, Range, Reader as _, open_workbook_auto};
use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeDelta, Utc};

use super::{
    COUNTED_MARK, COUNTED_QUANTITY, DATE_COUNTED, LOCATIONS_SHEET, NEW_PICK_LOCATION,
    OVERFLOW_LOCATION, OVERFLOW_QUANTITY, PARTLY_COUNTED_MARK, PICK_LOCATION_QUANTITY, STATUS,
    UNCOUNTED_MARK,
};
use crate::stock_list::{self, EXTENSIONS, column};
use crate::{Product, Stocktake, same_location};

/// Why a counted stock list couldn't be read.
///
/// `Display` is for logs and developers. The interface words each case for
/// the counter itself.
#[derive(Debug)]
pub enum ReadError {
    /// Nothing exists at the path.
    NotFound,
    /// The file isn't one of the stock list's [`EXTENSIONS`].
    UnsupportedFormat,
    /// The file exists but isn't a workbook that can be read.
    Unreadable(calamine::Error),
    /// The first row lacks some of the headers the file needs, such as a
    /// stock list straight from the business system, which has no counted
    /// quantity.
    MissingColumns(Vec<&'static str>),
    /// A quantity that isn't a whole number. `row` is the spreadsheet's own
    /// 1-based row number, as the counter sees it in Excel.
    InvalidQuantity {
        row: usize,
        column: &'static str,
        value: String,
    },
    /// A status that isn't one the export writes.
    InvalidStatus { row: usize, value: String },
    /// The first sheet has no products.
    Empty,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "the file doesn't exist"),
            Self::UnsupportedFormat => {
                write!(f, "the file isn't a workbook ({})", EXTENSIONS.join(", "))
            }
            Self::Unreadable(error) => write!(f, "the workbook can't be read: {error}"),
            Self::MissingColumns(columns) => {
                write!(f, "missing columns: {}", columns.join(", "))
            }
            Self::InvalidQuantity { row, column, value } => {
                write!(f, "row {row}: {value:?} in {column} isn't a whole number")
            }
            Self::InvalidStatus { row, value } => {
                write!(f, "row {row}: {value:?} in {STATUS} isn't a count state")
            }
            Self::Empty => write!(f, "the file has no products"),
        }
    }
}

impl Error for ReadError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unreadable(error) => Some(error),
            _ => None,
        }
    }
}

/// Reads a counted stock list into a stocktake that goes on where the file
/// left off: the same products, counts, moved pick locations and counted
/// marks. A file of only the counted products gives a stocktake of only
/// those.
///
/// Each count gets the day the file gives for its location, or for the
/// product when there's no locations sheet, at noon where the counters are.
pub fn read(path: &Path) -> Result<Stocktake, ReadError> {
    if !path.exists() {
        return Err(ReadError::NotFound);
    }
    if !stock_list::is_supported(path) {
        return Err(ReadError::UnsupportedFormat);
    }
    let mut workbook = open_workbook_auto(path).map_err(ReadError::Unreadable)?;
    let range = workbook
        .worksheet_range_at(0)
        .ok_or(ReadError::Empty)?
        .map_err(ReadError::Unreadable)?;
    // Only the days each location was counted; without them, the product's
    // day stands for every location.
    let days = workbook
        .worksheet_range(LOCATIONS_SHEET)
        .map(|range| LocationDays::read(&range))
        .unwrap_or_default();

    let mut rows = range.rows();
    let header = rows.next().ok_or(ReadError::Empty)?;
    let columns = Columns::find(header)?;

    // Spreadsheet rows are 1-based and the header is row 1.
    let first_row = range.start().map_or(0, |(row, _)| row as usize) + 2;
    let mut products = Vec::new();
    for (row_number, row) in (first_row..).zip(rows) {
        if let Some(product) = columns.product(row, row_number, &days)? {
            products.push(product);
        }
    }
    if products.is_empty() {
        return Err(ReadError::Empty);
    }
    Ok(Stocktake::new(products))
}

/// The day each location of a split product was counted, from the
/// locations sheet.
#[derive(Default)]
struct LocationDays {
    /// Item number, location and day, in the sheet's order.
    days: Vec<(String, String, NaiveDate)>,
}

impl LocationDays {
    /// Reads the locations sheet. One without the columns it needs gives no
    /// days, since they're only a detail.
    fn read(range: &Range<Data>) -> Self {
        let mut rows = range.rows();
        let Some(header) = rows.next() else {
            return Self::default();
        };
        let position = |name: &str| position(header, name);
        let (Some(item_number), Some(location), Some(date)) = (
            position(column::ITEM_NUMBER),
            position(column::LOCATION),
            position(DATE_COUNTED),
        ) else {
            return Self::default();
        };
        let days = rows
            .filter_map(|row| {
                let cell = |ix: usize| row.get(ix).unwrap_or(&Data::Empty);
                Some((
                    stock_list::text(cell(item_number)),
                    stock_list::location(cell(location)),
                    day(cell(date))?,
                ))
            })
            .collect();
        Self { days }
    }

    fn at(&self, item_number: &str, location: &str) -> Option<NaiveDate> {
        self.days
            .iter()
            .find(|(item, at, _)| item == item_number && same_location(at, location))
            .map(|(_, _, day)| *day)
    }
}

/// Where each header the reader uses sits in the header row.
struct Columns {
    item_number: usize,
    name: usize,
    description: Option<usize>,
    barcode: usize,
    location: usize,
    system_quantity: usize,
    counted_quantity: usize,
    date: Option<usize>,
    status: Option<usize>,
    new_pick_location: Option<usize>,
    /// What was counted at the pick location of a product split across
    /// locations. Written whenever [`Self::overflow`] is.
    pick_quantity: Option<usize>,
    /// Each overflow location's column and the quantity column after it.
    overflow: Vec<(usize, usize)>,
}

/// Where `name` is in the header row, ignoring letter case.
fn position(header: &[Data], name: &str) -> Option<usize> {
    header
        .iter()
        .position(|cell| stock_list::text(cell).eq_ignore_ascii_case(name))
}

impl Columns {
    fn find(header: &[Data]) -> Result<Self, ReadError> {
        let position = |name: &str| position(header, name);
        let overflow: Vec<(usize, usize)> = (1..)
            .map_while(|n| position(&format!("{OVERFLOW_LOCATION} {n}")))
            .map(|location| (location, location + 1))
            .take_while(|(_, quantity)| {
                header
                    .get(*quantity)
                    .is_some_and(|cell| stock_list::text(cell) == OVERFLOW_QUANTITY)
            })
            .collect();
        let pick_quantity = position(PICK_LOCATION_QUANTITY);

        let mut required = vec![
            column::LOCATION,
            column::ITEM_NUMBER,
            column::NAME,
            column::BARCODE,
            column::SYSTEM_QUANTITY,
            COUNTED_QUANTITY,
        ];
        if !overflow.is_empty() {
            required.push(PICK_LOCATION_QUANTITY);
        }
        let missing: Vec<&'static str> = required
            .into_iter()
            .filter(|name| position(name).is_none())
            .collect();
        if !missing.is_empty() {
            return Err(ReadError::MissingColumns(missing));
        }
        let found = |name: &str| position(name).unwrap_or_default();
        Ok(Self {
            item_number: found(column::ITEM_NUMBER),
            name: found(column::NAME),
            description: position(column::DESCRIPTION),
            barcode: found(column::BARCODE),
            location: found(column::LOCATION),
            system_quantity: found(column::SYSTEM_QUANTITY),
            counted_quantity: found(COUNTED_QUANTITY),
            date: position(DATE_COUNTED),
            status: position(STATUS),
            new_pick_location: position(NEW_PICK_LOCATION),
            pick_quantity,
            overflow,
        })
    }

    /// The product on one row, with its counts, `None` for a row without an
    /// item number.
    fn product(
        &self,
        row: &[Data],
        row_number: usize,
        days: &LocationDays,
    ) -> Result<Option<Product>, ReadError> {
        let cell = |ix: usize| row.get(ix).unwrap_or(&Data::Empty);
        let item_number = stock_list::text(cell(self.item_number));
        if item_number.is_empty() {
            return Ok(None);
        }
        let invalid = |column: &'static str, cell: &Data| ReadError::InvalidQuantity {
            row: row_number,
            column,
            value: stock_list::text(cell),
        };
        let system_quantity = stock_list::quantity(cell(self.system_quantity))
            .ok_or_else(|| invalid(column::SYSTEM_QUANTITY, cell(self.system_quantity)))?;
        let count = |ix: usize, column: &'static str| {
            count(cell(ix)).map_err(|()| invalid(column, cell(ix)))
        };

        let mut product = Product::new(
            item_number,
            stock_list::text(cell(self.name)),
            stock_list::location(cell(self.location)),
            stock_list::text(cell(self.barcode)),
            system_quantity,
        )
        .with_description(self.description.map(cell).map_or_default(stock_list::text));
        // Before any count, so none moves with it.
        if let Some(moved) = self.new_pick_location.map(cell).map(stock_list::location) {
            product.move_pick_location(&moved);
        }

        let mut overflow = Vec::new();
        for &(location, quantity) in &self.overflow {
            let location = stock_list::location(cell(location));
            if location.is_empty() {
                continue;
            }
            if let Some(quantity) = count(quantity, OVERFLOW_QUANTITY)? {
                overflow.push((location, quantity));
            }
        }
        // A product split across locations has its pick location's share in
        // a column of its own; otherwise it's the whole counted quantity.
        let pick = match self.pick_quantity {
            Some(ix) if !overflow.is_empty() => count(ix, PICK_LOCATION_QUANTITY)?,
            _ => count(self.counted_quantity, COUNTED_QUANTITY)?,
        };

        let product_day = self.date.map(cell).and_then(day);
        let stamp = |location: &str| {
            days.at(product.item_number(), location)
                .or(product_day)
                .and_then(at_noon)
        };
        let pick_location = product.location().to_string();
        let pick_stamp = stamp(&pick_location);
        let overflow: Vec<_> = overflow
            .into_iter()
            .map(|(location, quantity)| {
                let counted_at = stamp(&location);
                (location, quantity, counted_at)
            })
            .collect();
        if let Some(quantity) = pick {
            product.set_count(&pick_location, quantity, pick_stamp);
        }
        for (location, quantity, counted_at) in overflow {
            product.set_count(&location, quantity, counted_at);
        }

        product.counted = Some(match self.status.map(cell).map(stock_list::text) {
            None => false,
            Some(status) if status.eq_ignore_ascii_case(COUNTED_MARK) => true,
            Some(status)
                if status.is_empty()
                    || status.eq_ignore_ascii_case(PARTLY_COUNTED_MARK)
                    || status.eq_ignore_ascii_case(UNCOUNTED_MARK) =>
            {
                false
            }
            Some(value) => {
                return Err(ReadError::InvalidStatus {
                    row: row_number,
                    value,
                });
            }
        });
        Ok(Some(product))
    }
}

/// A counted quantity: `None` where nothing was counted, which the file
/// marks or leaves empty, and an error for anything but a whole number.
fn count(cell: &Data) -> Result<Option<i64>, ()> {
    let text = stock_list::text(cell);
    if text.is_empty() || text.eq_ignore_ascii_case(UNCOUNTED_MARK) {
        return Ok(None);
    }
    stock_list::quantity(cell).map(Some).ok_or(())
}

/// The day in a date cell, as Excel stores it or as the counters write it.
fn day(cell: &Data) -> Option<NaiveDate> {
    let serial = match cell {
        Data::DateTime(date) => date.as_f64(),
        Data::Float(days) => *days,
        Data::Int(days) => *days as f64,
        Data::DateTimeIso(text) => {
            return NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok();
        }
        Data::String(text) => return NaiveDate::parse_from_str(text.trim(), "%d.%m.%Y").ok(),
        _ => return None,
    };
    // Excel counts days from 1899-12-30.
    let epoch = NaiveDate::from_ymd_opt(1899, 12, 30)?;
    epoch.checked_add_signed(TimeDelta::try_days(serial.floor() as i64)?)
}

/// Noon on `day` where the counters are, clear of any shift to the day
/// before or after when written back as a day.
fn at_noon(day: NaiveDate) -> Option<DateTime<Utc>> {
    day.and_time(NaiveTime::from_hms_opt(12, 0, 0)?)
        .and_local_timezone(Local)
        .earliest()
        .map(|time| time.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::CountState;
    use crate::export::{Rows, write};

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("stocktake-read-{}-{name}.xlsx", std::process::id()))
    }

    /// Writes `stocktake` with `rows`, reads it back and deletes the file.
    fn round_trip(name: &str, stocktake: &Stocktake, rows: Rows) -> Stocktake {
        let path = temp_path(name);
        write(stocktake, rows, &path).unwrap();
        let read = read(&path);
        std::fs::remove_file(&path).ok();
        read.unwrap()
    }

    /// What a counter can see of a product, besides when it was counted.
    fn seen(product: &Product) -> (String, String, String, CountState, Vec<(String, i64)>) {
        (
            product.item_number().to_string(),
            product.listed_location().to_string(),
            product.location().to_string(),
            product.count_state(),
            product
                .counts()
                .map(|(location, quantity)| (location.to_string(), quantity))
                .collect(),
        )
    }

    fn by_item_number(stocktake: &Stocktake) -> Vec<&Product> {
        let mut products: Vec<_> = stocktake.products().map(|(_, product)| product).collect();
        products.sort_by(|a, b| a.item_number().cmp(b.item_number()));
        products
    }

    #[test]
    fn goes_on_where_the_file_left_off() {
        let mut stocktake = Stocktake::new(vec![
            Product::new("1", "Uncounted", "A1", "111", 3).with_description("Hvit"),
            Product::new("2", "Partly counted", "A2", "", 5),
            Product::new("3", "Counted", "A3", "", 4),
            Product::new("4", "Split", "A4", "", 6),
            Product::new("5", "Moved", "A5", "", 2),
            Product::new("6", "Counted elsewhere only", "A6", "", 2),
            Product::new("7", "Counted empty", "", "", 0),
        ]);
        let ids = stocktake.search("");
        let id = |item: &str| {
            *ids.iter()
                .find(|id| stocktake.product(**id).item_number() == item)
                .unwrap()
        };
        let (partly, counted, split, moved, elsewhere, empty) =
            (id("2"), id("3"), id("4"), id("5"), id("6"), id("7"));
        stocktake.set_count(partly, "A2", 4);
        stocktake.set_count(counted, "A3", 4);
        stocktake.set_counted(counted, true);
        stocktake.set_count(split, "A4", 1);
        stocktake.set_count(split, "C1", 2);
        stocktake.set_count(split, "D2-1", 3);
        stocktake.set_counted(split, true);
        stocktake.set_count(moved, "B1", 2);
        stocktake.move_pick_location(moved, "B1");
        stocktake.set_count(elsewhere, "C2", 2);
        stocktake.set_counted(elsewhere, true);
        stocktake.set_counted(empty, true);

        let read = round_trip("all", &stocktake, Rows::All);

        let original = by_item_number(&stocktake);
        let read_back = by_item_number(&read);
        assert_eq!(read_back.len(), original.len());
        for (read, original) in read_back.iter().zip(&original) {
            match original.item_number() {
                // Marked counted with nothing counted: the file says zero,
                // which reads as a count of zero at the pick location.
                "7" => assert_eq!(read.count_at(""), Some(0)),
                _ => assert_eq!(seen(read), seen(original)),
            }
            assert_eq!(read.counted_quantity(), original.counted_quantity());
            assert_eq!(read.name(), original.name());
            assert_eq!(read.description(), original.description());
            assert_eq!(read.barcode(), original.barcode());
            assert_eq!(read.system_quantity(), original.system_quantity());
        }

        // Each count keeps its day.
        let today = Local::now().date_naive();
        let day =
            |time: Option<DateTime<Utc>>| time.map(|time| time.with_timezone(&Local).date_naive());
        let split = read_back[3];
        assert_eq!(day(split.counted_at("A4")), Some(today));
        assert_eq!(day(split.counted_at("D2-1")), Some(today));
        assert_eq!(day(read_back[1].latest_counted_at()), Some(today));
        assert_eq!(read_back[0].latest_counted_at(), None);
    }

    #[test]
    fn a_file_of_only_counted_products_reads_only_those() {
        let mut stocktake = Stocktake::new(vec![
            Product::new("1", "Counted", "A1", "", 5),
            Product::new("2", "Uncounted", "A2", "", 3),
        ]);
        let id = stocktake.search("")[0];
        stocktake.set_count(id, "A1", 5);
        stocktake.set_counted(id, true);

        let read = round_trip("counted", &stocktake, Rows::Counted);

        assert_eq!(read.len(), 1);
        let (_, product) = read.products().next().unwrap();
        assert_eq!(product.name(), "Counted");
        assert!(product.is_counted());
    }

    /// Writes a workbook whose first sheet holds `rows` of text, numbers
    /// where a cell parses as one, and returns its path.
    fn workbook(name: &str, rows: &[&[&str]]) -> PathBuf {
        let path = temp_path(name);
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet();
        for (row_ix, row) in (0u32..).zip(rows) {
            for (col_ix, cell) in (0u16..).zip(row.iter()) {
                match cell.parse::<f64>() {
                    Ok(number) => sheet.write_number(row_ix, col_ix, number).map(drop),
                    Err(_) if cell.is_empty() => Ok(()),
                    Err(_) => sheet.write_string(row_ix, col_ix, *cell).map(drop),
                }
                .unwrap();
            }
        }
        workbook.save(&path).unwrap();
        path
    }

    fn read_fixture(name: &str, rows: &[&[&str]]) -> Result<Stocktake, ReadError> {
        let path = workbook(name, rows);
        let read = read(&path);
        std::fs::remove_file(&path).ok();
        read
    }

    const HEADER: &[&str] = &[
        "Lokasjon",
        "VareNR",
        "ProduktDesc1",
        "PrdEAN",
        "FysiskPaaLager",
        "Talt antall",
    ];

    #[test]
    fn a_file_from_before_the_status_column_reads_as_partly_counted() {
        let stocktake = read_fixture(
            "no-status",
            &[
                HEADER,
                &["A1", "1", "Vare", "", "5", "4"],
                &["A2", "2", "Vare", "", "3", UNCOUNTED_MARK],
            ],
        )
        .unwrap();
        let states: Vec<_> = stocktake
            .products()
            .map(|(_, product)| product.count_state())
            .collect();
        assert_eq!(states, [CountState::PartlyCounted, CountState::Uncounted]);
    }

    #[test]
    fn a_stock_list_is_not_a_counted_one() {
        let error =
            read_fixture("stock-list", &[&HEADER[..5], &["A1", "1", "Vare", "", "5"]]).unwrap_err();
        assert!(matches!(
            error,
            ReadError::MissingColumns(columns) if columns == [COUNTED_QUANTITY]
        ));
    }

    #[test]
    fn names_the_row_and_column_of_a_bad_quantity() {
        let error = read_fixture(
            "bad-quantity",
            &[HEADER, &["A1", "1", "Vare", "", "5", "fire"]],
        )
        .unwrap_err();
        assert!(matches!(
            error,
            ReadError::InvalidQuantity { row: 2, column, ref value }
                if column == COUNTED_QUANTITY && value == "fire"
        ));
    }

    #[test]
    fn reads_the_day_as_excel_stores_it_or_as_written() {
        let day = |cell| day(&cell).map(|day| day.to_string());
        assert_eq!(day(Data::Float(46_000.0)), Some("2025-12-09".to_string()));
        assert_eq!(
            day(Data::String("24.11.2026".to_string())),
            Some("2026-11-24".to_string())
        );
        assert_eq!(day(Data::Empty), None);
    }
}
