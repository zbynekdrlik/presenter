use super::*;
use chrono::TimeZone;
use serde_json::Value;

fn at(second: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 22, 9, 30, second)
        .single()
        .unwrap()
}

/// A token at `ms` (60 ms long) of its connection.
fn tok(text: &str, ms: u64, is_final: bool) -> AsrToken {
    AsrToken {
        text: text.into(),
        start_ms: Some(ms),
        end_ms: Some(ms + 60),
        confidence: 0.9,
        is_final,
        language: Some("en".into()),
        is_translation: false,
        untranslated: false,
        spoken: None,
    }
}

fn fin(text: &str, ms: u64) -> AsrToken {
    tok(text, ms, true)
}

fn part(text: &str, ms: u64) -> AsrToken {
    tok(text, ms, false)
}

fn batch(connection: u32, offset_ms: u64, tokens: Vec<AsrToken>) -> TokenBatch {
    TokenBatch {
        connection,
        offset_ms,
        tokens,
        received_at: at(1),
    }
}

/// Finals of one connection (offset 0), one batch, at successive times.
fn finals(texts: &[&str]) -> TokenBatch {
    let tokens = texts
        .iter()
        .enumerate()
        .map(|(i, text)| fin(text, i as u64 * 100))
        .collect();
    batch(1, 0, tokens)
}

fn texts(output: &AssemblyOutput) -> Vec<&str> {
    output.closed.iter().map(|s| s.text.as_str()).collect()
}

#[test]
fn finals_append_and_partials_replace_the_tail() {
    let mut a = TranscriptAssembler::new();
    let out = a.apply(batch(1, 0, vec![part("B", 960)]));
    assert_eq!(
        out.tail,
        Some(TailText {
            final_text: String::new(),
            partial_text: "B".into(),
            start_ms: Some(960),
            language: Some("en".into()),
            translation: None,
            slovak_at: None,
        })
    );
    let out = a.apply(batch(1, 0, vec![part("B", 960), part("eca", 1020)]));
    assert_eq!(out.tail.unwrap().partial_text, "Beca");
    let out = a.apply(batch(
        1,
        0,
        vec![
            fin("B", 960),
            fin("eca", 1020),
            part("use", 1080),
            part(" of", 1200),
        ],
    ));
    assert!(out.closed.is_empty());
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "Beca");
    assert_eq!(tail.partial_text, "use of");
    assert_eq!(tail.start_ms, Some(960));
    // The same response again changes nothing; an empty one clears the partial.
    let again = a.apply(batch(1, 0, vec![part("use", 1080), part(" of", 1200)]));
    assert_eq!(again.tail, None);
    let out = a.apply(batch(1, 0, vec![]));
    assert_eq!(out.tail.unwrap().partial_text, "");
}

#[test]
fn a_period_closes_only_when_the_next_final_starts_a_word() {
    let mut a = TranscriptAssembler::new();
    let out = a.apply(finals(&[
        "Read", " John", " 5", ":", "13", " and", " verse", " 5", ".", "13", " now",
    ]));
    assert!(out.closed.is_empty(), "{:?}", texts(&out));
    // A period inside a token run ("Dr" "." "J") does not close; an
    // abbreviation followed by a space ("Dr." " Smith") does — the accepted
    // rule of Decision 7 (no abbreviation list).
    let out = a.apply(finals(&[" Dr", ".", "J", " said", " it", "."]));
    assert!(out.closed.is_empty());
    // The pending period waits for the next final.
    let out = a.apply(finals(&[" Then"]));
    assert_eq!(
        texts(&out),
        ["Read John 5:13 and verse 5.13 now Dr.J said it."]
    );
    assert_eq!(out.tail.unwrap().final_text, "Then");
}

#[test]
fn a_closing_quote_after_the_period_still_closes() {
    assert!(ends_sentence("He said “Go.”"));
    assert!(ends_sentence("Really?\" "));
    assert!(ends_sentence("(see John 3:16.)"));
    assert!(ends_sentence("and so…"));
    assert!(!ends_sentence("John 5:13"));
    assert!(!ends_sentence("well,"));
    let mut a = TranscriptAssembler::new();
    let out = a.apply(finals(&[
        "He", " said", " “", "Go", "!", "”", " We", " went",
    ]));
    assert_eq!(texts(&out), ["He said “Go!”"]);
}

