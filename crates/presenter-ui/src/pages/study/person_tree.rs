//! A person's family tree (#1102, owner-approved mockup
//! `docs/mockups/study-people-v1.html`): the forefathers above, folded in the
//! middle, the person with the brothers and sisters, the children below by
//! their other parent. A tap on anybody opens them.

use leptos::prelude::*;
use presenter_api::study::sheets::Person;
use presenter_core::bible::people::{Family, FatherIs, PersonRef, Sex, Union};

use crate::components::icon::{self, icon};
use crate::state::study_people::{fold_line, folded, partners_label, siblings_line};

/// So many children of one group show before "+ N".
const FIRST_CHILDREN: usize = 8;

/// What the tree tells the sheet: somebody was tapped, a fold was opened.
#[derive(Clone, Copy)]
pub(super) struct TreeActions {
    pub(super) open: Callback<String>,
    /// Whether the part of this key is unfolded.
    pub(super) unfolded: Callback<String, bool>,
    pub(super) toggle: Callback<String>,
}

fn year_view(person: &PersonRef) -> AnyView {
    let (year, era) = person
        .year
        .as_deref()
        .and_then(|year| year.split_once(' '))
        .map(|(year, era)| (year.to_string(), era.to_string()))
        .unwrap_or_default();
    view! { <span class="study-tree__year">{year}<br />{era}</span> }.into_any()
}

/// Somebody of the line above, `what` = how they are related.
fn who(person: &PersonRef, what: Option<&'static str>, actions: TreeActions) -> AnyView {
    let id = person.id.clone();
    view! {
        <button
            type="button"
            class="study-tree__who"
            data-role="person-relative"
            data-person=person.id.clone()
            on:click=move |_| actions.open.run(id.clone())
        >
            {person.name.clone()}
            {what.map(|what| view! { <small>{what}</small> })}
        </button>
    }
    .into_any()
}

fn chip(person: &PersonRef, heir: bool, actions: TreeActions) -> AnyView {
    let id = person.id.clone();
    view! {
        <button
            type="button"
            class="ws-button"
            class:study-tree__chip--heir=heir
            data-role="person-relative"
            data-person=person.id.clone()
            on:click=move |_| actions.open.run(id.clone())
        >
            <span>{person.name.clone()}</span>
            {heir.then(|| icon(icon::FORWARD))}
        </button>
    }
    .into_any()
}

fn father_label(father: FatherIs) -> &'static str {
    match father {
        FatherIs::Father => "otec",
        FatherIs::Forefather => "predok",
        FatherIs::Legal => "otec podľa zákona",
    }
}

fn ancestors_view(family: &Family, actions: TreeActions) -> AnyView {
    let father = father_label(family.father_is);
    let ancestors = family.ancestors.clone();
    let mother = family.mother.clone();
    (move || {
        let open = actions.unfolded.run("fathers".to_string());
        let (first, middle, nearest) = if open {
            (&[][..], &[][..], &ancestors[..])
        } else {
            folded(&ancestors)
        };
        let count = ancestors.len();
        let row = |person: &PersonRef, at: usize| {
            let what = if at + 1 == count {
                Some(father)
            } else {
                (at == 0).then_some("začiatok rodu")
            };
            let mother = (at + 1 == count)
                .then(|| mother.as_ref().map(|m| who(m, Some("matka"), actions)))
                .flatten();
            view! {
                <div class="study-tree__row">
                    {year_view(person)}
                    <i class="study-tree__dot"></i>
                    {who(person, what, actions)}
                    {mother}
                </div>
            }
        };
        let fold = (!middle.is_empty()).then(|| {
            view! {
                <div class="study-tree__row study-tree__row--fold">
                    <span class="study-tree__year"></span>
                    <i class="study-tree__dot"></i>
                    <button
                        type="button"
                        class="study-tree__who"
                        data-role="person-fathers-more"
                        on:click=move |_| actions.toggle.run("fathers".to_string())
                    >
                        {fold_line(middle)}
                    </button>
                </div>
            }
        });
        let top = first.iter().map(|p| row(p, 0)).collect_view();
        let from = count - nearest.len();
        let near = nearest
            .iter()
            .enumerate()
            .map(|(at, person)| row(person, from + at))
            .collect_view();
        // Only the mother is known (Zeruiah's sons).
        let mother_alone = mother.as_ref().filter(|_| count == 0).map(|m| {
            view! {
                <div class="study-tree__row">
                    {year_view(m)}
                    <i class="study-tree__dot"></i>
                    {who(m, Some("matka"), actions)}
                </div>
            }
        });
        view! { {top} {fold} {near} {mother_alone} }
    })
    .into_any()
}

