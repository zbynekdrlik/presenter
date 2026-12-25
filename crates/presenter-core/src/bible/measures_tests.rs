use super::*;

/// `text` as it reads in metres.
fn metric(text: &str, language: PlaceLanguage, long: bool) -> String {
    let mut out = String::new();
    let mut last = 0;
    for measure in measures(text, language, long) {
        out.push_str(&text[last..measure.start]);
        out.push_str(&measure.metric);
        last = measure.end;
    }
    out + &text[last..]
}

fn sk(text: &str) -> String {
    metric(text, PlaceLanguage::Slovak, false)
}

fn en(text: &str) -> String {
    metric(text, PlaceLanguage::English, false)
}

#[test]
fn a_slovak_length_reads_in_metres() {
    for (text, expected) in [
        ("dom dlhý sto lakťov", "dom dlhý 45 m"),
        ("Päťdesiat lakťov široký,", "22,5 m široký,"),
        (
            "do vzdialenosti dvadsaťpäťtisíc lakťov",
            "do vzdialenosti 11,25 km",
        ),
        ("stoštyridsaťštyri lakťov", "64,8 m"),
        ("dva tisíce lakťov na juh", "900 m na juh"),
        ("päťsto lakťov", "225 m"),
        ("šnúra dvanástich lakťov", "šnúra 5,4 m"),
        ("Jeden lakeť hore", "45 cm hore"),
        ("na lakeť dookola", "na 45 cm dookola"),
        ("dva a pol lakťa dlhá", "1,13 m dlhá"),
        ("pol lakťa vysoká", "22,5 cm vysoká"),
        ("mal poldruha lakťa", "mal 67,5 cm"),
        ("šesť lakťov a piaď", "2,93 m"),
        ("päťlakťové krídlo", "2,25-metrové krídlo"),
        ("prečnieval o lakeť.", "prečnieval o 45 cm."),
        ("dvanásťtisíc stadií", "2220 km"),
        ("na dlaň hrubé", "na 7,5 cm hrubé"),
        ("dvadsať siah", "37 m"),
        ("dvadsaťpäť alebo tridsať honov", "4,63 km alebo 5,55 km"),
    ] {
        assert_eq!(sk(text), expected, "{text}");
    }
}

#[test]
fn a_unit_the_verse_does_not_repeat() {
    assert_eq!(
        sk("sto lakťov dlhé, päťdesiat široké a tridsať vysoké na troch radoch"),
        "45 m dlhé, 22,5 m široké a 13,5 m vysoké na troch radoch"
    );
    assert_eq!(
        sk("dĺžka sto lakťov, šírka päťdesiat."),
        "dĺžka 45 m, šírka 22,5 m."
    );
}

#[test]
fn what_is_no_length_stays() {
    for text in [
        "vystrel dlane k nebu",
        "obláčik ako ľudská dlaň",
        "olej na dlani",
        "nalomenú trstinu nedolomí",
        "predĺžiť si život čo len o lakeť",
        "pridať k svojej postave jeden lakeť",
        "desať honov vinice",
        "jeho sláva siaha nad nebesia",
        "tri široké cesty",
        "päťdesiat mužov",
        "sto, lakťov",
        "",
    ] {
        assert_eq!(sk(text), text);
    }
    assert_eq!(
        en("the span of life, and an hundred men"),
        "the span of life, and an hundred men"
    );
}

/// "Postavil" (built) once read as the stature of Matt 6:27, and 1 Kings 7:2
/// kept its first length.
#[test]
fn a_built_house_has_its_lengths_and_a_life_none() {
    for (text, expected) in [
        (
            "Postavil Dom lesa, sto lakťov dlhý",
            "Postavil Dom lesa, 45 m dlhý",
        ),
        ("postavy býkov, desať lakťov", "postavy býkov, 4,5 m"),
    ] {
        assert_eq!(sk(text), expected);
    }
    let luke = "môže starajúci sa pridať k veľkosti svojej postavy čo len jeden lakeť";
    assert_eq!(sk(luke), luke);
    let matthew = "can add one cubit unto his stature";
    assert_eq!(en(matthew), matthew);
}

#[test]
fn an_english_length_reads_in_metres() {
    for (text, expected) in [
        (
            "the length thereof was an hundred cubits, and",
            "the length thereof was 45 m, and",
        ),
        ("threescore and ten cubits", "31.5 m"),
        ("An hundred and forty and four cubits", "64.8 m"),
        (
            "two cubits and a half was the length",
            "1.13 m was the length",
        ),
        ("a cubit and an half the breadth", "67.5 cm the breadth"),
        ("six cubits and a span", "2.93 m"),
        ("half a cubit", "22.5 cm"),
        ("five and twenty or thirty furlongs", "4.63 km or 5.55 km"),
        ("go a mile", "go 1.48 km"),
    ] {
        assert_eq!(en(text), expected, "{text}");
    }
}

#[test]
fn ezekiels_temple_has_the_longer_cubit() {
    assert!(long_cubit("EZK", 40) && long_cubit("EZK", 48));
    assert!(!long_cubit("EZK", 39) && !long_cubit("1KI", 40));
    assert_eq!(metric("sto lakťov", PlaceLanguage::Slovak, true), "52,5 m");
    assert_eq!(
        metric("lakeť dlhší o dlaň", PlaceLanguage::Slovak, true),
        "lakeť dlhší o dlaň"
    );
    assert_eq!(
        metric("lakeť a dlaň", PlaceLanguage::Slovak, true),
        "52,5 cm"
    );
    assert_eq!(
        metric("jednu trstinu", PlaceLanguage::Slovak, true),
        "3,15 m"
    );
}