#[test]
fn twenty_words_close_at_a_word_boundary_not_inside_a_word() {
    let mut a = TranscriptAssembler::new();
    let mut words: Vec<String> = (1..=19).map(|i| format!(" w{i}")).collect();
    words[0] = "w1".into();
    // The 20th word comes in two pieces, then the 21st word.
    words.extend([" twen".to_owned(), "tieth".to_owned(), " next".to_owned()]);
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let out = a.apply(finals(&refs));
    assert_eq!(out.closed.len(), 1);
    let sentence = &out.closed[0].text;
    assert!(sentence.ends_with(" twentieth"), "{sentence}");
    assert_eq!(sentence.split_whitespace().count(), MAX_SENTENCE_WORDS);
    assert_eq!(out.tail.unwrap().final_text, "next");
}

#[test]
fn end_marker_closes_the_open_sentence_and_is_never_text() {
    let mut a = TranscriptAssembler::new();
    let out = a.apply(batch(
        1,
        0,
        vec![
            fin("We", 0),
            fin(" pray", 100),
            fin(END_MARKER, 200),
            part(" A", 900),
        ],
    ));
    assert_eq!(texts(&out), ["We pray"]);
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "");
    assert_eq!(tail.partial_text, "A");
    // A non-final marker is never text either.
    let out = a.apply(batch(1, 0, vec![part(END_MARKER, 950)]));
    assert_eq!(out.tail.unwrap().partial_text, "");
}

#[test]
fn fin_closes_the_open_sentence_and_is_never_text() {
    let mut a = TranscriptAssembler::new();
    a.apply(finals(&["and", " the", " last", " words"]));
    let out = a.apply(batch(1, 0, vec![fin(FIN_MARKER, 0)]));
    assert_eq!(texts(&out), ["and the last words"]);
    assert_eq!(out.tail, Some(TailText::default()));
    // A second <fin> with nothing open closes nothing.
    let out = a.apply(batch(1, 0, vec![fin(FIN_MARKER, 0)]));
    assert!(out.closed.is_empty());
    assert_eq!(out.tail, None);
}

/// A final Slovak translation token as Soniox sends it: no times (#852).
fn tr(text: &str) -> AsrToken {
    AsrToken {
        text: text.into(),
        start_ms: None,
        end_ms: None,
        confidence: 1.0,
        is_final: true,
        language: Some("sk".into()),
        is_translation: true,
        untranslated: false,
        spoken: None,
    }
}

fn translations(output: &AssemblyOutput) -> Vec<Option<&str>> {
    output
        .closed
        .iter()
        .map(|s| s.translation.as_deref())
        .collect()
}

/// The measured shape (08.12.2026): a run of final originals, then their
/// translation, then the next originals. The sentence closes at the next
/// word — its translation is already in, nothing waits.
#[test]
fn a_sentence_carries_the_translation_of_its_segment() {
    let mut a = TranscriptAssembler::new();
    let out = a.apply(batch(
        1,
        0,
        vec![fin("Are", 0), fin(" you", 100), fin(" glad?", 200)],
    ));
    assert_eq!(out.tail.unwrap().translation, None);
    let out = a.apply(batch(1, 0, vec![tr(" Tešíte"), tr(" sa?")]));
    assert_eq!(
        out.tail.unwrap().translation.as_deref(),
        Some("Tešíte sa?"),
        "the open sentence shows its translation so far"
    );
    let out = a.apply(batch(1, 0, vec![fin(" Come", 400)]));
    assert_eq!(texts(&out), vec!["Are you glad?"]);
    assert_eq!(translations(&out), vec![Some("Tešíte sa?")]);
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "Come");
    assert_eq!(tail.translation, None, "the new sentence has none yet");
}

#[test]
fn a_sentence_of_two_segments_joins_both_translations() {
    let mut a = TranscriptAssembler::new();
    let mut out = AssemblyOutput::default();
    for b in [
        vec![fin("Are", 0), fin(" you", 100), fin(" glad", 200)],
        vec![tr(" Tešíte"), tr(" sa,")],
        vec![fin(" online?", 300)],
        vec![tr(" na"), tr(" internete?")],
        vec![fin(" Amen", 500)],
    ] {
        out = a.apply(batch(1, 0, b));
    }
    assert_eq!(texts(&out), vec!["Are you glad online?"]);
    assert_eq!(translations(&out), vec![Some("Tešíte sa, na internete?")]);
}

