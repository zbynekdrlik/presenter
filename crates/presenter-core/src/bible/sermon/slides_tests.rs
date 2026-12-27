use super::super::render_place;
use super::*;

const TEXT: &str = "\
Úvod

Žalm 103:2-5 (SEB)
2 prvý #verš stojí# tu
3 druhý
4 tretí verš, a dlhý


Jakub 5:14 (SEB)
#jeden# verš";

/// The slides as the server makes them: a block over `limit` words is cut.
fn cut(document: &Document, limit: usize) -> Vec<String> {
    let shown = document.shown(&vec![Vec::new(); document.places.len()]);
    let mut slides = Vec::new();
    for block in shown.blocks.into_iter().flatten() {
        match block {
            ShownBlock::Empty => slides.push(String::new()),
            ShownBlock::Own(text) => slides.push(text),
            ShownBlock::Verses { verses, .. } => {
                let mut slide: Vec<String> = Vec::new();
                let mut words = 0;
                for verse in verses {
                    let mut letter = "";
                    for (at, word) in verse.text.split_whitespace().enumerate() {
                        if words == limit {
                            slides.push(std::mem::take(&mut slide).join(" "));
                            words = 0;
                            letter = if at > 0 { "b" } else { "" };
                        }
                        if at == 0 || slide.is_empty() {
                            slide.push(format!("{}{letter}.", verse.verse));
                        }
                        slide.push(word.to_string());
                        words += 1;
                    }
                }
                slides.push(slide.join(" "));
            }
        }
    }
    slides
}

fn read(text: &str, limit: usize) -> (SermonSlides, Vec<String>) {
    let document = Document::read(text);
    let shown = document.shown(&vec![Vec::new(); document.places.len()]);
    let slides = cut(&document, limit);
    let texts: Vec<&str> = slides.iter().map(String::as_str).collect();
    let read = SermonSlides::new(document, &shown, &texts).expect("its own slides");
    (read, slides)
}

fn changed(text: &str, limit: usize, change: impl FnOnce(&mut SermonSlides)) -> String {
    let (mut slides, _) = read(text, limit);
    change(&mut slides);
    slides.text()
}

#[test]
fn every_slide_knows_its_place_and_nothing_changes_by_itself() {
    let (slides, texts) = read(TEXT, 3);
    assert_eq!(
        texts,
        [
            "Úvod",
            "2. prvý VERŠ STOJÍ",
            "2b. tu 3. druhý 4. tretí",
            "4b. verš, a dlhý",
            "",
            "14. JEDEN verš",
        ]
    );
    let places = [None, Some(0), Some(0), Some(0), None, Some(1)];
    assert_eq!(slides.places(), places);
    for limit in 1..12 {
        assert_eq!(changed(TEXT, limit, |_| ()), TEXT, "{limit}");
    }
}

#[test]
fn slides_of_another_text_are_not_taken_for_its_own() {
    let document = Document::read(TEXT);
    let shown = document.shown(&[Vec::new(), Vec::new()]);
    let slides = cut(&document, 9);
    let texts: Vec<&str> = slides.iter().map(String::as_str).collect();
    let read = |slides: &[&str]| SermonSlides::new(document.clone(), &shown, slides);
    assert!(read(&texts).is_some());
    assert!(read(&texts[1..]).is_none());
    assert!(read(&[&texts[..], &["navyše"]].concat()).is_none());
    let mut other = texts.clone();
    other[1] = "2. prvý";
    assert!(read(&other).is_none());
}

#[test]
fn a_slide_written_again_changes_only_its_own_text() {
    let text = changed(TEXT, 3, |slides| slides.write(1, "2. môj VERŠ STOJÍ"));
    assert_eq!(
        text,
        "Úvod\n\nŽalm 103:2-5 (SEB)\n2 môj #verš stojí#\n\n\
         tu\n3 druhý\n4 tretí verš, a dlhý\n\n\n\
         Jakub 5:14 (SEB)\n#jeden# verš"
    );
    let text = changed(TEXT, 9, |slides| slides.write(3, "14. JEDEN iný"));
    assert!(text.ends_with("Jakub 5:14 (SEB)\n#jeden# iný"), "{text}");
    let text = changed(TEXT, 9, |slides| slides.write(0, "Téma\ndruhý riadok"));
    assert!(text.starts_with("Téma\ndruhý riadok\n\nŽalm"), "{text}");
}

