use super::*;

const COMMITTED: &str = include_str!("../../../../../data/people/people.json");

fn index() -> PeopleIndex {
    PeopleIndex::parse(COMMITTED).expect("data/people/people.json parses")
}

/// Two Joashes, father and son; a third man with one verse only.
const NAMESAKES: &str = r#"{
  "source": "test", "endings": ["a", "ovi", "ov"],
  "people": [
    {"id": "judah", "name": "Jóaš", "english": "Joash", "sex": "m",
     "names": [{"sk": "Jóaš", "stems": ["Jóaš"], "en": ["Joash"],
                "refs": ["2KI.13.1", "2KI.13.10", "2KI.12.1", "2KI.12.2"]}]},
    {"id": "israel", "name": "Jóaš", "english": "Joash", "sex": "m",
     "names": [{"sk": "Jóaš", "stems": ["Jóaš"], "en": ["Joash"],
                "refs": ["2KI.13.9", "2KI.13.10", "2KI.13.12", "2KI.13.14"]}]},
    {"id": "once", "name": "Tibni", "english": "Tibni", "sex": "m",
     "names": [{"sk": "Tibni", "stems": ["Tibn"], "exact": ["Tibni"], "en": ["Tibni"],
                "refs": ["2KI.12.1"]}]}
  ]}"#;

fn ids(index: &PeopleIndex, at: (&str, u16, u16), text: &str) -> Vec<(String, String)> {
    index
        .mentions(PlaceLanguage::Slovak, at, text)
        .into_iter()
        .map(|mention| (mention.id, mention.word))
        .collect()
}

fn found(id: &str, word: &str) -> (String, String) {
    (id.to_string(), word.to_string())
}

#[test]
fn the_namesake_of_the_verse_is_meant() {
    let index = PeopleIndex::parse(NAMESAKES).expect("table");
    assert_eq!(
        ids(&index, ("2KI", 13, 1), "V roku Jóaša, kráľa"),
        [found("judah", "Jóaša")]
    );
    assert_eq!(
        ids(&index, ("2KI", 13, 14), "Prišiel Jóaš"),
        [found("israel", "Jóaš")]
    );
    // Both in one verse: the word may be either, so nobody.
    assert!(ids(&index, ("2KI", 13, 10), "Jóaš, syn").is_empty());
}

#[test]
fn a_name_the_dataset_leaves_out_of_a_verse_is_its_chapters_person() {
    let index = PeopleIndex::parse(NAMESAKES).expect("table");
    let near = index.mentions(PlaceLanguage::Slovak, ("2KI", 12, 7), "kráľ Jóaš");
    assert_eq!(near.len(), 1);
    assert!(!near[0].own, "only the chapter names him");
    // Two of them live in chapter 13: nobody rather than the wrong one.
    assert!(ids(&index, ("2KI", 13, 30), "Jóaš").is_empty());
    assert!(ids(&index, ("2KI", 20, 1), "Jóaš").is_empty());
}

#[test]
fn somebody_named_once_or_a_plain_word_is_not_marked() {
    let index = PeopleIndex::parse(NAMESAKES).expect("table");
    assert!(ids(&index, ("2KI", 12, 1), "Tibni").is_empty());
    assert!(ids(&index, ("2KI", 12, 1), "jóaš Jóašovský").is_empty());
    assert_eq!(
        ids(&index, ("2KI", 12, 1), "Jóaš a Jóaš, Jóašov").len(),
        2,
        "each spelling once"
    );
}

#[test]
fn the_kjv_is_matched_by_its_own_words() {
    let index = index();
    let found = index.mentions(
        PlaceLanguage::English,
        ("RUT", 4, 17),
        "Obed: he is the father of Jesse, the father of David.",
    );
    let words: Vec<&str> = found.iter().map(|m| m.word.as_str()).collect();
    assert_eq!(words, ["Obed", "Jesse", "David"]);
    assert!(found.iter().all(|m| m.own));
}

