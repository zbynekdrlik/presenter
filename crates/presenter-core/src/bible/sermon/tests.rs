//! #851 P1: the sermon core rules (spec §7.2–§7.3, §14 "presenter-core").

use super::*;
use chrono::NaiveDate;

/// SEB Heb 11:1, the mockup's example (12 tokens).
const HEB_11_1: &str = "Viera je zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,";

fn source(verses: &[(u16, &str)]) -> Vec<SourceVerse> {
    verses
        .iter()
        .map(|(verse, text)| SourceVerse {
            verse: *verse,
            text: (*text).to_string(),
        })
        .collect()
}

fn edits(entries: &[(u16, &[u16], &[u16])]) -> WordMarks {
    WordMarks(
        entries
            .iter()
            .map(|(verse, deleted, emphasized)| {
                let verse_edits = VerseMarks {
                    deleted: deleted.to_vec(),
                    emphasized: emphasized.to_vec(),
                };
                (*verse, verse_edits)
            })
            .collect(),
    )
}

fn date(text: &str) -> NaiveDate {
    NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("date")
}

#[test]
fn short_codes_and_labels() {
    assert_eq!(translation_short_code("slk-seb"), "SEB");
    assert_eq!(translation_short_code("eng-kjv"), "KJV");
    assert_eq!(translation_short_code("kjv"), "KJV");
    assert_eq!(
        item_label("Deuteronómium", 28, "20a", "slk-seb"),
        "Deuteronómium 28:20a (SEB)"
    );
}

#[test]
fn suffix_joins_runs_and_marks_only_their_edges() {
    let plain: Vec<VerseMark> = [5, 6, 7, 9].into_iter().map(VerseMark::plain).collect();
    assert_eq!(verse_suffix(&plain), "5-7, 9");
    let edges = [
        VerseMark {
            verse: 16,
            start_cut: true,
            end_cut: false,
        },
        VerseMark::plain(17),
        VerseMark {
            verse: 18,
            start_cut: false,
            end_cut: true,
        },
    ];
    assert_eq!(verse_suffix(&edges), "16b-18a");
    let single = [VerseMark {
        verse: 1,
        start_cut: false,
        end_cut: true,
    }];
    assert_eq!(verse_suffix(&single), "1a");
    let both = [VerseMark {
        verse: 1,
        start_cut: true,
        end_cut: true,
    }];
    assert_eq!(verse_suffix(&both), "1");
    assert_eq!(verse_suffix(&[]), "");
}

#[test]
fn default_date_is_the_next_sunday_or_today_on_a_sunday() {
    assert_eq!(default_service_date(date("2026-10-14")), date("2026-10-18"));
    assert_eq!(default_service_date(date("2026-10-18")), date("2026-10-18"));
    assert_eq!(default_service_date(date("2026-10-17")), date("2026-10-18"));
    assert_eq!(default_service_date(date("2026-10-19")), date("2026-10-25"));
    assert_eq!(
        default_sermon_title(date("2026-10-19")),
        "Kázeň 19. 10. 2026"
    );
}

