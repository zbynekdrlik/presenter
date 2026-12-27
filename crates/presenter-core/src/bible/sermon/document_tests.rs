use super::*;

const TEXT: &str = "\
Žalm 103:2-5 (SEB)
2 prvý verš
3 druhý #verš#

4 tretí
5 štvrtý


Jakub 5:14-15 (SEB)
14 piaty
15 šiesty";

fn verses(place: usize, verse: u16, text: &str) -> Block {
    Block::Verses {
        place,
        verse,
        text: text.to_string(),
    }
}

fn own(text: &str) -> Block {
    Block::Own(text.to_string())
}

fn source(verses: &[(u16, &str)]) -> Vec<SourceVerse> {
    let one = |(verse, text): &(u16, &str)| SourceVerse {
        verse: *verse,
        text: (*text).to_string(),
    };
    verses.iter().map(one).collect()
}

/// The slides one line each: `suffix|1. text`, `own|text`, `-` for an empty one.
fn slides(text: &str) -> Vec<String> {
    let document = Document::read(text);
    let shown = document.shown(&vec![Vec::new(); document.places.len()]);
    let line = |block: ShownBlock| match block {
        ShownBlock::Empty => "-".to_string(),
        ShownBlock::Own(text) => format!("own|{text}"),
        ShownBlock::Verses {
            place,
            verses,
            suffix,
        } => {
            let texts: Vec<String> = verses
                .iter()
                .map(|verse| format!("{}. {}", verse.verse, verse.text))
                .collect();
            let place = &document.places[place];
            format!("{} {suffix}|{}", place.book, texts.join(" "))
        }
    };
    shown.blocks.into_iter().flatten().map(line).collect()
}

#[test]
fn one_empty_row_is_the_next_slide_and_a_second_one_an_empty_slide() {
    let document = Document::read(TEXT);
    let lines: Vec<String> = document.places.iter().map(Place::line).collect();
    assert_eq!(lines, ["Žalm 103:2-5 (SEB)", "Jakub 5:14-15 (SEB)"]);
    assert_eq!(
        document.blocks,
        [
            verses(0, 2, "2 prvý verš\n3 druhý #verš#"),
            verses(0, 4, "4 tretí\n5 štvrtý"),
            Block::Empty,
            verses(1, 14, "14 piaty\n15 šiesty"),
        ]
    );
    assert_eq!(
        slides(TEXT),
        [
            "Žalm 2-3|2. prvý verš 3. druhý VERŠ",
            "Žalm 4-5|4. tretí 5. štvrtý",
            "-",
            "Jakub 14-15|14. piaty 15. šiesty",
        ]
    );
    assert_eq!(document.text(), TEXT);
}

#[test]
fn every_further_empty_row_is_one_more_empty_slide() {
    assert_eq!(slides("Ján 3:16\na\n\n\n\nJán 3:17\nb").len(), 4);
    assert_eq!(slides("\n\nJán 3:16\na")[0], "-");
    // At the end: the row the caret waits on is no empty row yet.
    assert_eq!(slides("Ján 3:16\na\n\n").len(), 1);
    assert_eq!(slides("Ján 3:16\na\n\n\n").len(), 2);
    assert!(slides("").is_empty());
    assert!(slides("\n").is_empty());
}

#[test]
fn an_empty_slide_inside_a_place_keeps_its_verses() {
    assert_eq!(
        slides("Žalm 103:2-3\n2 prvý\n\n\n3 druhý"),
        ["Žalm 2|2. prvý", "-", "Žalm 3|3. druhý"]
    );
}

#[test]
fn a_new_place_needs_no_empty_row() {
    assert_eq!(
        slides("Ján 3:16\na\nJán 3:17\nb"),
        ["Ján 16|16. a", "Ján 17|17. b"]
    );
}