/// A segment that runs from one sentence into the next gives its
/// translation to both; the first one waits for it (it closed before).
#[test]
fn a_segment_across_two_sentences_translates_both_and_the_first_waits() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Yes.", 0), tr(" Áno.")]));
    let out = a.apply(batch(
        1,
        0,
        vec![fin(" It's", 100), fin(" true.", 200), fin(" It", 300)],
    ));
    assert_eq!(
        texts(&out),
        vec!["Yes."],
        "\"It's true.\" waits for its translation"
    );
    assert_eq!(translations(&out), vec![Some("Áno.")]);
    let out = a.apply(batch(
        1,
        0,
        vec![tr(" Je"), tr(" to"), tr(" pravda."), tr(" To")],
    ));
    assert!(out.closed.is_empty());
    assert_eq!(
        out.tail.unwrap().translation.as_deref(),
        Some("Je to pravda. To")
    );
    let out = a.apply(batch(1, 0, vec![fin(" stays.", 400)]));
    assert_eq!(texts(&out), vec!["It's true."]);
    assert_eq!(translations(&out), vec![Some("Je to pravda. To")]);
    let _ = a.apply(batch(1, 0, vec![tr(" ostáva.")]));
    let out = a.flush(at(3));
    assert_eq!(texts(&out), vec!["It stays."]);
    assert_eq!(translations(&out), vec![Some("Je to pravda. To ostáva.")]);
}

#[test]
fn a_sentence_waits_for_its_translation_at_most_hold_max() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Yes.", 0), tr(" Áno.")]));
    // Twenty-one words of one segment: the cap closes the sentence mid-segment.
    let words: Vec<AsrToken> = (0..21).map(|i| fin(" word", 100 + i * 100)).collect();
    let out = a.apply(batch(1, 0, words));
    assert_eq!(texts(&out), vec!["Yes."], "the capped sentence waits");
    // No translation ever comes for it; a word HOLD_MAX_MS after its end frees it.
    let out = a.apply(batch(1, 0, vec![fin(" late", 2_100 + HOLD_MAX_MS)]));
    assert_eq!(out.closed.len(), 1);
    assert_eq!(
        out.closed[0].text.split_whitespace().count(),
        MAX_SENTENCE_WORDS
    );
    assert_eq!(translations(&out), vec![None]);
}

#[test]
fn fin_comes_after_the_translation_and_closes_with_it() {
    let mut a = TranscriptAssembler::new();
    let mut fin_marker = fin(FIN_MARKER, 0);
    fin_marker.start_ms = None;
    fin_marker.end_ms = None;
    let out = a.apply(batch(
        1,
        0,
        vec![
            fin("Let", 0),
            fin(" us", 100),
            fin(" pray.", 200),
            tr(" Modlime"),
            tr(" sa."),
            fin_marker,
        ],
    ));
    assert_eq!(texts(&out), vec!["Let us pray."]);
    assert_eq!(translations(&out), vec![Some("Modlime sa.")]);
    assert!(out.tail.is_none_or(|t| t.final_text.is_empty()));
}

/// At most HELD_MAX sentences wait: the oldest goes out (without the rest
/// of its translation), the order never changes.
#[test]
fn at_most_held_max_sentences_wait_and_the_order_stays() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Yes.", 0), tr(" Áno.")]));
    // 5 capped sentences of one untranslated segment, 10 ms per word.
    let words: Vec<AsrToken> = (0..101)
        .map(|i| fin(&format!(" w{i}"), 100 + i * 10))
        .collect();
    let out = a.apply(batch(1, 0, words));
    assert_eq!(texts(&out).len(), 2, "\"Yes.\" and the oldest of 5 waiting");
    assert!(out.closed[1].text.starts_with("w0 "), "{:?}", texts(&out));
    assert_eq!(out.closed[1].translation, None);
    let out = a.apply(batch(1, 0, vec![tr(" preklad")]));
    assert!(out.closed.is_empty());
    let out = a.apply(batch(1, 0, vec![fin(" next", 1_200)]));
    let firsts: Vec<&str> = out
        .closed
        .iter()
        .map(|s| s.text.split_whitespace().next().unwrap_or(""))
        .collect();
    assert_eq!(firsts, vec!["w20", "w40", "w60", "w80"], "in order");
    assert!(translations(&out).iter().all(|t| *t == Some("preklad")));
}

