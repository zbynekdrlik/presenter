use super::text_refs;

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
