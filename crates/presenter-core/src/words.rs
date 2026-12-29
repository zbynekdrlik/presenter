//! Slovak word forms, for the pages and the server alike.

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
}