/// A connection dies after its finals, before their translation: that
/// translation never comes, the waiting sentence goes out at once, and the
/// next connection's translation is never put on it.
#[test]
fn a_connection_end_ends_its_segment_and_a_new_connections_translation_stays_its_own() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Yes.", 0), tr(" Áno.")]));
    let out = a.apply(batch(
        1,
        0,
        vec![fin(" It's", 100), fin(" true.", 200), fin(" It", 300)],
    ));
    assert_eq!(texts(&out), vec!["Yes."], "\"It's true.\" waits");
    let out = a.connection_ended(1);
    assert_eq!(texts(&out), vec!["It's true."]);
    assert_eq!(translations(&out), vec![None]);
    let _ = a.apply(batch(2, 400, vec![fin(" stays.", 0), tr(" ostáva.")]));
    let out = a.flush(at(3));
    assert_eq!(texts(&out), vec!["It stays."]);
    assert_eq!(translations(&out), vec![Some("ostáva.")]);
}

/// A draining older connection's late translation is dropped, never put on
/// the new connection's words.
#[test]
fn a_draining_connections_late_translation_is_dropped() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Hello", 0)]));
    let _ = a.apply(batch(2, 1_000, vec![fin(" world", 0)]));
    let _ = a.apply(batch(1, 0, vec![tr(" Ahoj")]));
    let out = a.flush(at(3));
    assert_eq!(texts(&out), vec!["Hello world"]);
    assert_eq!(translations(&out), vec![None]);
}

/// A spoken token Soniox will not translate (`none`) joins no segment: its
/// sentence never waits.
#[test]
fn an_untranslated_sentence_never_waits() {
    let mut a = TranscriptAssembler::new();
    let _ = a.apply(batch(1, 0, vec![fin("Yes.", 0), tr(" Áno.")]));
    let slovak = |text: &str, ms: u64| AsrToken {
        untranslated: true,
        language: Some("sk".into()),
        ..fin(text, ms)
    };
    let out = a.apply(batch(
        1,
        0,
        vec![slovak(" Amen.", 100), slovak(" Dobre", 200)],
    ));
    assert_eq!(
        texts(&out),
        vec!["Yes.", "Amen."],
        "no wait for a translation"
    );
    assert_eq!(translations(&out), vec![Some("Áno."), None]);
}

#[test]
fn non_final_translations_are_ignored_and_a_session_without_any_never_waits() {
    let mut a = TranscriptAssembler::new();
    let mut guess = tr(" Boh");
    guess.is_final = false;
    let out = a.apply(batch(1, 0, vec![fin("God", 0), guess, fin(" loves.", 100)]));
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "God loves.");
    assert_eq!(tail.partial_text, "");
    assert_eq!(tail.translation, None);
    let out = a.apply(batch(1, 0, vec![fin(" Amen", 200)]));
    assert_eq!(
        texts(&out),
        vec!["God loves."],
        "no translation seen: never held"
    );
    assert_eq!(translations(&out), vec![None]);
}

#[test]
fn a_connection_end_drops_its_tail_but_keeps_its_finals() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(
        1,
        0,
        vec![fin("For", 0), fin(" God", 100), part(" so", 200)],
    ));
    // An older connection's end changes nothing.
    assert_eq!(a.connection_ended(0).tail, None);
    let out = a.connection_ended(1);
    assert_eq!(
        out.tail,
        Some(TailText {
            final_text: "For God".into(),
            partial_text: String::new(),
            start_ms: Some(0),
            language: Some("en".into()),
            translation: None,
            slovak_at: None,
        })
    );
    // The resend connection recreates the rest; nothing is doubled. Its
    // first token has no leading space, as Soniox sends it.
    let out = a.apply(batch(
        2,
        250,
        vec![fin("so", 0), fin(" loved", 100), fin(".", 160)],
    ));
    assert_eq!(out.tail.unwrap().final_text, "For God so loved.");
    let out = a.flush(at(3));
    assert_eq!(texts(&out), ["For God so loved."]);
    assert_eq!(out.closed[0].end_ms, 250 + 220);
}

#[test]
fn a_draining_older_connection_adds_only_its_finals() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 0, vec![fin("Grace", 0), part(" and", 100)]));
    a.apply(batch(2, 5_000, vec![part(" peace", 0)]));
    // The rollover connection 1 still delivers its last finals.
    let out = a.apply(batch(1, 0, vec![fin(" and", 100), part(" junk", 200)]));
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "Grace and");
    assert_eq!(tail.partial_text, " peace");
}