#[test]
fn a_line_after_an_empty_slide_is_the_preachers_own_text() {
    assert_eq!(
        slides(
            "#Úvod#\ndruhý riadok\n\nešte jeden\n\nŽalm 103:2-3\n2 prvý\n\n\nTri veci\n\n3 druhý"
        ),
        [
            "own|ÚVOD\ndruhý riadok",
            "own|ešte jeden",
            "Žalm 2|2. prvý",
            "-",
            "own|Tri veci",
            "Žalm 3|3. druhý",
        ]
    );
}

#[test]
fn without_an_empty_slide_a_line_continues_the_verse_unless_marked() {
    assert_eq!(
        slides("Žalm 103:2-3\n2 prvý\n\npokračuje"),
        ["Žalm 2|2. prvý", "Žalm 2|2. pokračuje"]
    );
    let marked = "Žalm 103:2-3\n2 prvý\n\n—\n3 body\n\n3 druhý";
    assert_eq!(
        slides(marked),
        ["Žalm 2|2. prvý", "own|3 body", "Žalm 3|3. druhý"]
    );
    assert_eq!(Document::read(marked).text(), marked);
}

#[test]
fn a_damaged_place_line_loses_nothing() {
    let damaged = TEXT.replacen("103:2-5", "103", 1);
    assert_eq!(slides(&damaged)[0].split('|').next(), Some("own"));
    assert_eq!(Document::read(&damaged).text(), damaged);
}

#[test]
fn a_place_without_text_gives_no_slide_and_keeps_its_line() {
    let text = "Žalm 103:2-5 (SEB)\n\nJakub 5:14 (SEB)\npiaty";
    assert_eq!(slides(text), ["Jakub 14|14. piaty"]);
    assert_eq!(Document::read(text).text(), text);
    // Its text under an empty row is still its text.
    assert_eq!(slides("Žalm 103:2-3\n\n2 prvý"), ["Žalm 2|2. prvý"]);
    let none = Document::read("Žalm 103:2-5").shown(&[Vec::new()]);
    assert_eq!(none.places, ["2-5"]);
}

#[test]
fn the_labels_come_from_the_words_of_the_bible() {
    let document = Document::read("Žalm 103:2-3\n2 prvý\n\nverš\n3 druhý");
    let shown = document.shown(&[source(&[(2, "prvý verš"), (3, "druhý verš")])]);
    let suffixes: Vec<_> = shown
        .blocks
        .iter()
        .map(|block| match block {
            Some(ShownBlock::Verses { suffix, .. }) => suffix.as_str(),
            _ => "",
        })
        .collect();
    assert_eq!(suffixes, ["2a", "2b-3a"]);
    assert_eq!(shown.places, ["2-3a"]);
}

/// Every order of up to four blocks reads back as the same slides.
#[test]
fn what_is_written_is_read_as_the_same_slides() {
    let places = Document::read(&format!("{TEXT}\n\nJán 3:16")).places;
    let kinds = [
        Block::Empty,
        own("Tri veci"),
        own("2 veci"),
        verses(0, 2, "2 prvý"),
        verses(0, 3, "pokračuje"),
        verses(0, 2, "a\n3 b"),
        verses(2, 16, "jeden verš"),
        verses(1, 14, "14 piaty"),
    ];
    let shown = |document: &Document| {
        let sources = vec![Vec::new(); document.places.len()];
        let blocks = document.shown(&sources).blocks;
        let slides: Vec<(u16, String)> = blocks
            .into_iter()
            .flatten()
            .map(|block| match block {
                ShownBlock::Empty => (0, String::new()),
                ShownBlock::Own(text) => (1, text),
                ShownBlock::Verses { place, verses, .. } => {
                    let texts: Vec<String> = verses
                        .into_iter()
                        .map(|verse| format!("{}. {}", verse.verse, verse.text))
                        .collect();
                    (document.places[place].chapter, texts.join(" "))
                }
            })
            .collect();
        slides
    };
    let mut lists: Vec<Vec<Block>> = vec![Vec::new()];
    for _ in 0..4 {
        lists = lists
            .iter()
            .flat_map(|list| {
                kinds.iter().map(move |kind| {
                    let mut longer = list.clone();
                    longer.push(kind.clone());
                    longer
                })
            })
            .collect();
        for blocks in &lists {
            let document = Document {
                places: places.clone(),
                blocks: blocks.clone(),
            };
            let text = document.text();
            let read = Document::read(&text);
            assert_eq!(shown(&read), shown(&document), "{blocks:?}\n{text}");
            assert_eq!(read.text(), text, "{blocks:?}");
        }
    }
}

