//! About which year a Bible chapter happens (#1100): the first line of the
//! study reader's place sheet, the era map's chip and the map prompt.
//!
//! The Bible's own reckoning: the Exodus in 1446 BC (1 Kings 6:1 back from
//! Solomon's 4th year, 967), the 430 years in Egypt (Exodus 12:40) before it,
//! the kings after Thiele, the crucifixion in AD 30. A letter or a prophet has
//! the time of writing. No year where the text gives no hold (Genesis 1–11,
//! the genealogies of 1 Chronicles, Job, Psalms, Joel, Obadiah): nothing is
//! guessed. Every year is shown as "okolo".

/// Years of a chapter: negative = before Christ. `from == to` = one year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Years {
    pub from: i32,
    pub to: i32,
}

/// Book, first and last chapter, first and last year.
type Row = (&'static str, u16, u16, Option<(i32, i32)>);

#[rustfmt::skip]
const TABLE: &[Row] = &[
    ("GEN", 1, 11, None),
    ("GEN", 12, 12, Some((-2091, -2091))),
    ("GEN", 13, 14, Some((-2085, -2085))),
    ("GEN", 15, 16, Some((-2081, -2080))),
    ("GEN", 17, 19, Some((-2067, -2067))),
    ("GEN", 20, 21, Some((-2066, -2063))),
    ("GEN", 22, 22, Some((-2050, -2050))),
    ("GEN", 23, 23, Some((-2029, -2029))),
    ("GEN", 24, 24, Some((-2026, -2026))),
    ("GEN", 25, 25, Some((-2006, -1991))),
    ("GEN", 26, 27, Some((-1960, -1929))),
    ("GEN", 28, 31, Some((-1929, -1909))),
    ("GEN", 32, 36, Some((-1909, -1886))),
    ("GEN", 37, 38, Some((-1898, -1898))),
    ("GEN", 39, 41, Some((-1897, -1885))),
    ("GEN", 42, 45, Some((-1878, -1876))),
    ("GEN", 46, 49, Some((-1876, -1859))),
    ("GEN", 50, 50, Some((-1859, -1805))),
    ("EXO", 1, 1, Some((-1805, -1526))),
    ("EXO", 2, 2, Some((-1526, -1486))),
    ("EXO", 3, 18, Some((-1446, -1446))),
    ("EXO", 19, 40, Some((-1446, -1445))),
    ("LEV", 1, 27, Some((-1445, -1445))),
    ("NUM", 1, 14, Some((-1445, -1445))),
    ("NUM", 15, 19, Some((-1445, -1407))),
    ("NUM", 20, 36, Some((-1407, -1406))),
    ("DEU", 1, 34, Some((-1406, -1406))),
    ("JOS", 1, 12, Some((-1406, -1400))),
    ("JOS", 13, 22, Some((-1400, -1400))),
    ("JOS", 23, 24, Some((-1390, -1380))),
    ("JDG", 1, 3, Some((-1380, -1240))),
    ("JDG", 4, 5, Some((-1220, -1220))),
    ("JDG", 6, 8, Some((-1170, -1170))),
    ("JDG", 9, 12, Some((-1130, -1080))),
    ("JDG", 13, 16, Some((-1090, -1055))),
    ("JDG", 17, 21, Some((-1370, -1350))),
    ("RUT", 1, 4, Some((-1110, -1110))),
    ("1SA", 1, 1, Some((-1105, -1105))),
    ("1SA", 2, 3, Some((-1095, -1090))),
    ("1SA", 4, 7, Some((-1080, -1055))),
    ("1SA", 8, 12, Some((-1050, -1050))),
    ("1SA", 13, 15, Some((-1048, -1030))),
    ("1SA", 16, 16, Some((-1025, -1025))),
    ("1SA", 17, 20, Some((-1020, -1015))),
    ("1SA", 21, 31, Some((-1015, -1010))),
    ("2SA", 1, 4, Some((-1010, -1003))),
    ("2SA", 5, 10, Some((-1003, -993))),
    ("2SA", 11, 12, Some((-993, -990))),
    ("2SA", 13, 14, Some((-988, -983))),
    ("2SA", 15, 20, Some((-979, -975))),
    ("2SA", 21, 24, Some((-1000, -972))),
    ("1KI", 1, 2, Some((-970, -970))),
    ("1KI", 3, 4, Some((-970, -960))),
    ("1KI", 5, 8, Some((-967, -959))),
    ("1KI", 9, 10, Some((-946, -940))),
    ("1KI", 11, 11, Some((-940, -931))),
    ("1KI", 12, 14, Some((-931, -913))),
    ("1KI", 15, 15, Some((-913, -885))),
    ("1KI", 16, 16, Some((-886, -870))),
    ("1KI", 17, 19, Some((-865, -857))),
    ("1KI", 20, 21, Some((-857, -855))),
    ("1KI", 22, 22, Some((-853, -853))),
    ("2KI", 1, 2, Some((-853, -850))),
    ("2KI", 3, 8, Some((-850, -841))),
    ("2KI", 9, 10, Some((-841, -814))),
    ("2KI", 11, 12, Some((-841, -796))),
    ("2KI", 13, 13, Some((-814, -782))),
    ("2KI", 14, 14, Some((-796, -753))),
    ("2KI", 15, 15, Some((-790, -732))),
    ("2KI", 16, 16, Some((-735, -715))),
    ("2KI", 17, 17, Some((-732, -722))),
    ("2KI", 18, 20, Some((-715, -686))),
    ("2KI", 21, 21, Some((-697, -640))),
    ("2KI", 22, 23, Some((-640, -609))),
    ("2KI", 24, 24, Some((-609, -597))),
    ("2KI", 25, 25, Some((-588, -561))),
    ("1CH", 1, 9, None),
    ("1CH", 10, 10, Some((-1010, -1010))),
    ("1CH", 11, 16, Some((-1003, -995))),
    ("1CH", 17, 20, Some((-1000, -990))),
    ("1CH", 21, 29, Some((-975, -970))),
    ("2CH", 1, 9, Some((-970, -931))),
    ("2CH", 10, 12, Some((-931, -913))),
    ("2CH", 13, 16, Some((-913, -869))),
    ("2CH", 17, 20, Some((-872, -848))),
    ("2CH", 21, 22, Some((-848, -841))),
    ("2CH", 23, 24, Some((-841, -796))),
    ("2CH", 25, 25, Some((-796, -767))),
    ("2CH", 26, 27, Some((-790, -735))),
    ("2CH", 28, 28, Some((-735, -715))),
    ("2CH", 29, 32, Some((-715, -686))),
    ("2CH", 33, 33, Some((-697, -640))),
    ("2CH", 34, 35, Some((-640, -609))),
    ("2CH", 36, 36, Some((-609, -538))),
    ("EZR", 1, 3, Some((-538, -536))),
    ("EZR", 4, 6, Some((-536, -515))),
    ("EZR", 7, 10, Some((-458, -457))),
    ("NEH", 1, 12, Some((-445, -444))),
    ("NEH", 13, 13, Some((-432, -432))),
    ("EST", 1, 10, Some((-483, -473))),
    ("JOB", 1, 42, None),
    ("PSA", 1, 150, None),
    ("PRO", 1, 31, Some((-970, -700))),
    ("ECC", 1, 12, Some((-935, -935))),
    ("SNG", 1, 8, Some((-960, -960))),
    ("ISA", 1, 6, Some((-740, -740))),
    ("ISA", 7, 12, Some((-735, -715))),
    ("ISA", 13, 35, Some((-730, -701))),
    ("ISA", 36, 39, Some((-701, -701))),
    ("ISA", 40, 66, Some((-700, -681))),
    ("JER", 1, 20, Some((-627, -605))),
    ("JER", 21, 45, Some((-609, -586))),
    ("JER", 46, 51, Some((-605, -586))),
    ("JER", 52, 52, Some((-588, -561))),
    ("LAM", 1, 5, Some((-586, -586))),
    ("EZK", 1, 24, Some((-593, -588))),
    ("EZK", 25, 32, Some((-587, -571))),
    ("EZK", 33, 39, Some((-585, -585))),
    ("EZK", 40, 48, Some((-573, -573))),
    ("DAN", 1, 2, Some((-605, -603))),
    ("DAN", 3, 4, Some((-600, -562))),
    ("DAN", 5, 6, Some((-539, -539))),
    ("DAN", 7, 8, Some((-553, -550))),
    ("DAN", 9, 9, Some((-539, -539))),
    ("DAN", 10, 12, Some((-536, -536))),
    ("HOS", 1, 14, Some((-755, -715))),
    ("JOL", 1, 3, None),
    ("AMO", 1, 9, Some((-760, -760))),
    ("OBA", 1, 1, None),
    ("JON", 1, 4, Some((-770, -750))),
    ("MIC", 1, 7, Some((-735, -700))),
    ("NAM", 1, 3, Some((-660, -630))),
    ("HAB", 1, 3, Some((-609, -605))),
    ("ZEP", 1, 3, Some((-640, -621))),
    ("HAG", 1, 2, Some((-520, -520))),
    ("ZEC", 1, 8, Some((-520, -518))),
    ("ZEC", 9, 14, Some((-518, -480))),
    ("MAL", 1, 4, Some((-450, -430))),
    ("MAT", 1, 2, Some((-6, -4))),
    ("MAT", 3, 4, Some((27, 28))),
    ("MAT", 5, 20, Some((28, 30))),
    ("MAT", 21, 28, Some((30, 30))),
    ("MRK", 1, 1, Some((27, 28))),
    ("MRK", 2, 10, Some((28, 30))),
    ("MRK", 11, 16, Some((30, 30))),
    ("LUK", 1, 1, Some((-6, -5))),
    ("LUK", 2, 2, Some((-5, 8))),
    ("LUK", 3, 4, Some((27, 28))),
    ("LUK", 5, 18, Some((28, 30))),
    ("LUK", 19, 24, Some((30, 30))),
    ("JHN", 1, 4, Some((27, 28))),
    ("JHN", 5, 11, Some((28, 30))),
    ("JHN", 12, 21, Some((30, 30))),
    ("ACT", 1, 5, Some((30, 32))),
    ("ACT", 6, 9, Some((32, 37))),
    ("ACT", 10, 11, Some((38, 44))),
    ("ACT", 12, 12, Some((44, 44))),
    ("ACT", 13, 14, Some((47, 48))),
    ("ACT", 15, 15, Some((49, 49))),
    ("ACT", 16, 18, Some((49, 52))),
    ("ACT", 19, 19, Some((52, 55))),
    ("ACT", 20, 23, Some((56, 57))),
    ("ACT", 24, 26, Some((57, 59))),
    ("ACT", 27, 27, Some((59, 60))),
    ("ACT", 28, 28, Some((60, 62))),
    ("ROM", 1, 16, Some((57, 57))),
    ("1CO", 1, 16, Some((55, 55))),
    ("2CO", 1, 13, Some((56, 56))),
    ("GAL", 1, 6, Some((49, 49))),
    ("EPH", 1, 6, Some((61, 61))),
    ("PHP", 1, 4, Some((62, 62))),
    ("COL", 1, 4, Some((61, 61))),
    ("1TH", 1, 5, Some((51, 51))),
    ("2TH", 1, 3, Some((51, 51))),
    ("1TI", 1, 6, Some((64, 64))),
    ("2TI", 1, 4, Some((66, 66))),
    ("TIT", 1, 3, Some((64, 64))),
    ("PHM", 1, 1, Some((61, 61))),
    ("HEB", 1, 13, Some((66, 66))),
    ("JAS", 1, 5, Some((48, 48))),
    ("1PE", 1, 5, Some((64, 64))),
    ("2PE", 1, 3, Some((66, 66))),
    ("1JN", 1, 5, Some((90, 90))),
    ("2JN", 1, 1, Some((90, 90))),
    ("3JN", 1, 1, Some((90, 90))),
    ("JUD", 1, 1, Some((67, 67))),
    ("REV", 1, 22, Some((95, 95))),
];

/// The years of a chapter (KJV numbering); `None` where the Bible gives no hold.
#[must_use]
pub fn chapter_years(book_code: &str, chapter: u16) -> Option<Years> {
    TABLE
        .iter()
        .find(|(book, from, to, _)| *book == book_code && (*from..=*to).contains(&chapter))
        .and_then(|row| row.3)
        .map(|(from, to)| Years { from, to })
}

/// The first and the last year of these chapters.
#[must_use]
pub fn span<'a>(chapters: impl IntoIterator<Item = (&'a str, u16)>) -> Option<Years> {
    chapters
        .into_iter()
        .filter_map(|(book, chapter)| chapter_years(book, chapter))
        .reduce(|all, one| Years {
            from: all.from.min(one.from),
            to: all.to.max(one.to),
        })
}

/// `okolo 1406 – 1400 pred Kr.`, `okolo 5 pred Kr. – 8 po Kr.`
#[must_use]
pub fn years_label(Years { from, to }: Years) -> String {
    let era = |year: i32| if year < 0 { "pred Kr." } else { "po Kr." };
    let (first, last) = (from.unsigned_abs(), to.unsigned_abs());
    if from == to {
        format!("okolo {first} {}", era(from))
    } else if era(from) == era(to) {
        format!("okolo {first} – {last} {}", era(to))
    } else {
        format!("okolo {first} {} – {last} {}", era(from), era(to))
    }
}

#[cfg(test)]
#[path = "chronology_tests.rs"]
mod tests;