#[test]
fn a_new_connection_starts_a_word_and_decides_a_pending_close() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(
        1,
        0,
        vec![
            fin("He", 0),
            fin(" is", 100),
            fin(" risen", 200),
            fin(".", 260),
        ],
    ));
    a.connection_ended(1);
    // The resend's first word closes the pending sentence.
    let out = a.apply(batch(2, 400, vec![fin("Then", 0), fin(" we", 100)]));
    assert_eq!(texts(&out), ["He is risen."]);
    assert_eq!(out.tail.unwrap().final_text, "Then we");
    a.connection_ended(2);
    // The next connection's live tail is shown as a new word, then its finals.
    let out = a.apply(batch(3, 900, vec![part("went", 0)]));
    let tail = out.tail.unwrap();
    assert_eq!(
        (tail.final_text.as_str(), tail.partial_text.as_str()),
        ("Then we", " went")
    );
    let out = a.apply(batch(3, 900, vec![fin("went", 0), part(" home", 100)]));
    let tail = out.tail.unwrap();
    assert_eq!(
        (tail.final_text.as_str(), tail.partial_text.as_str()),
        ("Then we went", " home")
    );
}

#[test]
fn a_whitespace_only_final_is_not_a_word_for_the_cap() {
    let mut a = TranscriptAssembler::new();
    let mut words: Vec<String> = (1..=19).map(|i| format!(" w{i}")).collect();
    words[0] = "w1".into();
    words.extend([" ".to_owned(), "w20".to_owned(), " next".to_owned()]);
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    let out = a.apply(finals(&refs));
    assert_eq!(out.closed.len(), 1);
    assert!(
        out.closed[0].text.ends_with(" w19 w20"),
        "{}",
        out.closed[0].text
    );
    assert_eq!(out.tail.unwrap().final_text, "next");
}

#[test]
fn a_new_connection_counts_its_first_word_for_the_cap() {
    let mut a = TranscriptAssembler::new();
    let mut words: Vec<String> = (1..=19).map(|i| format!(" w{i}")).collect();
    words[0] = "w1".into();
    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
    a.apply(finals(&refs));
    a.apply(batch(2, 3_000, vec![fin("twenty", 0)]));
    let out = a.apply(batch(2, 3_000, vec![fin(" more", 100)]));
    assert_eq!(out.closed.len(), 1);
    assert!(
        out.closed[0].text.ends_with(" w19 twenty"),
        "{}",
        out.closed[0].text
    );
}

#[test]
fn a_late_fin_of_an_older_connection_never_splits_a_newer_sentence() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 0, vec![fin("Grace", 0)]));
    a.apply(batch(2, 1_000, vec![fin("and", 0), fin(" peace", 100)]));
    let out = a.apply(batch(1, 0, vec![fin(FIN_MARKER, 0)]));
    assert!(out.closed.is_empty());
    assert_eq!(out.tail, None);
    // The newer connection's own marker still closes it.
    let out = a.apply(batch(2, 1_000, vec![fin(FIN_MARKER, 0)]));
    assert_eq!(texts(&out), ["Grace and peace"]);
    // An older marker with nothing open is harmless.
    assert_eq!(
        a.apply(batch(1, 0, vec![fin(FIN_MARKER, 0)])),
        AssemblyOutput::default()
    );
}

#[test]
fn a_late_finalize_answer_of_an_older_connection_never_splits_a_newer_sentence() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 0, vec![fin("Grace", 0)]));
    a.apply(batch(2, 1_000, vec![fin(" and", 0), fin(" mercy", 100)]));
    // The rollover's finalize answer comes late: its last finals + <fin>.
    let out = a.apply(batch(1, 0, vec![fin(" be", 300), fin(FIN_MARKER, 0)]));
    assert!(out.closed.is_empty(), "{:?}", texts(&out));
    let out = a.apply(batch(2, 1_000, vec![fin(FIN_MARKER, 0)]));
    let s = &out.closed[0];
    assert_eq!(s.text, "Grace and mercy be");
    // The draining token's end never moves the sentence's end backwards.
    assert_eq!((s.start_ms, s.end_ms), (0, 1_160));
}

#[test]
fn punctuation_opening_a_new_connection_attaches_to_the_word_before() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(
        1,
        0,
        vec![fin("so", 0), fin(" loved", 100), part(".", 160)],
    ));
    a.connection_ended(1);
    let out = a.apply(batch(2, 220, vec![part(".", 0)]));
    assert_eq!(out.tail.unwrap().partial_text, ".");
    let out = a.apply(batch(2, 220, vec![fin(".", 0), fin(" Then", 100)]));
    assert_eq!(texts(&out), ["so loved."]);
    assert_eq!(out.tail.unwrap().final_text, "Then");
}