#[test]
fn an_empty_row_in_a_slide_parts_it_and_no_text_is_an_empty_slide() {
    let one = "Žalm 103:2-5 (SEB)\n2 prvý\n3 druhý";
    let part = |typed: &str| changed(one, 9, |slides| slides.write(0, typed));
    assert_eq!(
        part("2. prvý\n\n3. druhý"),
        "Žalm 103:2-5 (SEB)\n2 prvý\n\n3 druhý"
    );
    assert_eq!(
        part("2. prvý\n\n\n3. druhý\n\nešte"),
        "Žalm 103:2-5 (SEB)\n2 prvý\n\n\n3 druhý\n\ndruhý".replace("\n\ndruhý", "\n\nešte")
    );
    assert_eq!(part("  \n "), "\n\n");
    // A number he deleted: still the same verse.
    assert_eq!(part("prvý 3. druhý"), "Žalm 103:2-5 (SEB)\nprvý 3. druhý");
    // One verse has no number in its text.
    let verse = "Ján 3:16 (SEB)\na b";
    let text = changed(verse, 9, |slides| slides.write(0, "16. a\n\n16. b"));
    assert_eq!(text, "Ján 3:16 (SEB)\na\n\nb");
}

#[test]
fn a_number_whose_words_were_deleted_is_no_text() {
    let two = "Žalm 103:2-5 (SEB)\n2 prvý\n3 druhý\n\n4 tretí";
    let write = |slide: usize, typed: &str| changed(two, 9, |slides| slides.write(slide, typed));
    assert_eq!(write(1, "4. "), "Žalm 103:2-5 (SEB)\n2 prvý\n3 druhý\n\n\n");
    assert_eq!(write(1, "4."), write(1, ""));
    let one = "Žalm 103:2-5 (SEB)\n2 prvý\n\n4 tretí";
    assert_eq!(write(0, "2. prvý 3."), one);
    assert_eq!(write(0, "2. prvý\n\n3."), one);
    // Of two verses the first one's words, its number left there.
    let four = "Žalm 103:2-5 (SEB)\n3 tri\n4 štyri\n5 päť";
    let typed = |typed: &str| changed(four, 30, |slides| slides.write(0, typed));
    let without = "Žalm 103:2-5 (SEB)\n3 tri\n5 päť";
    assert_eq!(typed("3. tri 4. 5. päť"), without);
    assert_eq!(typed("3. 4. 5. päť"), "Žalm 103:2-5 (SEB)\n5 päť");
    assert_eq!(typed("4. 5. päť"), "Žalm 103:2-5 (SEB)\n5 päť");
    // A date in a verse keeps all its numbers.
    assert_eq!(
        typed("3. tri 3. 4. 1980 5. päť"),
        "Žalm 103:2-5 (SEB)\n3 tri 3.\n4 1980\n5 päť"
    );
    // The words of a verse may end with a number.
    assert_eq!(
        write(1, "4. deň 10."),
        "Žalm 103:2-5 (SEB)\n2 prvý\n3 druhý\n\n4 deň 10."
    );
}

/// A verse with fewer words than its translation needs slides shows `…` on
/// the slides after its last word.
#[test]
fn a_slide_with_only_the_translation_is_a_part_of_its_verse() {
    let document = Document::read("Ján 3:16-17 (SEB)\n16 Amen\n\n17 iný");
    let shown = document.shown(&[Vec::new()]);
    let slides = ["16a. Amen", "16b. …", "16c. …", "17. iný"];
    let read = || SermonSlides::new(document.clone(), &shown, &slides).expect("its own slides");
    assert_eq!(read().places(), [Some(0); 4]);
    assert_eq!(read().text(), document.text());
    let changed = |change: fn(&mut SermonSlides)| {
        let mut slides = read();
        change(&mut slides);
        slides.text()
    };
    let text = changed(|slides| slides.write(3, "17. môj"));
    assert_eq!(text, "Ján 3:16-17 (SEB)\n16 Amen\n\n17 môj");
    // There are no words of its own to delete or to move.
    assert_eq!(changed(|slides| slides.remove(1)), document.text());
    assert_eq!(changed(|slides| slides.order(&[3, 1, 0, 2])), {
        "Ján 3:16-17 (SEB)\n17 iný\n\n16 Amen"
    });
    let text = changed(|slides| slides.insert(Some(2), Document::read("\n\n")));
    assert_eq!(text, "Ján 3:16-17 (SEB)\n16 Amen\n\n\n17 iný");
    // The verse's own last word may be that sign.
    let own = Document::read("Ján 3:16-17 (SEB)\n16 Amen …\n17 iný");
    let shown_own = own.shown(&[Vec::new()]);
    for slides in [
        &["16a. Amen", "16b. …", "17. iný"][..],
        &["16a. Amen", "16b. …", "16c. …", "17. iný"],
        &["16a. Amen …", "16b. …", "17. iný"],
    ] {
        let read = SermonSlides::new(own.clone(), &shown_own, slides);
        assert_eq!(
            read.expect("its own slides").text(),
            own.text(),
            "{slides:?}"
        );
    }
    // Only after the first part, and only of the same verse.
    let made = |slides: &[&str]| SermonSlides::new(document.clone(), &shown, slides).is_some();
    assert!(!made(&["16a. Amen", "17b. …", "17. iný"]));
    assert!(!made(&["16b. …", "16a. Amen", "17. iný"]));
}