/// The people of the approved mockup, declined.
#[test]
fn the_committed_table_finds_the_mockups_people() {
    let found = ids(&index(), ("RUT", 4, 17), "Obéda, otca Izaja, Dávidovho");
    assert_eq!(
        found,
        [
            ("obed-rut-4-17".to_string(), "Obéda".to_string()),
            ("jesse-rut-4-17".to_string(), "Izaja".to_string()),
            ("david-rut-4-17".to_string(), "Dávidovho".to_string()),
        ]
    );
}

/// Nobody of these has a relative in the data (#1130).
#[test]
fn people_without_a_relative_are_found() {
    let index = index();
    for (at, word, id) in [
        (("1KI", 7, 13), "Chírama", "hiram-1ki-7-13"),
        (("1KI", 9, 11), "Chíram", "hiram-2sa-5-11"),
        (("ACT", 13, 13), "Pavol", "paul-act-7-58"),
        (("1KI", 17, 1), "Eliáš", "elijah-1ki-17-1"),
        (("DAN", 6, 11), "Daniel", "daniel-ezk-14-14"),
        (("MAT", 27, 13), "Pilát", "pilate-mat-27-2"),
        (("JHN", 3, 1), "Nikodém", "nicodemus-jhn-3-1"),
        (("COL", 4, 14), "Lukáš", "luke-2co-13-13"),
    ] {
        assert_eq!(ids(&index, at, word), [found(id, word)]);
    }
    let magdalene = index.person("mary-magdalene-mat-27-56").expect("she");
    assert_eq!(magdalene.title(), "Mária Magdaléna");
}

/// Names the spelling alone cannot tie to the English ones.
#[test]
fn well_known_people_have_their_slovak_names() {
    let index = index();
    for (id, name) in [
        ("moses-exo-2-10", "Mojžiš"),
        ("solomon-2sa-5-14", "Šalamún"),
        ("israel-gen-25-26", "Jákob"),
        ("hezekiah-2ki-16-20", "Chizkija"),
        ("elizabeth-luk-1-5", "Alžbeta"),
        ("eve-gen-3-20", "Eva"),
        ("mordecai-est-2-5", "Mordochaj"),
        ("john-mat-4-21", "Ján"),
        ("james-mat-4-21", "Jakub"),
    ] {
        let person = index.person(id).expect(id);
        assert_eq!(person.title(), name, "{id}");
    }
    let peter = index.person("peter-mat-4-18").expect("Peter");
    assert_eq!(peter.other_names(), ["Šimon", "Kéfas", "Barjona"]);
}

/// The dataset gives the tribe's and the kingdom's verses to the man.
#[test]
fn a_nation_is_not_its_forefather() {
    let index = index();
    assert!(ids(&index, ("JER", 7, 2), "Počujte, celý Júda").is_empty());
    let judah = ids(&index, ("GEN", 38, 1), "odišiel Júda od svojich bratov");
    assert_eq!(judah, [found("judah-gen-29-35", "Júda")]);
}

fn names(people: &[PersonRef]) -> Vec<&str> {
    people.iter().map(|person| person.name.as_str()).collect()
}

#[test]
fn davids_family_goes_from_adam_to_his_children_by_their_mothers() {
    let index = index();
    let david = index.person("david-rut-4-17").expect("David");
    let family = index.family(david);

    assert_eq!(
        family.ancestors.first().map(|p| p.name.as_str()),
        Some("Adam")
    );
    let line = names(&family.ancestors);
    assert_eq!(line[line.len() - 3..], ["Bóaz", "Obéd", "Izaj"]);
    let bathsheba = family
        .unions
        .iter()
        .find(|u| u.partner.as_ref().is_some_and(|p| p.name == "Batšeba"))
        .expect("Bathsheba");
    assert!(names(&bathsheba.children).contains(&"Šalamún"));
    assert_eq!(
        family
            .unions
            .iter()
            .map(|u| u.children.len())
            .sum::<usize>(),
        david.children.len(),
        "every child once"
    );
    // Through Solomon to Joseph, through Nathan to Mary.
    assert_eq!(family.heirs, ["nathan-2sa-5-14", "solomon-2sa-5-14"]);
    assert_eq!(
        family.descendant.map(|p| p.name),
        Some("Ježiš Kristus".to_string())
    );
}

