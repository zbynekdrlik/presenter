//! Slovak word forms, for the pages and the server alike.

use chrono::{Datelike, NaiveDate, Weekday};

/// An order was sent for a list that is not the same any more.
pub const LIST_CHANGED: &str = "Zoznam sa medzitým zmenil, načítaj stránku znova";
/// Every device in the settings has a port.
pub const NO_PORT: &str = "Port musí byť číslo od 1 do 65535";

/// The form that goes with `count`: 1 pieseň, 2 to 4 piesne, else piesní.
pub fn plural<'a>(count: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    match count {
        1 => one,
        2..=4 => few,
        _ => many,
    }
}

/// `3 miesta`
pub fn counted(count: usize, one: &str, few: &str, many: &str) -> String {
    format!("{count} {}", plural(count, one, few, many))
}

/// `ne 19. 10.`
pub fn short_date(date: NaiveDate) -> String {
    let day = match date.weekday() {
        Weekday::Mon => "po",
        Weekday::Tue => "ut",
        Weekday::Wed => "st",
        Weekday::Thu => "št",
        Weekday::Fri => "pi",
        Weekday::Sat => "so",
        Weekday::Sun => "ne",
    };
    format!("{day} {}. {}.", date.day(), date.month())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_takes_its_slovak_form() {
        let said = |count| counted(count, "miesto", "miesta", "miest");
        let all: Vec<_> = [0, 1, 2, 4, 5, 22].into_iter().map(said).collect();
        let forms = [
            "0 miest", "1 miesto", "2 miesta", "4 miesta", "5 miest", "22 miest",
        ];
        assert_eq!(all, forms);
    }

    #[test]
    fn a_date_is_said_with_its_day_of_the_week() {
        let on = |month, day| short_date(NaiveDate::from_ymd_opt(2026, month, day).unwrap());
        assert_eq!(on(10, 18), "ne 18. 10.");
        assert_eq!(on(11, 2), "po 2. 11.");
        assert_eq!(on(11, 5), "št 5. 11.");
    }
}
