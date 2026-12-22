use super::{link_pieces, text_refs, LinkPiece, TextLink};

/// `Joz 9:3` → `JOS 9:3`, beside the words of the text it covers.
fn found(text: &str) -> Vec<(String, String)> {
    text_refs(text)
        .into_iter()
        .map(|r| {
            let end = r.verse_end.map(|v| format!("-{v}")).unwrap_or_default();
            (
                text[r.start..r.end].to_string(),
                format!("{} {}:{}{end}", r.book_code, r.chapter, r.verse),
            )
        })
        .collect()
}

fn targets(text: &str) -> Vec<String> {
    found(text).into_iter().map(|(_, target)| target).collect()
}

// The shapes of the articles stored on SNV on 22.12.2026.
#[test]
fn the_ways_the_stored_articles_write_references() {
    for (text, expected) in [
        ("(Mt 4:13; Lk 4:31)", vec!["MAT 4:13", "LUK 4:31"]),
        ("Sdc 18:7, 18", vec!["JDG 18:7", "JDG 18:18"]),
        ("1Sam 3:20", vec!["1SA 3:20"]),
        ("(1 Kr 1:33, 1 Kr 1:38)", vec!["1KI 1:33", "1KI 1:38"]),
        ("1Kráľ 2:8, 1 Kráľ 4:14", vec!["1KI 2:8", "1KI 4:14"]),
        ("1Krľ 3:4–5", vec!["1KI 3:4-5"]),
        ("1 Krn 6:60", vec!["1CH 6:60"]),
        ("Joz 10:1–12, 10:28", vec!["JOS 10:1-12", "JOS 10:28"]),
        ("2Sam 2:12–16, 2 Sam 3:30", vec!["2SA 2:12-16", "2SA 3:30"]),
        ("Ez 27:19 a Iz 10:30", vec!["EZK 27:19", "ISA 10:30"]),
        ("Pies 6:13", vec!["SNG 6:13"]),
        ("Ezd 2:23, Neh 7:27", vec!["EZR 2:23", "NEH 7:27"]),
        ("Skutky apoštolov 9:2", vec!["ACT 9:2"]),
        ("Jozue 9:3-15", vec!["JOS 9:3-15"]),
    ] {
        assert_eq!(targets(text), expected, "{text}");
    }
}

#[test]
fn a_reference_covers_its_own_words_and_knows_where_its_numbers_start() {
    let text = "Mesto (Sdc 18:7, 18) dobyli.";
    let words: Vec<String> = found(text).into_iter().map(|(words, _)| words).collect();
    assert_eq!(words, ["Sdc 18:7", "18"]);
    let refs = text_refs(text);
    assert_eq!(&text[refs[0].numbers..refs[0].end], "18:7");
    assert_eq!(refs[1].numbers, refs[1].start);
}

#[test]
fn numbers_that_are_no_reference_stay_text() {
    for text in [
        "Otvorené je o 10:30.",
        "Mapa v mierke 1:50 a 1:50000.",
        "V 19. storočí tu kopal E. Robinson.",
        "Vykopávky 1956 – 1962 viedol James Pritchard.",
        "Pomer strán 16:9.",
        "Joz 0:3 a Joz 9:0",
        "",
    ] {
        assert_eq!(targets(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn a_number_behind_a_reference_is_a_verse_only_when_it_reads_like_one() {
    assert_eq!(targets("Joz 9:3, 12 rokov neskôr"), ["JOS 9:3"]);
    assert_eq!(targets("Joz 9:3. 12 kameňov"), ["JOS 9:3"]);
    assert_eq!(targets("Joz 9:3, 2 Sam bez verša"), ["JOS 9:3"]);
    assert_eq!(
        targets("Joz 9:3, 9 a 15:1"),
        ["JOS 9:3", "JOS 9:9", "JOS 15:1"]
    );
}

#[test]
fn a_range_over_two_chapters_opens_at_its_start() {
    let text = "Joz 9:3 – 10:2 hovorí";
    assert_eq!(targets("Joz 9:3-10:2 hovorí"), ["JOS 9:3"]);
    assert_eq!(targets(text).first().map(String::as_str), Some("JOS 9:3"));
}

fn link(start: usize, end: usize) -> TextLink {
    TextLink {
        start,
        end,
        label: None,
        book_code: "JOS".into(),
        chapter: 9,
        verse: 3,
        verse_end: None,
    }
}

#[test]
fn a_text_is_cut_at_its_links() {
    let text = "Žili tu (Joz 9:3).\n\nDruhý odsek (Joz 9:3).";
    let first = text.find("Joz").expect("first");
    let second = text.rfind("Joz").expect("second");
    let links = [link(first, first + 7), link(second, second + 7)];
    let paragraph = text.find("\n\n").expect("paragraph");
    assert_eq!(
        link_pieces(text, &links, (0, paragraph)),
        [
            LinkPiece::Text("Žili tu ("),
            LinkPiece::Link("Joz 9:3", &links[0]),
            LinkPiece::Text(")."),
        ]
    );
    assert_eq!(
        link_pieces(text, &links, (paragraph + 2, text.len())),
        [
            LinkPiece::Text("Druhý odsek ("),
            LinkPiece::Link("Joz 9:3", &links[1]),
            LinkPiece::Text(")."),
        ]
    );
}

#[test]
fn links_that_do_not_fit_the_text_are_left_out() {
    let text = "Žili tu";
    // Inside the first letter, past the end, turned round.
    let links = [link(1, 3), link(5, 90), link(6, 4)];
    assert_eq!(
        link_pieces(text, &links, (0, text.len())),
        [LinkPiece::Text(text)]
    );
    assert!(link_pieces(text, &[], (3, 90)).is_empty());
}

#[test]
fn names_shorter_or_other_than_the_usual_ones_count_too() {
    for (text, expected) in [
        ("(Gen 12:8; Num 13:22)", vec!["GEN 12:8", "NUM 13:22"]),
        ("Lev 18:21, Deut 34:3", vec!["LEV 18:21", "DEU 34:3"]),
        ("(Ž 60:1) a Žalm 83:8", vec!["PSA 60:1", "PSA 83:8"]),
    ] {
        assert_eq!(targets(text), expected, "{text}");
    }
}

#[test]
fn a_small_word_before_a_reference_is_no_part_of_it() {
    assert_eq!(
        found("Mt 4:13 i Jn 1:44"),
        [
            ("Mt 4:13".to_string(), "MAT 4:13".to_string()),
            ("Jn 1:44".to_string(), "JHN 1:44".to_string()),
        ]
    );
    for text in ["podľa Mt 4:13", "V Mt 4:13", "pozri Mt 4:13"] {
        assert_eq!(found(text)[0].0, "Mt 4:13", "{text}");
    }
    for text in ["od 9:15 do 18:30", "je 10:30", "asi 2 dni 10:30", "na 9:15"] {
        assert_eq!(targets(text), Vec::<String>::new(), "{text}");
    }
}

#[test]
fn a_second_colon_is_no_crash() {
    assert_eq!(targets("Mk 1:21:28"), ["MRK 1:21"]);
    assert_eq!(targets("Mt 4:13–16: Ježiš"), ["MAT 4:13-16"]);
    assert_eq!(targets("Joz 9:3, 9: zmluva"), ["JOS 9:3", "JOS 9:9"]);
}

#[test]
fn a_range_may_have_spaces_round_its_dash() {
    assert_eq!(targets("Joz 10:1 – 12."), ["JOS 10:1-12"]);
    assert_eq!(targets("Joz 10:1 – 12 kráľov"), ["JOS 10:1"]);
}