#[test]
fn a_woman_has_her_husbands_and_children() {
    let index = index();
    let ruth = index.person("ruth-rut-1-4").expect("Ruth");
    let family = index.family(ruth);
    let unions: Vec<(Option<&str>, Vec<&str>)> = family
        .unions
        .iter()
        .map(|u| {
            (
                u.partner.as_ref().map(|p| p.name.as_str()),
                names(&u.children),
            )
        })
        .collect();
    assert_eq!(
        unions,
        [(Some("Machlón"), vec![]), (Some("Bóaz"), vec!["Obéd"])]
    );
}

/// Matthew's line has gaps the dataset fills with nameless placeholders.
#[test]
fn nobody_nameless_stands_in_the_line_of_fathers() {
    let index = index();
    let joseph = index.person("joseph-mat-1-16").expect("Joseph");
    let family = index.family(joseph);
    assert!(family.ancestors.iter().all(|p| p.name != "nemenovaný"));
    let line = names(&family.ancestors);
    assert_eq!(line[line.len() - 2..], ["Matan", "Jákob"]);
}

fn years(id: &str) -> Option<(YearsKind, String)> {
    let index = index();
    let person = index.person(id).expect(id);
    index.years(person).map(|found| (found.kind, found.label))
}

#[test]
fn a_person_has_the_years_of_his_life_reign_or_deeds() {
    assert_eq!(
        years("david-rut-4-17"),
        Some((YearsKind::Lived, "okolo 1040 – 970 pred Kr.".to_string()))
    );
    assert_eq!(
        years("josiah-1ki-13-2"),
        Some((YearsKind::Reigned, "okolo 640 – 609 pred Kr.".to_string()))
    );
    // Ruth: her book, never Matthew 1 a thousand years later.
    assert_eq!(
        years("ruth-rut-1-4"),
        Some((YearsKind::Appears, "okolo 1110 pred Kr.".to_string()))
    );
    assert_eq!(years("noah-gen-5-29"), None, "no year in Genesis 1-11");
}

/// Kainam lived before Abraham and is named in Luke's genealogy only.
#[test]
fn the_genealogies_of_jesus_date_nobody() {
    assert_eq!(years("cainan-luk-3-36"), None);
    assert_eq!(years("azor-mat-1-13"), None);
    let joseph = years("joseph-mat-1-16").map(|(kind, _)| kind);
    assert_eq!(
        joseph,
        Some(YearsKind::Appears),
        "he acts in Matthew 1 and 2"
    );
    // David's line in Ruth 4, the Levites' in Exodus 6.
    assert_eq!(years("ram-rut-4-19"), None);
    assert_eq!(years("amram-exo-6-18"), None);
}

/// Later chapters remember a person (Zechariah in the Gospels) or mean a
/// people of that name (Kedar in the prophets).
#[test]
fn the_first_chapters_date_a_person() {
    let label = |id: &str| years(id).map(|(_, label)| label);
    assert_eq!(
        label("perez-gen-38-29").as_deref(),
        Some("okolo 1898 – 1859 pred Kr.")
    );
    let index = index();
    let from = |id: &str| index.years(index.person(id).expect(id)).map(|y| y.from);
    assert!(from("kedar-gen-25-13") < Some(-1800));
    assert!(from("zechariah-2ch-24-20") < Some(-700));
    assert_eq!(from("isaiah-2ki-19-2"), Some(-740));
    assert_eq!(from("job-job-1-1"), None, "Ezekiel only remembers him");
}