fn own_row(person: &Person, actions: TreeActions) -> AnyView {
    let family = &person.family;
    let year = PersonRef {
        id: person.id.clone(),
        name: person.name.clone(),
        sex: person.sex,
        year: person.years.as_ref().map(|years| years.first_year()),
    };
    let siblings = family.siblings.clone();
    let line = siblings_line(&siblings).map(|line| {
        view! {
            <button
                type="button"
                class="study-tree__siblings"
                data-role="person-siblings"
                aria-expanded=move || actions.unfolded.run("siblings".to_string()).to_string()
                on:click=move |_| actions.toggle.run("siblings".to_string())
            >
                {line}
            </button>
        }
    });
    let chips = move || {
        actions
            .unfolded
            .run("siblings".to_string())
            .then(|| {
                siblings
                    .iter()
                    .map(|p| chip(p, false, actions))
                    .collect_view()
            })
            .map(|chips| view! { <div class="study-tree__chips">{chips}</div> })
    };
    view! {
        <div class="study-tree__row study-tree__row--me" data-role="person-me">
            {year_view(&year)}
            <i class="study-tree__dot"></i>
            <div class="study-tree__who">{person.name.clone()} {line} {chips}</div>
        </div>
    }
    .into_any()
}

/// The children of one pair; `key` names its "+ N".
fn children_view(
    union: &Union,
    key: String,
    label: AnyView,
    heirs: Vec<String>,
    actions: TreeActions,
) -> AnyView {
    let children = union.children.clone();
    let chips = move || {
        // A "+ 1" is never offered.
        let all = actions.unfolded.run(key.clone()) || children.len() <= FIRST_CHILDREN + 1;
        let shown = if all { children.len() } else { FIRST_CHILDREN };
        let chips = children
            .iter()
            .take(shown)
            .map(|child| chip(child, heirs.contains(&child.id), actions))
            .collect_view();
        let key = key.clone();
        let more = (!all).then(|| {
            view! {
                <button
                    type="button"
                    class="ws-button"
                    data-role="person-children-more"
                    on:click=move |_| actions.toggle.run(key.clone())
                >
                    {format!("+ {}", children.len() - shown)}
                </button>
            }
        });
        view! { {chips} {more} }
    };
    view! {
        <div class="study-tree__parent">{label}</div>
        <div class="study-tree__chips" data-role="person-children">{chips}</div>
    }
    .into_any()
}

fn unions_view(person: &Person, actions: TreeActions) -> AnyView {
    let family = &person.family;
    let with_children: Vec<&Union> = family
        .unions
        .iter()
        .filter(|union| !union.children.is_empty())
        .collect();
    let alone: Vec<PersonRef> = family
        .unions
        .iter()
        .filter(|union| union.children.is_empty())
        .filter_map(|union| union.partner.clone())
        .collect();
    let other = match person.sex {
        Sex::Male => "Matka: ",
        Sex::Female => "Otec: ",
    };
    let only = with_children.len() == 1;
    let groups = with_children
        .iter()
        .enumerate()
        .map(|(at, union)| {
            let label = match &union.partner {
                Some(partner) => {
                    let id = partner.id.clone();
                    view! {
                        {other}
                        <button
                            type="button"
                            class="study-tree__partner"
                            data-role="person-relative"
                            data-person=partner.id.clone()
                            on:click=move |_| actions.open.run(id.clone())
                        >
                            {partner.name.clone()}
                        </button>
                    }
                    .into_any()
                }
                None if only => "Deti".into_any(),
                None => "Ďalšie deti".into_any(),
            };
            children_view(
                union,
                format!("children{at}"),
                label,
                family.heirs.clone(),
                actions,
            )
        })
        .collect_view();
    let partners = (!alone.is_empty()).then(|| {
        view! {
            <div class="study-tree__parent">{partners_label(person.sex, alone.len())}</div>
            <div class="study-tree__chips" data-role="person-partners">
                {alone.iter().map(|p| chip(p, false, actions)).collect_view()}
            </div>
        }
    });
    let any = !family.unions.is_empty();
    any.then(|| view! { <div class="study-tree__children">{groups} {partners}</div> })
        .into_any()
}

/// Nothing for somebody whose family the Bible does not give (#1130).
pub(super) fn tree_view(person: &Person, actions: TreeActions) -> AnyView {
    if person.family.is_empty() {
        return ().into_any();
    }
    view! {
        <section class="study-place__section">
            <h3 class="study-place__label">"Rodokmeň"</h3>
            <div data-role="person-tree">
                {ancestors_view(&person.family, actions)}
                {own_row(person, actions)}
                {unions_view(person, actions)}
            </div>
        </section>
    }
    .into_any()
}