#[test]
fn flush_forgets_the_newest_time_too() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 0, vec![fin("x", 5_000)]));
    a.flush(at(2));
    let mut untimed = fin("y", 0);
    untimed.start_ms = None;
    untimed.end_ms = None;
    a.apply(batch(1, 0, vec![untimed]));
    let out = a.flush(at(3));
    assert_eq!((out.closed[0].start_ms, out.closed[0].end_ms), (0, 0));
}

#[test]
fn an_older_connections_partials_change_nothing() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(2, 0, vec![part("Lord", 0)]));
    assert_eq!(a.apply(batch(1, 0, vec![part("junk", 0)])).tail, None);
    // A newer connection's end supersedes the current tail: it goes even
    // though connection 3 never sent a batch.
    assert_eq!(a.connection_ended(3).tail, Some(TailText::default()));
}

#[test]
fn flush_starts_the_connection_numbering_again() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(5, 0, vec![fin("Amen", 0)]));
    a.flush(at(2));
    let out = a.apply(batch(1, 0, vec![fin("Next", 0), part(" day", 100)]));
    let tail = out.tail.unwrap();
    assert_eq!(
        (tail.final_text.as_str(), tail.partial_text.as_str()),
        ("Next", " day")
    );
}

#[test]
fn a_token_without_times_takes_the_newest_session_ms() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 1_000, vec![fin("And", 200)]));
    let mut untimed = fin(" so", 0);
    untimed.start_ms = None;
    untimed.end_ms = None;
    let mut end_only = fin(" on", 0);
    end_only.start_ms = None;
    end_only.end_ms = Some(900);
    a.apply(batch(1, 1_000, vec![untimed.clone(), end_only]));
    let out = a.flush(at(3));
    assert_eq!(
        (out.closed[0].start_ms, out.closed[0].end_ms),
        (1_200, 1_900)
    );
    // A sentence of untimed tokens only sits at the newest time known.
    a.apply(batch(1, 0, vec![fin("x", 500)]));
    a.flush(at(4));
    a.apply(batch(1, 0, vec![fin("y", 700)]));
    a.apply(batch(1, 0, vec![fin(FIN_MARKER, 0)]));
    let mut alone = untimed;
    alone.text = "z".into();
    a.apply(batch(1, 0, vec![alone]));
    let out = a.flush(at(5));
    assert_eq!((out.closed[0].start_ms, out.closed[0].end_ms), (760, 760));
}

#[test]
fn the_language_comes_from_the_first_final_that_names_one() {
    let mut a = TranscriptAssembler::new();
    let mut first = fin("Hello", 0);
    first.language = None;
    let mut second = fin(" church", 100);
    second.language = Some("en".into());
    let mut third = fin(" ahoj", 200);
    third.language = Some("sk".into());
    a.apply(batch(1, 0, vec![first, second, third]));
    assert_eq!(a.flush(at(6)).closed[0].language.as_deref(), Some("en"));
}

#[test]
fn session_ms_adds_the_connection_offset() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(3, 61_200, vec![fin("Amen", 40), fin(".", 300)]));
    let out = a.flush(at(4));
    let s = &out.closed[0];
    assert_eq!((s.start_ms, s.end_ms), (61_240, 61_560));
    assert_eq!(s.closed_at, at(4));
}

#[test]
fn a_pause_never_closes_a_sentence() {
    let mut a = TranscriptAssembler::new();
    let first = a.apply(batch(1, 0, vec![fin("and", 1_000), fin(" then", 1_100)]));
    let second = a.apply(batch(1, 0, vec![fin(" Jesus", 5_200), fin(" wept", 5_300)]));
    assert!(first.closed.is_empty() && second.closed.is_empty());
    let out = a.flush(at(5));
    assert_eq!(texts(&out), ["and then Jesus wept"]);
    assert_eq!(
        (out.closed[0].start_ms, out.closed[0].end_ms),
        (1_000, 5_360)
    );
}

#[test]
fn flush_closes_an_open_sentence_and_empties_the_tail() {
    let mut a = TranscriptAssembler::new();
    a.apply(batch(
        1,
        0,
        vec![fin("The", 0), fin(" end", 100), part(" of", 200)],
    ));
    let out = a.flush(at(6));
    assert_eq!(texts(&out), ["The end"]);
    assert_eq!(out.tail, Some(TailText::default()));
    // A second flush has nothing left to report.
    assert_eq!(a.flush(at(7)), AssemblyOutput::default());
}

#[test]
fn whitespace_only_finals_count_as_a_word_boundary() {
    let mut a = TranscriptAssembler::new();
    let out = a.apply(finals(&["Yes", ".", " ", "No", " ", "way"]));
    assert_eq!(texts(&out), ["Yes."]);
    assert_eq!(out.tail.unwrap().final_text, "No way");
}

