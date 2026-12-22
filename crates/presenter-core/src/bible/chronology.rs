//! About which year a Bible chapter happens (#1100).

/// Years of a chapter: negative = before Christ. `from == to` = one year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Years {
    pub from: i32,
    pub to: i32,
}

type Row = (&'static str, u16, u16, Option<(i32, i32)>);

const TABLE: &[Row] = &[];

/// The years of a chapter (KJV numbering); `None` where the Bible gives no hold.
#[must_use]
pub fn chapter_years(_book_code: &str, _chapter: u16) -> Option<Years> {
    None
}

/// The first and the last year of these chapters.
#[must_use]
pub fn span<'a>(_chapters: impl IntoIterator<Item = (&'a str, u16)>) -> Option<Years> {
    None
}

/// `okolo 1406 pred Kr.`
#[must_use]
pub fn years_label(_years: Years) -> String {
    String::new()
}

#[cfg(test)]
#[path = "chronology_tests.rs"]
mod tests;