#[test]
fn a_space_before_a_number_or_in_a_mark_changes_nothing_by_itself() {
    let text = "Žalm 103:2-5 (SEB)\n2 # tri veci# a\n 3 druhý #iný #";
    for limit in 1..8 {
        let (mut slides, texts) = read(text, limit);
        let same = Document::read(&slides.text());
        assert_eq!(cut(&same, limit), texts, "{limit}");
        slides.remove(texts.len() - 1);
        let left = cut(&Document::read(&slides.text()), limit);
        assert_eq!(left, texts[..texts.len() - 1], "{limit}");
    }
}

#[test]
fn an_empty_slide_gets_a_text() {
    let text = changed(TEXT, 9, |slides| slides.write(2, "Tri veci"));
    assert!(text.contains("dlhý\n\n—\nTri veci\n\nJakub"), "{text}");
}

#[test]
fn a_deleted_slide_takes_only_its_part() {
    assert_eq!(
        changed(TEXT, 3, |slides| slides.remove(2)),
        "Úvod\n\nŽalm 103:2-5 (SEB)\n2 prvý #verš stojí#\n\n4 verš, a dlhý\n\n\n\
         Jakub 5:14 (SEB)\n#jeden# verš"
    );
    let text = changed(TEXT, 9, |slides| slides.remove(3));
    assert!(text.ends_with("dlhý\n\n\n"), "{text}");
}

#[test]
fn moved_slides_keep_their_place_and_verse() {
    let text = changed(TEXT, 3, |slides| slides.order(&[0, 5, 4, 3, 1, 2]));
    assert_eq!(
        text,
        "Úvod\n\nJakub 5:14 (SEB)\n#jeden# verš\n\n\n\
         Žalm 103:2-5 (SEB)\n4 verš, a dlhý\n\n\
         2 prvý #verš stojí# tu\n3 druhý\n4 tretí"
    );
    // Slides the page did not know stay behind the ones it named.
    let text = changed("Ján 3:16\na\n\nb\n\nc", 9, |slides| slides.order(&[2]));
    assert_eq!(text, "Ján 3:16\nc\n\na\n\nb");
}

#[test]
fn new_slides_go_after_the_one_they_were_asked_for() {
    let text = changed(TEXT, 3, |slides| {
        slides.insert(Some(1), Document::read("\n\n"));
        slides.insert(Some(5), Document::read("Ján 3:16 (ROH)\nc"));
        slides.insert(None, Document::read("\n\nKoniec"));
    });
    assert_eq!(
        text,
        "Úvod\n\nŽalm 103:2-5 (SEB)\n2 prvý #verš stojí#\n\n\n2 tu\n3 druhý\n4 tretí verš, a dlhý\
         \n\n\nJakub 5:14 (SEB)\n#jeden# verš\n\nJán 3:16 (ROH)\nc\n\n\nKoniec"
    );
}

#[test]
fn a_mark_cut_by_two_slides_is_closed_in_both() {
    let text = "Ján 3:16 (SEB)\na #b c d# e";
    assert_eq!(
        changed(text, 2, |slides| slides
            .insert(Some(0), Document::read("\n\n"))),
        "Ján 3:16 (SEB)\na #b#\n\n\nJán 3:16 (SEB)\n#c d# e"
    );
    assert_eq!(changed(text, 2, |slides| slides.remove(9)), text);
}

#[test]
fn marks_come_back_where_the_capitals_stayed() {
    let marks = marks("Pán#ovi# #prvý verš# iný", (1, 1));
    assert_eq!(
        marked_again("PánOVI PRVÝ VERŠ nový", &marks),
        "Pán#ovi prvý verš# nový"
    );
    assert_eq!(marked_again("PRVÝ nový VERŠ", &marks), "#prvý# nový #verš#");
    assert_eq!(marked_again("prvý VEĽKÝ", &marks), "prvý VEĽKÝ");
}

#[test]
fn a_deleted_part_leaves_true_labels() {
    // The words of the Bible say what is missing.
    let source = [super::super::SourceVerse {
        verse: 16,
        text: "a b c d".to_string(),
    }];
    let rendered = render_place(&source, (16, 16), &[(16, "c d")]);
    assert_eq!(rendered.suffix, "16b");
}