/// The hand-written 60-response log (`testdata/`, Soniox's JSON shape, own
/// text): every final word appears exactly once across the closed sentences,
/// in order, whatever the non-final guesses were.
#[test]
fn the_fixture_log_keeps_every_final_word_once_in_order() {
    let log = include_str!("../testdata/soniox-assembly-fixture.jsonl");
    let mut a = TranscriptAssembler::new();
    let mut closed = Vec::new();
    let mut final_text = String::new();
    let mut responses = 0;
    for line in log.lines() {
        let value: Value = serde_json::from_str(line).unwrap();
        let tokens: Vec<AsrToken> = value["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| AsrToken {
                text: t["text"].as_str().unwrap().into(),
                start_ms: t["start_ms"].as_u64(),
                end_ms: t["end_ms"].as_u64(),
                confidence: t["confidence"].as_f64().unwrap_or(0.0) as f32,
                is_final: t["is_final"].as_bool().unwrap(),
                language: None,
                is_translation: false,
                untranslated: false,
                spoken: None,
            })
            .collect();
        for t in tokens.iter().filter(|t| t.is_final && t.text != FIN_MARKER) {
            final_text.push_str(&t.text);
        }
        closed.extend(a.apply(batch(1, 0, tokens)).closed);
        responses += 1;
    }
    assert_eq!(responses, 60);
    let tail = a.flush(at(8)).tail;
    assert_eq!(tail, None, "the fixture ends with <fin>: nothing left open");
    let joined: Vec<&str> = closed.iter().map(|s| s.text.as_str()).collect();
    let words = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(words(&joined.join(" ")), words(&final_text));
    assert!(closed.len() >= 8, "{joined:?}");
    for s in &closed {
        assert!(
            s.text.split_whitespace().count() <= MAX_SENTENCE_WORDS,
            "{}",
            s.text
        );
        assert!(s.start_ms <= s.end_ms);
    }
    assert_eq!(
        joined[1],
        "Please open your Bibles with me to John 3:16, and we will read it together."
    );
    assert_eq!(joined.last().copied(), Some("Let us pray"));
}

/// A token Soniox tagged Slovak (the interpreter).
fn sk(mut token: AsrToken) -> AsrToken {
    token.language = Some("sk".into());
    token
}

/// #1031 round 3 (DEV VBAN replay 15.12.2026): the interpreter's Slovak
/// heard on the guest's handheld was appended to the guest's English tail
/// ("If you are hiding your light under the. Všimli ste…"). The tail marks
/// where its first Slovak-tagged token starts, so a reader can cut it there.
#[test]
fn the_tail_marks_where_the_slovak_words_start() {
    let mut a = TranscriptAssembler::new();
    let english = "If you hide it.";
    let tail = a
        .apply(batch(
            1,
            0,
            vec![
                fin("If", 0),
                fin(" you", 100),
                fin(" hide", 200),
                fin(" it.", 300),
                sk(part(" Všimli", 400)),
                sk(part(" ste", 500)),
            ],
        ))
        .tail
        .unwrap();
    assert_eq!(tail.final_text, english);
    assert_eq!(tail.partial_text, " Všimli ste");
    assert_eq!(tail.language.as_deref(), Some("en"));
    assert_eq!(tail.slovak_at, Some(english.len()));

    // a Slovak final closes the English sentence: the new tail is Slovak from 0
    let out = a.apply(batch(1, 0, vec![sk(fin(" Všimli", 400))]));
    assert_eq!(texts(&out), [english]);
    let tail = out.tail.unwrap();
    assert_eq!(tail.final_text, "Všimli");
    assert_eq!(tail.slovak_at, Some(0));
}

#[test]
fn slovak_finals_inside_an_english_sentence_are_marked_in_the_tail() {
    let mut a = TranscriptAssembler::new();
    let tail = a
        .apply(batch(
            1,
            0,
            vec![
                fin("I", 0),
                fin(" keep", 100),
                sk(fin(" sa", 200)),
                sk(fin(" možno", 300)),
                part(" and", 400),
            ],
        ))
        .tail
        .unwrap();
    assert_eq!(tail.final_text, "I keep sa možno");
    assert_eq!(tail.slovak_at, Some("I keep".len()));
    // an English tail with no Slovak word is not marked
    let mut b = TranscriptAssembler::new();
    let tail = b
        .apply(batch(1, 0, vec![fin("For", 0), part(" God", 100)]))
        .tail
        .unwrap();
    assert_eq!(tail.slovak_at, None);
}

