//! Writes the invented songs the tests run on (#1146):
//! `cargo run -p presenter-importer --example make_test_songs -- tests/fixtures/libraries`
//!
//! The files have the shape ProPresenter writes: a text per language in RTF, a
//! dot where a language is empty, groups, an arrangement that repeats them.
//! Every word is made up here; no song of a church goes into this repository.

use std::fs;
use std::path::PathBuf;

use presenter_importer::proto;
use proto::action::slide_type::Slide as Shown;
use proto::action::{ActionType, ActionTypeData, SlideType};
use proto::presentation::{Arrangement, CueGroup};

struct Shelf {
    name: &'static str,
    songs: usize,
    /// How many times a song goes through [`GROUPS`]' first entries.
    groups: usize,
}

/// The first one is short, the last one long enough that its list scrolls.
const SHELVES: [Shelf; 5] = [
    Shelf {
        name: "01 Úvodné slová",
        songs: 6,
        groups: 2,
    },
    Shelf {
        name: "DETSKÉ PIESNE",
        songs: 14,
        groups: 3,
    },
    Shelf {
        name: "MLÁDEŽ",
        songs: 20,
        groups: 4,
    },
    Shelf {
        name: "NEW LEVEL",
        songs: 40,
        groups: 5,
    },
    Shelf {
        name: "SPEVNÍK",
        songs: 100,
        groups: 2,
    },
];

const GROUPS: [&str; 5] = ["Verse 1", "Chorus", "Verse 2", "Bridge", "Tag"];

const TITLES: [&str; 10] = [
    "Ranné svetlo",
    "Tichý breh",
    "Dlhá cesta",
    "Žltý štít",
    "Hlboká studňa",
    "Jasný deň",
    "Šíre pole",
    "Pevný most",
    "Čistá voda",
    "Nový vietor",
];

const PLACES: [&str; 10] = [
    "nad mestom",
    "v údolí",
    "pri rieke",
    "na vrchu",
    "za dverami",
    "v záhrade",
    "na ceste",
    "pod hviezdami",
    "po daždi",
    "pri stole",
];

const LINES: [(&str, &str); 16] = [
    (
        "Ráno svieti nad údolím",
        "The morning shines above the valley",
    ),
    ("a rieka tíško odpovedá", "and quietly the river answers"),
    (
        "Kráčam ďalej po starom moste",
        "I walk along the ancient bridge",
    ),
    (
        "môj krok už pozná každý kameň",
        "my step has learned its every stone",
    ),
    (
        "Zdvihni oči, pozri na vrchy",
        "Lift up your eyes and see the hills",
    ),
    (
        "ľahký vietor vanie od mora",
        "a gentle wind blows from the sea",
    ),
    (
        "Štedrá zem dá chlieb aj radosť",
        "The generous earth gives bread and joy",
    ),
    (
        "pre každého, kto príde k stolu",
        "to all who come and take a seat",
    ),
    (
        "Spievaj, spievaj, celý dom",
        "Sing along now, all the house",
    ),
    (
        "nech to počuť až za humná",
        "and let them hear it past the barns",
    ),
    (
        "Úzky chodník vedie k prameňu",
        "The narrow pathway finds the spring",
    ),
    (
        "žíznivý sa tam napije dosýta",
        "where thirsty people drink their fill",
    ),
    (
        "Keď sa zotmie, lampa horí",
        "When evening falls the lamp is burning",
    ),
    ("a dvere stoja otvorené", "and every door is open wide"),
    (
        "Mĺkva noc raz prejde do rána",
        "The silent night will turn to morning",
    ),
    ("vtedy zaznie nová pieseň", "and then a new song will begin"),
];

fn main() -> anyhow::Result<()> {
    let root = std::env::args().nth(1).map(PathBuf::from);
    let root = root.ok_or_else(|| anyhow::anyhow!("usage: make_test_songs <folder>"))?;
    for (at, shelf) in SHELVES.iter().enumerate() {
        let dir = root.join(shelf.name);
        fs::create_dir_all(&dir)?;
        for number in 1..=shelf.songs {
            let song = song(at, shelf, number);
            let file = dir.join(format!("{}.pro", song.name));
            fs::write(file, prost::Message::encode_to_vec(&song))?;
        }
    }
    Ok(())
}