#[test]
fn a_moved_block_takes_the_line_of_its_place_along() {
    let mut document = Document::read(TEXT);
    let last = document.blocks.pop().expect("a block");
    document.blocks.insert(1, last);
    assert_eq!(
        document.text(),
        "Žalm 103:2-5 (SEB)\n2 prvý verš\n3 druhý #verš#\n\n\
         Jakub 5:14-15 (SEB)\n14 piaty\n15 šiesty\n\n\
         Žalm 103:2-5 (SEB)\n4 tretí\n5 štvrtý\n\n\n"
    );
}

#[test]
fn the_pieces_to_order_are_the_places_own_texts_and_empty_slides() {
    let document = Document::read(TEXT);
    assert_eq!(document.pieces(), [0..2, 2..3, 3..4]);
    let turned = document.ordered(&[2, 1, 0]).expect("all of them");
    assert_eq!(
        turned.text(),
        "Jakub 5:14-15 (SEB)\n14 piaty\n15 šiesty\n\n\n\
         Žalm 103:2-5 (SEB)\n2 prvý verš\n3 druhý #verš#\n\n4 tretí\n5 štvrtý"
    );
    assert_eq!(document.ordered(&[0, 1]), None);
    assert_eq!(document.ordered(&[0, 0, 1]), None);
}

#[test]
fn a_removed_place_leaves_one_empty_slide_not_two() {
    let text = "Ján 3:16\na\n\n\nJán 3:17\nb\n\n\nJán 3:18\nc";
    let document = Document::read(text);
    assert_eq!(
        document.without_place(1).text(),
        "Ján 3:16\na\n\n\nJán 3:18\nc"
    );
    assert_eq!(
        document.without_place(0).text(),
        "\n\nJán 3:17\nb\n\n\nJán 3:18\nc"
    );
}

#[test]
fn a_place_is_rewritten_whole_and_its_neighbours_stay() {
    let mut document = Document::read(
        "Úvod\n\nŽalm 103:2-3 (SEB)\n2 prvý\n\n\n3 druhý\n\n\nJakub 5:14 (SEB)\npiaty",
    );
    assert_eq!(document.place_text(0), "2 prvý\n\n3 druhý");
    let named = Place {
        translation: Some("ROH".to_string()),
        ..document.places[0].clone()
    };
    document.rewrite_place(0, named, "2 iný\n3 text".to_string());
    assert_eq!(
        document.text(),
        "Úvod\n\nŽalm 103:2-3 (ROH)\n2 iný\n3 text\n\n\nJakub 5:14 (SEB)\npiaty"
    );
}

#[test]
fn one_more_verse_joins_the_first_or_the_last_block() {
    let mut document = Document::read("Žalm 103:3 (SEB)\nprvá časť\n\ndruhá časť");
    document.extend_place(0, Side::After, (4, " štyri "));
    document.extend_place(0, Side::Before, (2, "dva"));
    assert_eq!(
        document.text(),
        "Žalm 103:2-4 (SEB)\n2 dva\n3 prvá časť\n\ndruhá časť\n4 štyri"
    );
}

