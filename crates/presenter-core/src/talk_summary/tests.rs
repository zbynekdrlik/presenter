use serde::Deserialize;

use super::*;
use crate::bible::resolver::BookStructure;

#[derive(Deserialize)]
struct BookDto {
    book: String,
    code: String,
    number: u16,
    chapters: Vec<ChapterDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterDto {
    number: u16,
    verse_count: u16,
}

fn structure(json: &str) -> Versification {
    let books: Vec<BookDto> = serde_json::from_str(json).unwrap();
    Versification::new(
        books
            .into_iter()
            .map(|book| {
                let mut chapters = book.chapters;
                chapters.sort_by_key(|chapter| chapter.number);
                let mut verse_counts =
                    vec![0; usize::from(chapters.last().map_or(0, |c| c.number))];
                for chapter in chapters {
                    verse_counts[usize::from(chapter.number) - 1] = chapter.verse_count;
                }
                BookStructure {
                    code: book.code,
                    number: book.number,
                    name: book.book,
                    verse_counts,
                }
            })
            .collect(),
    )
}

fn seb() -> Versification {
    structure(include_str!(
        "../bible/resolver/testdata/structure-slk-seb.json"
    ))
}

fn kjv() -> Versification {
    structure(include_str!(
        "../bible/resolver/testdata/structure-eng-kjv.json"
    ))
}

#[test]
fn every_youtube_link_shape_gives_the_video_id() {
    let id = Some("5Ct8xlTMhiY".to_string());
    for link in [
        "https://www.youtube.com/watch?v=5Ct8xlTMhiY",
        "https://youtube.com/watch?feature=share&v=5Ct8xlTMhiY&t=120",
        "http://m.youtube.com/watch?v=5Ct8xlTMhiY#top",
        "https://youtu.be/5Ct8xlTMhiY?si=abc",
        "youtu.be/5Ct8xlTMhiY",
        "https://www.youtube.com/live/5Ct8xlTMhiY?feature=shared",
        "https://www.youtube.com/shorts/5Ct8xlTMhiY",
        "https://www.youtube.com/embed/5Ct8xlTMhiY",
        "  5Ct8xlTMhiY  ",
    ] {
        assert_eq!(video_id(link), id, "{link}");
    }
}

#[test]
fn another_site_or_a_broken_id_is_refused() {
    for link in [
        "https://vimeo.com/123456789",
        "https://example.com/watch?v=5Ct8xlTMhiY",
        "https://www.youtube.com/watch?v=short",
        "https://www.youtube.com/channel/UC1234567890",
        "https://youtu.be/5Ct8xlTMhi;rm",
        "",
        "not a link",
    ] {
        assert_eq!(video_id(link), None, "{link}");
    }
}

#[test]
fn time_links_and_clocks() {
    assert_eq!(
        time_link("5Ct8xlTMhiY", 754),
        "https://youtu.be/5Ct8xlTMhiY?t=754"
    );
    assert_eq!(clock(0), "0:00");
    assert_eq!(clock(754), "12:34");
    assert_eq!(clock(8258), "2:17:38");
}

const JSON3: &str = r#"{"wireMagic":"pb3","events":[
  {"tStartMs":0,"dDurationMs":120000,"id":1,"wpWinPosId":1,"wsWinStyleId":1},
  {"tStartMs":22500,"dDurationMs":4300,"wWinId":1,"segs":[{"utf8":"I'll"},{"utf8":" never","tOffsetMs":100},{"utf8":" forget"}]},
  {"tStartMs":24000,"wWinId":1,"aAppend":1,"segs":[{"utf8":"\n"}]},
  {"tStartMs":26100,"dDurationMs":2000,"wWinId":1,"segs":[{"utf8":"Proverbs  29:18 says"}]},
  {"tStartMs":61000,"dDurationMs":2000,"wWinId":1,"segs":[{"utf8":"law number two"}]}
]}"#;

#[test]
fn json3_events_become_timed_lines_without_breaks_or_styles() {
    let lines = caption_lines(JSON3).unwrap();
    assert_eq!(
        lines,
        vec![
            CaptionLine {
                start_s: 22,
                text: "I'll never forget".into()
            },
            CaptionLine {
                start_s: 26,
                text: "Proverbs 29:18 says".into()
            },
            CaptionLine {
                start_s: 61,
                text: "law number two".into()
            },
        ]
    );
}