fn song(at: usize, shelf: &Shelf, number: usize) -> proto::Presentation {
    let (title, place) = (TITLES[number % 10], PLACES[(number / 10 + at) % 10]);
    let ids = Ids {
        song: at * 1000 + number,
    };
    let mut song = proto::Presentation {
        uuid: Some(ids.of(0)),
        name: format!("{number:03} {title} {place}"),
        ..Default::default()
    };

    let mut line = number * 3 + at;
    for (g, name) in GROUPS.iter().take(shelf.groups).enumerate() {
        let mut group = CueGroup {
            group: Some(proto::Group {
                uuid: Some(ids.of(100 + g)),
                name: (*name).to_string(),
                ..Default::default()
            }),
            ..Default::default()
        };
        // A song begins with an empty slide and has two of text in a group.
        for slide in 0..if g == 0 { 3 } else { 2 } {
            let id = ids.of(200 + g * 10 + slide);
            let texts = if g == 0 && slide == 0 {
                Texts::default()
            } else {
                line += 2;
                Texts::of(line, number)
            };
            group.cue_identifiers.push(id.clone());
            song.cues.push(cue(id, &texts));
        }
        song.cue_groups.push(group);
    }

    // Every fourth song repeats its chorus, the way a band arranges it.
    if number % 4 == 0 && shelf.groups > 2 {
        song.arrangements.push(Arrangement {
            uuid: Some(ids.of(900)),
            name: "Kapela".to_string(),
            group_identifiers: [0, 1, 2, 1].iter().map(|g| ids.of(100 + g)).collect(),
        });
    }
    song
}

struct Ids {
    song: usize,
}

impl Ids {
    fn of(&self, part: usize) -> proto::Uuid {
        proto::Uuid {
            string: format!("00001146-0000-4000-8000-{:06X}{part:06X}", self.song),
        }
    }
}

#[derive(Default)]
struct Texts {
    slovak: String,
    english: String,
    stage: String,
}

impl Texts {
    fn of(line: usize, number: usize) -> Self {
        let (one, two) = (LINES[line % 16], LINES[(line + 1) % 16]);
        Self {
            slovak: format!("{}\n{}", one.0, two.0),
            // Every third song has no translation; ProPresenter then holds a dot.
            english: match number % 3 {
                0 => ".".to_string(),
                _ => format!("{}\n{}", one.1, two.1),
            },
            // Every fifth one tells the band something of its own.
            stage: match number % 5 {
                0 => format!("{} / {}", one.0, two.0),
                _ => String::new(),
            },
        }
    }
}

fn cue(id: proto::Uuid, texts: &Texts) -> proto::Cue {
    let elements = [
        ("Slovak", &texts.slovak),
        ("English", &texts.english),
        ("Stage", &texts.stage),
    ];
    let base_slide = proto::Slide {
        elements: elements.map(|(name, text)| element(name, text)).into(),
        ..Default::default()
    };
    let slide = proto::PresentationSlide {
        base_slide: Some(base_slide),
        ..Default::default()
    };
    proto::Cue {
        uuid: Some(id),
        is_enabled: true,
        actions: vec![proto::Action {
            r#type: ActionType::PresentationSlide as i32,
            is_enabled: true,
            action_type_data: Some(ActionTypeData::Slide(SlideType {
                slide: Some(Shown::Presentation(slide)),
            })),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn element(name: &str, text: &str) -> proto::slide::Element {
    let text = proto::graphics::Text {
        // The Slovak text of a Mac with a Slovak keyboard, the rest of an English one.
        rtf_data: rtf(text, name == "Slovak").into_bytes(),
        ..Default::default()
    };
    proto::slide::Element {
        element: Some(proto::graphics::Element {
            name: name.to_string(),
            text: Some(text),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The RTF of a Mac: `\'9e` in the Slovak code page, `\uc0\u382 ` in the English one.
fn rtf(text: &str, slovak: bool) -> String {
    let mut body = String::new();
    for letter in text.chars() {
        match letter {
            '\n' => body.push_str("\\\n"),
            '\\' | '{' | '}' => body.extend(['\\', letter]),
            ' '..='~' => body.push(letter),
            _ if slovak => {
                let letter = letter.to_string();
                let (bytes, _, _) = encoding_rs::WINDOWS_1250.encode(&letter);
                body.extend(bytes.iter().map(|byte| format!("\\'{byte:02x}")));
            }
            _ => body.push_str(&format!("\\uc0\\u{} ", u32::from(letter))),
        }
    }
    let page = if slovak { 1250 } else { 1252 };
    let head =
        format!("{{\\rtf1\\ansi\\ansicpg{page}\\cocoartf2708\n\\cocoatextscaling0\\cocoaplatform0");
    if text.is_empty() {
        return format!("{head}{{\\fonttbl}}\n}}");
    }
    format!(
        "{head}{{\\fonttbl\\f0\\fnil\\fcharset0 HelveticaNeue;}}\n\
         {{\\colortbl;\\red255\\green255\\blue255;}}\n\
         \\pard\\pardirnatural\\qc\\partightenfactor0\n\n\\f0\\fs180 \\cf1 {body}}}"
    )
}