#[test]
fn the_rows_say_what_they_are() {
    let text = "Žalm 103:2-3\n2 prvý\npokračuje\n\n3 druhý\n\n\n\n—\nmoje\n\n\n";
    assert_eq!(
        rows(text),
        [
            Row::Place,
            Row::Text { number: 1 },
            Row::Text { number: 0 },
            Row::Cut,
            Row::Text { number: 1 },
            Row::Blank,
            Row::EmptySlide,
            Row::EmptySlide,
            Row::OwnText,
            Row::Text { number: 0 },
            Row::Blank,
            Row::EmptySlide,
            Row::Blank,
        ]
    );
    assert_eq!(rows(""), [Row::Blank]);
    // A space before the number belongs to it.
    let indented = "Žalm 103:2-3 (SEB)\n2 a\n 3 b";
    assert_eq!(rows(indented).last(), Some(&Row::Text { number: 2 }));
    assert_eq!(slides(indented), ["Žalm 2-3|2. a 3. b"]);
}

/// `text` with an empty slide put after the block of the byte `caret`.
fn with_empty(text: &str, caret: usize) -> String {
    let (at, inserted) = empty_slide_after(text, caret);
    format!("{}{inserted}{}", &text[..at], &text[at..])
}

#[test]
fn an_empty_slide_goes_after_the_block_the_caret_is_in() {
    let first = TEXT.find("prvý").expect("there");
    assert_eq!(
        slides(&with_empty(TEXT, first))[..3],
        [
            "Žalm 2-3|2. prvý verš 3. druhý VERŠ",
            "-",
            "Žalm 4-5|4. tretí 5. štvrtý"
        ]
    );
    // One more to those that are there.
    let before = TEXT.find("štvrtý").expect("there");
    assert_eq!(slides(&with_empty(TEXT, before))[2..4], ["-", "-"]);
    // At the end of the text, whatever rows wait there.
    for end in ["", "\n", "\n\n"] {
        let text = format!("{TEXT}{end}");
        let slides = slides(&with_empty(&text, text.len()));
        assert_eq!(slides.len(), 5, "{end:?}");
        assert_eq!(slides[4], "-");
    }
    // Between two places with no row between them.
    let text = "Ján 3:16\na\nJán 3:17\nb";
    assert_eq!(
        slides(&with_empty(text, 0)),
        ["Ján 16|16. a", "-", "Ján 17|17. b"]
    );
}

#[test]
fn the_verse_after_an_empty_slide_keeps_its_place() {
    let text = "Ján 3:16 (SEB)\nprvá časť\n\ndruhá časť";
    let changed = with_empty(text, text.find("prvá").expect("there"));
    assert_eq!(
        slides(&changed),
        ["Ján 16|16. prvá časť", "-", "Ján 16|16. druhá časť"]
    );
    assert_eq!(
        changed,
        "Ján 3:16 (SEB)\nprvá časť\n\n\nJán 3:16 (SEB)\ndruhá časť"
    );
    let text = "Ján 3:16-18 (SEB)\n16 a\n17 prvá časť\n\ndruhá časť";
    let changed = with_empty(text, text.find("prvá").expect("there"));
    assert_eq!(
        slides(&changed),
        [
            "Ján 16-17|16. a 17. prvá časť",
            "-",
            "Ján 17|17. druhá časť"
        ]
    );
    assert_eq!(
        changed,
        "Ján 3:16-18 (SEB)\n16 a\n17 prvá časť\n\n\n17 druhá časť"
    );
}

#[test]
fn a_passage_joins_the_end_with_its_own_cuts() {
    let mut document = Document::read("Úvod\n\n\nJán 3:16-17 (SEB)\n16 a\n17 b");
    let place = Place::new("Hebrejom", "HEB", 11, (1, 2), "slk-seb").expect("a book");
    document.append(Document::of_place(&place, "1 Viera\n\n\n\n2 ňou"));
    assert_eq!(
        document.text(),
        "Úvod\n\n\nJán 3:16-17 (SEB)\n16 a\n17 b\n\nHebrejom 11:1-2 (SEB)\n1 Viera\n\n2 ňou"
    );
}