#[test]
fn json_shapes_match_the_stored_columns() {
    let stored = edits(&[(1, &[7, 8], &[0])]);
    let json = serde_json::to_string(&stored).expect("serialize");
    assert_eq!(json, r#"{"1":{"deleted":[7,8],"emphasized":[0]}}"#);
    assert_eq!(
        serde_json::from_str::<WordMarks>(&json).expect("parse"),
        stored
    );
    let partial: WordMarks = serde_json::from_str(r#"{"3":{"deleted":[1]}}"#).expect("parse");
    assert_eq!(partial, edits(&[(3, &[1], &[])]));
    let verse = serde_json::to_string(&source(&[(1, "Viera")])).expect("serialize");
    assert_eq!(verse, r#"[{"verse":1,"text":"Viera"}]"#);
}

/// The passage `source` as the text `edited` shows it (None = the Bible's own).
fn render_item(source: &[SourceVerse], edited: Option<&str>) -> RenderedPlace {
    let verse = |verse: Option<&SourceVerse>| verse.expect("a verse").verse;
    let verses = (verse(source.first()), verse(source.last()));
    let own = source_text(verses, source);
    let text = edited.unwrap_or(&own);
    let read = Document::read(&format!("Žalm 1:{}-{}\n{text}", verses.0, verses.1));
    let blocks: Vec<(u16, &str)> = read
        .blocks
        .iter()
        .filter_map(|block| match block {
            Block::Verses { verse, text, .. } => Some((*verse, text.as_str())),
            _ => None,
        })
        .collect();
    render_place(source, verses, &blocks)
}

/// An item stored with word marks (before #1111) as it is shown now.
fn marked(source: &[SourceVerse], marks: &WordMarks) -> RenderedPlace {
    render_item(source, text_of_marks(source, marks).as_deref())
}

fn texts(item: &RenderedPlace) -> Vec<(u16, &str)> {
    item.blocks
        .iter()
        .flat_map(|block| &block.verses)
        .map(|verse| (verse.verse, verse.text.as_str()))
        .collect()
}

#[test]
fn the_mockup_example_cuts_to_1a_with_emphasis() {
    let item = marked(
        &source(&[(1, HEB_11_1)]),
        &edits(&[(1, &[7, 8, 9, 10, 11], &[0])]),
    );
    assert_eq!(texts(&item), [(1, "VIERA je zárukou toho, v čo dúfame")]);
    assert_eq!(item.suffix, "1a");
    assert_eq!(
        item_label("Hebrejom", 11, &item.suffix, "slk-seb"),
        "Hebrejom 11:1a (SEB)"
    );
}

#[test]
fn a_start_cut_is_b_in_the_original_case() {
    let item = marked(&source(&[(1, HEB_11_1)]), &edits(&[(1, &[0, 1], &[])]));
    assert_eq!(
        texts(&item),
        [(
            1,
            "zárukou toho, v čo dúfame, a zdôvodnením toho, čo nevidíme,"
        )]
    );
    assert_eq!(item.suffix, "1b");
}

#[test]
fn a_range_cut_at_both_edges_is_b_to_a() {
    let item = marked(
        &source(&[
            (16, "Prvý verš má päť slov."),
            (17, "Druhý verš ostáva celý."),
            (18, "Tretí verš končí čiarkou, a pokračuje"),
        ]),
        &edits(&[(16, &[0], &[]), (18, &[4, 5], &[])]),
    );
    assert_eq!(
        texts(&item),
        [
            (16, "verš má päť slov."),
            (17, "Druhý verš ostáva celý."),
            (18, "Tretí verš končí čiarkou"),
        ]
    );
    assert_eq!(item.suffix, "16b-18a");
}

#[test]
fn a_gap_inside_a_verse_reads_as_an_ellipsis() {
    let item = marked(&source(&[(1, HEB_11_1)]), &edits(&[(1, &[3, 4, 5], &[])]));
    assert_eq!(
        texts(&item),
        [(
            1,
            "Viera je zárukou … dúfame, a zdôvodnením toho, čo nevidíme,"
        )]
    );
    assert_eq!(item.suffix, "1");
}

#[test]
fn one_verse_cut_at_both_ends_has_ellipses_and_no_letter() {
    let item = marked(&source(&[(1, HEB_11_1)]), &edits(&[(1, &[0, 1, 11], &[])]));
    assert_eq!(
        texts(&item),
        [(1, "… zárukou toho, v čo dúfame, a zdôvodnením toho, čo …")]
    );
    assert_eq!(item.suffix, "1");
}

#[test]
fn inner_edges_get_ellipses_but_never_after_a_full_stop() {
    let item = marked(
        &source(&[
            (16, "Prvý verš končí bodkou. A pokračuje"),
            (17, "Stredný verš má na začiatku aj na konci niečo navyše,"),
            (18, "Posledný verš."),
        ]),
        &edits(&[(16, &[4, 5], &[]), (17, &[0, 9], &[])]),
    );
    assert_eq!(
        texts(&item),
        [
            (16, "Prvý verš končí bodkou."),
            (17, "… verš má na začiatku aj na konci niečo …"),
            (18, "Posledný verš."),
        ]
    );
    assert_eq!(item.suffix, "16-18");
}

#[test]
fn a_struck_verse_splits_the_label() {
    let item = marked(
        &source(&[
            (5, "a b,"),
            (6, "c d"),
            (7, "e f, g"),
            (8, "h i"),
            (9, "j k"),
        ]),
        &edits(&[(7, &[2], &[]), (8, &[0, 1], &[])]),
    );
    assert_eq!(
        texts(&item),
        [(5, "a b,"), (6, "c d"), (7, "e f"), (9, "j k")]
    );
    assert_eq!(item.suffix, "5-7a, 9");
}

#[test]
fn an_end_cut_drops_a_trailing_dash_or_comma_but_adds_no_period() {
    let item = marked(
        &source(&[(
            20,
            "Zošle kliatbu na všetko, čo budeš podnikať — až kým nezahynieš",
        )]),
        &edits(&[(20, &[8, 9, 10], &[])]),
    );
    assert_eq!(
        texts(&item),
        [(20, "Zošle kliatbu na všetko, čo budeš podnikať")]
    );
    assert_eq!(item.suffix, "20a");
}

#[test]
fn an_item_with_every_token_struck_renders_nothing() {
    let item = marked(
        &source(&[(1, "a b"), (2, "c d")]),
        &edits(&[(1, &[0, 1], &[]), (2, &[0, 1], &[])]),
    );
    assert!(texts(&item).is_empty());
    assert_eq!(item.suffix, "1-2");
}

#[test]
fn emphasis_is_unicode_upper_case_and_struck_beats_emphasized() {
    let item = marked(
        &source(&[(14, "aby sme skrze vieru dostali prisľúbeného Ducha.")]),
        &edits(&[(14, &[], &[3, 4, 5])]),
    );
    assert_eq!(
        texts(&item),
        [(14, "aby sme skrze VIERU DOSTALI PRISĽÚBENÉHO Ducha.")]
    );
    let struck = marked(&source(&[(1, HEB_11_1)]), &edits(&[(1, &[2, 0], &[0, 4])]));
    assert_eq!(
        texts(&struck),
        [(
            1,
            "je … toho, V čo dúfame, a zdôvodnením toho, čo nevidíme,"
        )]
    );
}

/// ROH and SEVP write the dash as a spaced hyphen (a made-up sentence in the
/// same shape; the module text is private).
const SPACED_HYPHEN: &str = "Prišli sme domov - dvere boli otvorené";

#[test]
fn an_end_cut_drops_a_spaced_hyphen_but_never_a_hyphen_inside_a_word() {
    let run_end = marked(
        &source(&[(1, SPACED_HYPHEN)]),
        &edits(&[(1, &[4, 5, 6], &[])]),
    );
    assert_eq!(texts(&run_end), [(1, "Prišli sme domov")]);
    assert_eq!(run_end.suffix, "1a");
    let inner = marked(
        &source(&[(1, SPACED_HYPHEN), (2, "Vošli sme dnu.")]),
        &edits(&[(1, &[4, 5, 6], &[])]),
    );
    assert_eq!(
        texts(&inner),
        [(1, "Prišli sme domov …"), (2, "Vošli sme dnu.")]
    );
    assert_eq!(inner.suffix, "1-2");
    let suspended = marked(
        &source(&[(1, "Stavby nad- a podzemné")]),
        &edits(&[(1, &[2, 3], &[])]),
    );
    assert_eq!(texts(&suspended), [(1, "Stavby nad-")]);
    let joined = marked(
        &source(&[(1, "Videli Bar-Jonu pri mori")]),
        &edits(&[(1, &[2, 3], &[])]),
    );
    assert_eq!(texts(&joined), [(1, "Videli Bar-Jonu")]);
}

#[test]
fn an_end_cut_that_keeps_only_a_dash_keeps_the_dash() {
    let kept = text_of_marks(&source(&[(1, "— a b")]), &edits(&[(1, &[1, 2], &[])]));
    assert_eq!(kept.as_deref(), Some("—"));
}

#[test]
fn a_sentence_end_before_a_closing_quote_or_bracket_gets_no_ellipsis() {
    let item = marked(
        &source(&[
            (1, "Povedal: (Toto je koniec.) A potom odišiel"),
            (2, "Zvolal: „Poď sem!“ a čakal"),
            (3, "Spýtal sa: «Kto si?» a mlčal"),
            (4, "Odpísal: ‚Áno, prídem.’ a odišiel"),
            (5, "Spomenul (iné slovo) a ďalej"),
            (6, "Koniec."),
        ]),
        &edits(&[
            (1, &[4, 5, 6], &[]),
            (2, &[3, 4], &[]),
            (3, &[4, 5], &[]),
            (4, &[3, 4], &[]),
            (5, &[3, 4], &[]),
        ]),
    );
    assert_eq!(
        texts(&item),
        [
            (1, "Povedal: (Toto je koniec.)"),
            (2, "Zvolal: „Poď sem!“"),
            (3, "Spýtal sa: «Kto si?»"),
            (4, "Odpísal: ‚Áno, prídem.’"),
            (5, "Spomenul (iné slovo) …"),
            (6, "Koniec."),
        ]
    );
    assert_eq!(item.suffix, "1-6");
    let more = marked(
        &source(&[
            (1, "Riekol: “Choď.” a išiel"),
            (2, "Dodal: 'Hneď.' a stál"),
            (3, "Zapísal [toto.] a viac"),
            (4, "Amen."),
        ]),
        &edits(&[(1, &[2, 3], &[]), (2, &[2, 3], &[]), (3, &[2, 3], &[])]),
    );
    assert_eq!(
        texts(&more),
        [
            (1, "Riekol: “Choď.”"),
            (2, "Dodal: 'Hneď.'"),
            (3, "Zapísal [toto.]"),
            (4, "Amen."),
        ]
    );
    assert_eq!(more.suffix, "1-4");
}

#[test]
fn an_item_without_marks_is_the_bibles_own_text() {
    let heb = source(&[(1, HEB_11_1)]);
    assert_eq!(text_of_marks(&heb, &WordMarks::default()), None);
    assert_eq!(text_of_marks(&heb, &edits(&[(1, &[], &[])])), None);
    let item = render_item(&heb, None);
    assert_eq!(texts(&item), [(1, HEB_11_1)]);
    assert_eq!(item.suffix, "1");
}

#[test]
fn old_marks_read_as_one_text_the_preacher_can_go_on_with() {
    let verses = source(&[(1, "Prvý verš má slová."), (2, "Druhý verš, a viac.")]);
    assert_eq!(
        text_of_marks(&verses, &edits(&[(1, &[], &[1]), (2, &[2, 3], &[])])).as_deref(),
        Some("1 Prvý #verš# má slová.\n2 Druhý verš")
    );
    assert_eq!(
        text_of_marks(&verses[..1], &edits(&[(1, &[0, 1, 2, 3], &[])])).as_deref(),
        Some("")
    );
}

/// Every block of `edited` with its label.
fn blocks_of(source: &[SourceVerse], edited: &str) -> Vec<(String, String)> {
    render_item(source, Some(edited))
        .blocks
        .iter()
        .map(|block| {
            let texts: Vec<String> = block
                .verses
                .iter()
                .map(|verse| format!("{}. {}", verse.verse, verse.text))
                .collect();
            (block.suffix.clone(), texts.join(" "))
        })
        .collect()
}

fn pairs(blocks: &[(&str, &str)]) -> Vec<(String, String)> {
    blocks
        .iter()
        .map(|(suffix, text)| ((*suffix).to_string(), (*text).to_string()))
        .collect()
}

/// #1111 (owner 23.12.2026): an empty line = the verse stands alone.
#[test]
fn an_empty_line_makes_blocks_with_labels_of_their_own() {
    let verses = source(&[(5, "jeden dva"), (6, "tri štyri"), (7, "päť šesť")]);
    assert_eq!(
        blocks_of(&verses, "5 jeden dva\n6 tri štyri\n\n7 päť #šesť#"),
        pairs(&[("5-6", "5. jeden dva 6. tri štyri"), ("7", "7. päť ŠESŤ")])
    );
    assert_eq!(
        render_item(&verses, Some("5 jeden dva\n\n7 päť")).suffix,
        "5, 7a"
    );
}

#[test]
fn a_verse_parted_by_an_empty_line_reads_a_and_b() {
    let verses = source(&[(16, "a teraz a potom a nakoniec")]);
    let text = "a teraz\n\na potom\n\na nakoniec";
    assert_eq!(
        blocks_of(&verses, text),
        pairs(&[
            ("16a", "16. a teraz"),
            ("16", "16. a potom"),
            ("16b", "16. a nakoniec")
        ])
    );
    assert_eq!(render_item(&verses, Some(text)).suffix, "16");
}

#[test]
fn a_replaced_word_is_no_cut_and_a_missing_edge_is() {
    let heb = source(&[(1, HEB_11_1)]);
    let suffix = |text: &str| render_item(&heb, Some(text)).suffix;
    assert_eq!(
        suffix("Dôvera je zárukou toho, v čo dúfame, a istotou"),
        "1"
    );
    assert_eq!(suffix("Viera je #zárukou#"), "1a");
    assert_eq!(suffix("... čo nevidíme!"), "1b");
    assert_eq!(suffix("celkom iné slová"), "1");
}

#[test]
fn a_line_without_a_number_continues_the_verse_before_it() {
    let verses = source(&[(1, "prvý verš"), (2, "druhý verš")]);
    assert_eq!(
        blocks_of(&verses, "Úvod\n1 prvý\nverš\n2\n\ndruhý verš"),
        pairs(&[("1", "1. Úvod prvý verš"), ("2", "2. druhý verš")])
    );
}

#[test]
fn an_empty_text_shows_nothing_and_names_the_range() {
    let item = render_item(&source(&[(1, "a"), (2, "b")]), Some(" \n"));
    assert!(texts(&item).is_empty());
    assert_eq!(item.suffix, "1-2");
}

#[test]
fn the_own_text_is_what_the_editing_starts_from() {
    let verses = source(&[(1, "prvý"), (2, "druhý")]);
    let text = source_text((1, 2), &verses);
    assert_eq!(text, "1 prvý\n2 druhý");
    assert_eq!(
        render_item(&verses, Some(&text)),
        render_item(&verses, None)
    );
    assert_eq!(source_text((1, 1), &verses[..1]), "prvý");
}

#[test]
fn a_kept_end_that_starts_like_the_verse_is_still_a_cut_start() {
    let verse = source(&[(16, "A Ježiš vošiel do domu a uzdravil ich")]);
    assert_eq!(render_item(&verse, Some("a uzdravil ich")).suffix, "16b");
    // The words that stand together win, wherever the lone twin is.
    assert_eq!(render_item(&verse, Some("A Ježiš vošiel")).suffix, "16a");
    assert_eq!(
        render_item(&verse, Some("A Ježiš uzdravil ich")).suffix,
        "16"
    );
}