#[test]
fn the_slovak_mark_follows_the_partials_trim_and_the_connection_space() {
    // only partials: the leading space of the first one is trimmed
    let mut a = TranscriptAssembler::new();
    let tail = a
        .apply(batch(1, 0, vec![part(" If", 0), sk(part(" ste", 100))]))
        .tail
        .unwrap();
    assert_eq!(tail.partial_text, "If ste");
    assert_eq!(tail.slovak_at, Some("If".len()));
    let mut a = TranscriptAssembler::new();
    let tail = a
        .apply(batch(1, 0, vec![sk(part(" Všimli", 0))]))
        .tail
        .unwrap();
    assert_eq!(tail.partial_text, "Všimli");
    assert_eq!(tail.slovak_at, Some(0));
    // another connection's partial gets one space before it
    let mut a = TranscriptAssembler::new();
    a.apply(batch(1, 0, vec![fin("For", 0), fin(" God", 100)]));
    let tail = a
        .apply(batch(2, 300, vec![sk(part("so", 0))]))
        .tail
        .unwrap();
    assert_eq!(tail.partial_text, " so");
    assert_eq!(tail.slovak_at, Some("For God ".len()));
    // the partial goes: so does its mark
    let tail = a.apply(batch(2, 300, vec![])).tail.unwrap();
    assert_eq!(tail.slovak_at, None);
}

/// A final token whose times by the clock are its own ones plus an hour.
fn heard(text: &str, ms: u64) -> AsrToken {
    let start_ms = 3_600_000 + ms as i64;
    AsrToken {
        spoken: Some(Spoken {
            start_ms,
            end_ms: start_ms + 60,
        }),
        ..fin(text, ms)
    }
}

fn words(sentence: &ClosedSentence) -> Vec<(&str, i64, i64)> {
    let after = |ms: i64| ms - 3_600_000;
    let words = sentence.words.iter();
    words
        .map(|word| (word.text.as_str(), after(word.start_ms), after(word.end_ms)))
        .collect()
}

#[test]
fn a_sentence_has_its_words_with_the_time_of_each() {
    let mut a = TranscriptAssembler::new();
    let tokens = vec![
        heard("Po", 0),
        heard("koj", 100),
        heard(" vám", 300),
        heard(",", 400),
        heard(" bratia", 900),
        heard(".", 1_000),
        heard(" Amen", 5_000),
    ];
    let out = a.apply(batch(1, 0, tokens));
    assert_eq!(texts(&out), ["Pokoj vám, bratia."]);
    assert_eq!(
        words(&out.closed[0]),
        [
            ("Pokoj", 0, 160),
            ("vám,", 300, 460),
            ("bratia.", 900, 1_060)
        ]
    );
    let rest = a.flush(at(9));
    assert_eq!(words(&rest.closed[0]), [("Amen", 5_000, 5_060)]);
}

#[test]
fn a_word_of_another_connection_and_one_without_a_time_are_words_of_their_own() {
    let mut a = TranscriptAssembler::new();
    let _open = a.apply(batch(1, 0, vec![heard("Milosť", 0)]));
    let _joined = a.apply(batch(2, 500, vec![heard("vám", 200), fin(" všetkým", 300)]));
    let out = a.flush(at(9));
    assert_eq!(texts(&out), ["Milosť vám všetkým"]);
    assert_eq!(
        words(&out.closed[0]),
        [("Milosť", 0, 60), ("vám", 200, 260), ("všetkým", 260, 260)],
        "without a time it was said right after the word before it"
    );
}

#[test]
fn a_sentence_that_waits_for_its_translation_keeps_its_words() {
    let mut a = TranscriptAssembler::new();
    let _translating = a.apply(batch(1, 0, vec![heard("Grace.", 0), tr("Milosť.")]));
    let waits = a.apply(batch(1, 0, vec![heard(" Amen.", 100), heard(" So", 200)]));
    let out = a.apply(batch(1, 0, vec![tr(" Amen.")]));
    let last = a.flush(at(9));
    let mut closed: Vec<ClosedSentence> = waits.closed;
    closed.extend(out.closed);
    closed.extend(last.closed);
    let amen = closed.iter().find(|sentence| sentence.text == "Amen.");
    let amen = amen.expect("the sentence that waited");
    assert_eq!(words(amen), [("Amen.", 100, 160)]);
    assert_eq!(amen.translation.as_deref(), Some("Amen."));
}
