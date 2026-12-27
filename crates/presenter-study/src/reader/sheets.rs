//! What a tapped place, person or thing opens. The tables number their verses
//! like the KJV; they are answered in the numbers of the translation being read
//! (#1052).

use presenter_api::study::sheets::{Person, Place, Thing};
use presenter_core::bible::places::{parse_place_verse, PlaceVerse};

use super::{numbering, Reader};
use crate::tables;

/// What the sheets credit.
const PLACES_BY: &str = "OpenBible.info (CC BY 4.0)";
const PEOPLE_BY: &str = "STEPBible.org (CC BY 4.0)";

impl Reader {
    pub async fn place(&self, id: &str, translation: Option<&str>) -> anyhow::Result<Place> {
        let place = tables::place(id)?;
        let verses = place.verses.iter();
        let verses = verses.filter_map(|raw| parse_place_verse(raw)).collect();
        Ok(Place {
            id: place.id.clone(),
            name: place.name.clone(),
            english: place.english.clone(),
            kind: place.kind.clone(),
            facts: place.facts.clone(),
            lonlat: place.lonlat,
            sure: place.lonlat.and(place.sure),
            radius: place.radius,
            today: place.today.clone(),
            photos: place.photos.clone(),
            wikidata: place.wikidata.clone(),
            verses: self.as_read(verses, translation).await?,
            source: PLACES_BY.to_string(),
        })
    }

    pub async fn person(&self, id: &str, translation: Option<&str>) -> anyhow::Result<Person> {
        let person = tables::person(id)?;
        Ok(Person {
            id: person.id.clone(),
            name: person.title().to_string(),
            english: person.english.clone(),
            sex: person.sex,
            other_names: person.other_names(),
            role: person.role.clone(),
            tribe: person.tribe.clone(),
            years: tables::people().years(person),
            family: tables::people().family(person),
            verses: self.as_read(person.verses(), translation).await?,
            source: PEOPLE_BY.to_string(),
        })
    }

    pub async fn thing(&self, id: &str, translation: Option<&str>) -> anyhow::Result<Thing> {
        let thing = tables::thing(id)?;
        Ok(Thing {
            id: thing.id.clone(),
            name: thing.name.clone(),
            english: thing.english.clone(),
            kind: thing.kind,
            kind_label: thing.kind.slovak().to_string(),
            also: thing.also.clone(),
            verses: self.as_read(thing.verses(), translation).await?,
        })
    }

    async fn as_read(
        &self,
        verses: Vec<PlaceVerse>,
        translation: Option<&str>,
    ) -> anyhow::Result<Vec<PlaceVerse>> {
        let numbering = numbering(&self.scripture, translation).await?;
        Ok(match numbering {
            Some(numbering) => numbering.renumber_all(verses),
            None => verses,
        })
    }
}
