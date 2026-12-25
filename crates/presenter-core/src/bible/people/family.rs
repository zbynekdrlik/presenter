//! A person's family tree (#1102): the line of the fathers up to the first
//! known, the brothers and sisters, the children grouped by the other parent.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use super::{FatherIs, PeopleIndex, PersonRecord, Sex};

/// Somebody in the tree; a tap opens them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonRef {
    pub id: String,
    pub name: String,
    pub sex: Sex,
    /// "1040 pred Kr.", when the year is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
}

/// A partner and the children with them; `partner` unknown = `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Union {
    pub partner: Option<PersonRef>,
    pub children: Vec<PersonRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Family {
    /// The first known forefather first, the father last.
    pub ancestors: Vec<PersonRef>,
    /// What the last of them is.
    #[serde(default)]
    pub father_is: FatherIs,
    pub mother: Option<PersonRef>,
    pub siblings: Vec<PersonRef>,
    pub unions: Vec<Union>,
    /// Jesus, for one of his forefathers further up than his parents.
    pub descendant: Option<PersonRef>,
    /// The children whose line leads to `descendant`.
    #[serde(default)]
    pub heirs: Vec<String>,
}

impl Family {
    pub fn is_empty(&self) -> bool {
        self.ancestors.is_empty()
            && self.mother.is_none()
            && self.siblings.is_empty()
            && self.unions.is_empty()
    }
}

const JESUS: &str = "jesus-isa-7-14";
/// More generations than Luke counts from Adam to Jesus: a circle in the data.
const MAX_GENERATIONS: usize = 100;

impl PeopleIndex {
    fn reference(&self, person: &PersonRecord) -> PersonRef {
        PersonRef {
            id: person.id.clone(),
            name: person.title().to_string(),
            sex: person.sex,
            year: self.years(person).map(|found| found.first_year()),
        }
    }

    fn references(&self, ids: &[String]) -> Vec<PersonRef> {
        ids.iter()
            .filter_map(|id| self.person(id))
            .map(|person| self.reference(person))
            .collect()
    }

    /// The fathers, the nearest first.
    fn fathers<'a>(&'a self, person: &'a PersonRecord) -> Vec<&'a PersonRecord> {
        std::iter::successors(Some(person), |child| self.person(child.father.as_ref()?))
            .skip(1)
            .take(MAX_GENERATIONS)
            .collect()
    }

    pub fn family(&self, person: &PersonRecord) -> Family {
        let mut ancestors: Vec<PersonRef> = self
            .fathers(person)
            .into_iter()
            .map(|father| self.reference(father))
            .collect();
        ancestors.reverse();
        let line = self.line_of_jesus();
        let descendant = line
            .contains(person.id.as_str())
            .then(|| self.person(JESUS))
            .flatten()
            .map(|jesus| self.reference(jesus));
        let heirs = person
            .children
            .iter()
            .filter(|child| line.contains(child.as_str()))
            .cloned()
            .collect();
        Family {
            ancestors,
            father_is: person.father_is,
            mother: person
                .mother
                .as_ref()
                .and_then(|id| self.person(id))
                .map(|mother| self.reference(mother)),
            siblings: self.references(&person.siblings),
            unions: self.unions(person),
            descendant,
            heirs,
        }
    }

    fn unions(&self, person: &PersonRecord) -> Vec<Union> {
        let other_parent = |child: &PersonRecord| match person.sex {
            Sex::Male => child.mother.clone(),
            Sex::Female if child.father_is == FatherIs::Legal => None,
            Sex::Female => child.father.clone(),
        };
        let children: Vec<&PersonRecord> = person
            .children
            .iter()
            .filter_map(|id| self.person(id))
            .collect();
        let mut partners: Vec<Option<String>> = person.partners.iter().cloned().map(Some).collect();
        for child in &children {
            let other = other_parent(child);
            if !partners.contains(&other) {
                partners.push(other);
            }
        }
        partners
            .into_iter()
            .map(|partner| Union {
                children: children
                    .iter()
                    .filter(|child| other_parent(child) == partner)
                    .map(|child| self.reference(child))
                    .collect(),
                partner: partner
                    .as_ref()
                    .and_then(|id| self.person(id))
                    .map(|found| self.reference(found)),
            })
            .filter(|union| union.partner.is_some() || !union.children.is_empty())
            .collect()
    }

    /// The forefathers of Joseph and of Mary (Matthew 1, Luke 3), without the
    /// two of them.
    fn line_of_jesus(&self) -> HashSet<&str> {
        self.person(JESUS)
            .into_iter()
            .flat_map(|jesus| [&jesus.father, &jesus.mother])
            .flatten()
            .filter_map(|id| self.person(id))
            .flat_map(|parent| self.fathers(parent))
            .map(|father| father.id.as_str())
            .collect()
    }
}