#[test]
fn a_file_with_no_words_or_no_json_is_an_error() {
    assert_eq!(
        caption_lines(r#"{"events":[{"tStartMs":0,"segs":[{"utf8":"\n"}]}]}"#),
        Err(CaptionError::Empty)
    );
    assert!(matches!(
        caption_lines("<html>"),
        Err(CaptionError::Format(_))
    ));
}

#[test]
fn lines_join_into_stamped_paragraphs() {
    let lines = caption_lines(JSON3).unwrap();
    let paras = paragraphs(&lines, PARAGRAPH_SECONDS);
    assert_eq!(paras.len(), 2, "22 s and 26 s join, 61 s starts a new one");
    assert_eq!(paras[0].text, "I'll never forget Proverbs 29:18 says");
    assert_eq!(
        transcript_text(&paras),
        "[0:22] I'll never forget Proverbs 29:18 says\n[1:01] law number two"
    );
}

const ANSWER: &str = r#"{"meaning_sk":"  Vízia  je od Boha. ","points":[
  {"title":"Zákon 2: Vízia rastie","verses":[],"key_sentence":"law two","summary_sk":"B","start_s":900},
  {"title":"Zákon 1: Bez vízie ľud hynie","verses":["Proverbs 29:18"," ","Habakkuk 2:2-3"],
   "key_sentence":"Where there is no vision","summary_sk":"A","start_s":120},
  {"title":"  ","verses":[],"key_sentence":"","summary_sk":"","start_s":5}
]}"#;

#[test]
fn an_answer_is_tidied_sorted_and_cut_to_the_video() {
    let answer = parse_answer(ANSWER, Some(600)).unwrap();
    assert_eq!(answer.meaning_sk, "Vízia je od Boha.");
    let titles: Vec<_> = answer.points.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Zákon 1: Bez vízie ľud hynie", "Zákon 2: Vízia rastie"]
    );
    assert_eq!(
        answer.points[0].verses,
        ["Proverbs 29:18", "Habakkuk 2:2-3"]
    );
    assert_eq!(
        answer.points[1].start_s, 600,
        "a time past the end is the end"
    );
}

#[test]
fn a_fenced_answer_parses_and_an_empty_one_is_refused() {
    let fenced = format!("```json\n{ANSWER}\n```");
    assert_eq!(parse_answer(&fenced, None).unwrap().points.len(), 2);
    assert_eq!(
        parse_answer(r#"{"meaning_sk":"x","points":[]}"#, None),
        Err(AnswerError::NoPoints)
    );
    assert!(matches!(
        parse_answer("no json", None),
        Err(AnswerError::Format(_))
    ));
}

#[test]
fn verses_bind_to_the_main_translation_then_the_kjv() {
    let (seb, kjv) = (seb(), kjv());
    let sources = [("slk-seb", &seb), ("eng-kjv", &kjv)];
    let proverbs = bind_verse("Proverbs 29:18", &sources);
    assert_eq!(proverbs.translation.as_deref(), Some("slk-seb"));
    assert_eq!(proverbs.book_code.as_deref(), Some("PRO"));
    assert_eq!(proverbs.chapters[0].verse_start, 18);
    let corinthians = bind_verse("1 Corinthians 13:4-7", &sources);
    assert_eq!(corinthians.book_code.as_deref(), Some("1CO"));
    assert_eq!(
        (
            corinthians.chapters[0].verse_start,
            corinthians.chapters[0].verse_end
        ),
        (4, 7)
    );
    let romans = bind_verse("Romans 8", &sources);
    assert_eq!(romans.chapters[0].verse_start, 1, "a whole chapter");
    let unknown = bind_verse("Hezekiah 3:16", &sources);
    assert_eq!(unknown.translation, None);
    assert_eq!(unknown.label, "Hezekiah 3:16");
}

#[test]
fn a_bound_answer_keeps_every_point_and_verse() {
    let (seb, kjv) = (seb(), kjv());
    let answer = parse_answer(ANSWER, None).unwrap();
    let body = bind_answer(&answer, &[("slk-seb", &seb), ("eng-kjv", &kjv)]);
    assert_eq!(body.points.len(), 2);
    assert_eq!(body.points[0].verses.len(), 2);
    assert_eq!(body.points[0].verses[1].book_code.as_deref(), Some("HAB"));
    let wire = serde_json::to_value(&body).unwrap();
    assert_eq!(wire["points"][0]["startS"], 120);
    assert_eq!(wire["points"][0]["summarySk"], "A");
}

#[test]
fn statuses_round_trip() {
    for status in [
        SummaryStatus::Running,
        SummaryStatus::Ready,
        SummaryStatus::Failed,
    ] {
        assert_eq!(SummaryStatus::parse(status.as_str()), Some(status));
    }
    assert_eq!(SummaryStatus::parse("x"), None);
}

#[test]
fn the_schema_requires_every_field_the_page_reads() {
    let schema = answer_schema();
    let item = &schema["json_schema"]["schema"]["properties"]["points"]["items"];
    let required: Vec<_> = item["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(
        required,
        ["title", "verses", "key_sentence", "summary_sk", "start_s"]
    );
    assert_eq!(schema["json_schema"]["strict"], true);
}