/// Two guesses of the dataset the Bible does not say, and one wrong year.
#[test]
fn a_family_the_bible_does_not_give_is_left_out() {
    let index = index();
    let family = |id: &str| index.family(index.person(id).expect(id));
    let salome = family("salome-mat-20-20");
    assert!(salome.ancestors.is_empty() && salome.siblings.is_empty());
    assert!(family("darius-dan-5-31").ancestors.is_empty());
    assert_eq!(years("shallum-1ch-6-12"), None);
}

/// A declined form ("Zebedeja") is not another name.
#[test]
fn another_name_is_a_name_in_its_first_case() {
    let index = index();
    let others = |id: &str| index.person(id).expect(id).other_names();
    assert_eq!(others("jesus-isa-7-14"), ["Emanuel"]);
    for id in ["zebedee-mat-4-21", "judas-mat-10-4", "elisha-1ki-19-16"] {
        assert!(others(id).is_empty(), "{id}");
    }
}

/// Somebody without a family is found by the own name, never as somebody
/// else's relative; two Marys in one verse stay unmarked.
#[test]
fn a_namesake_without_a_family_is_not_taken_for_a_relative() {
    let index = index();
    let magdalene = "mary-magdalene-mat-27-56";
    assert_eq!(
        ids(&index, ("JHN", 20, 1), "prišla Mária Magdaléna"),
        [found(magdalene, "Mária"), found(magdalene, "Magdaléna")]
    );
    assert_eq!(
        ids(&index, ("MAT", 28, 1), "prišla Mária Magdaléna a iná Mária"),
        [found(magdalene, "Magdaléna")]
    );
    assert_eq!(
        ids(&index, ("MAT", 27, 57), "z Arimatey, menom Jozef"),
        [found("joseph-mat-27-57", "Jozef")]
    );
    let mary = ids(&index, ("LUK", 1, 38), "Nato Mária povedala");
    assert_eq!(mary, [found("mary-mat-1-16", "Mária")]);
}

/// What stands beside the father is what the Bible says of him.
#[test]
fn a_forefather_and_a_legal_father_are_not_called_the_father() {
    let index = index();
    let family = |id: &str| index.family(index.person(id).expect(id));
    let eli = family("eli-1sa-1-3");
    assert_eq!(
        eli.ancestors.last().map(|p| p.name.as_str()),
        Some("Ítamar")
    );
    assert_eq!(eli.father_is, FatherIs::Forefather);
    assert_eq!(family("jesus-isa-7-14").father_is, FatherIs::Legal);
    assert_eq!(family("jacob-mat-1-15").father_is, FatherIs::Father);
    let mary = family("mary-mat-1-16");
    let with_joseph = mary.unions.iter().find(|u| u.partner.is_some());
    assert!(with_joseph.is_some_and(|u| !names(&u.children).contains(&"Ježiš Kristus")));
    let hers = mary.unions.iter().find(|u| u.partner.is_none());
    assert!(hers.is_some_and(|u| names(&u.children) == ["Ježiš Kristus"]));
}

#[test]
fn the_verses_are_in_the_bibles_order_and_unique() {
    let index = index();
    let verses = index.person("david-rut-4-17").expect("David").verses();
    assert_eq!(verses[0].book_code, "RUT");
    assert_eq!(verses.last().map(|v| v.book_code.as_str()), Some("REV"));
    assert!(verses.len() > 800, "{}", verses.len());
}

/// Every relation leads to somebody in the table.
#[test]
fn the_committed_table_is_closed() {
    let index = index();
    assert!(index.len() > 2000);
    for person in &index.people {
        let relations = [&person.father, &person.mother]
            .into_iter()
            .flatten()
            .chain(&person.partners)
            .chain(&person.siblings)
            .chain(&person.children);
        for other in relations {
            assert!(index.person(other).is_some(), "{} -> {other}", person.id);
        }
    }
}
