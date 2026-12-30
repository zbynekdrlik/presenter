//! Settings → „Náklady AI" (#1137): what the AI cost, by month and purpose,
//! SNV beside PP, and one sum for the development.

use leptos::prelude::*;

use crate::api::call::call;
use crate::components::unread::Unread;
use crate::state::read::{ask_again, Read};
use presenter_api::assistant::{ReadSpend, SiteSpend, Spend};

/// The owner's word for what a call was for.
fn purpose_label(purpose: &str) -> &'static str {
    match purpose {
        "bible_place_article" | "bible_thing_article" => "Miesta a veci",
        "bible_era_scene" => "Mapy",
        "bible_person" => "Osoby",
        "bible_place_answer" => "Otázky",
        "bible_thing_photos" => "Fotky vecí",
        "bible_place_captions" => "Popisy fotiek",
        // The text of a talk without subtitles is Soniox's.
        "talk_summary" | "talk" => "Spracovanie kázní",
        "listening" => "Prepis mikrofónov",
        "study-audio" => "Čítanie nahlas",
        "chat" => "AI asistent",
        "deploy_check" | "check" => "Kontrola po nasadení",
        _ => "Iné",
    }
}

fn money(usd: f64) -> String {
    if usd > 0.0 && usd < 0.005 {
        "< 0,01 $".to_string()
    } else {
        format!("{usd:.2} $").replace('.', ",")
    }
}

/// `2026-12` → `december 2026`.
fn month_label(month: &str) -> String {
    const NAMES: [&str; 12] = [
        "január",
        "február",
        "marec",
        "apríl",
        "máj",
        "jún",
        "júl",
        "august",
        "september",
        "október",
        "november",
        "december",
    ];
    let name = month.split_once('-').and_then(|(year, number)| {
        let index = number.parse::<usize>().ok()?.checked_sub(1)?;
        Some(format!("{} {year}", NAMES.get(index)?))
    });
    name.unwrap_or_else(|| month.to_string())
}

/// Calls and dollars.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sum {
    calls: i64,
    usd: f64,
}

impl Sum {
    fn add(&mut self, calls: i64, usd: f64) {
        self.calls += calls;
        self.usd += usd;
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Month {
    name: String,
    /// One sum per site, in the order of the sites.
    total: Vec<Sum>,
    /// The dearest purpose first.
    purposes: Vec<(&'static str, Vec<Sum>)>,
}

/// The sites' rows as months, the newest first.
fn months(sites: &[SiteSpend]) -> Vec<Month> {
    let mut found: Vec<(String, Month)> = Vec::new();
    for (column, site) in sites.iter().enumerate() {
        for row in &site.rows {
            let at = found.iter().position(|(month, _)| *month == row.month);
            let at = at.unwrap_or_else(|| {
                let month = Month {
                    name: month_label(&row.month),
                    total: vec![Sum::default(); sites.len()],
                    purposes: Vec::new(),
                };
                found.push((row.month.clone(), month));
                found.len() - 1
            });
            let month = &mut found[at].1;
            month.total[column].add(row.calls, row.usd);
            let label = purpose_label(&row.purpose);
            let line = month.purposes.iter().position(|(name, _)| *name == label);
            let line = line.unwrap_or_else(|| {
                let none = vec![Sum::default(); sites.len()];
                month.purposes.push((label, none));
                month.purposes.len() - 1
            });
            month.purposes[line].1[column].add(row.calls, row.usd);
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let usd = |sums: &[Sum]| sums.iter().map(|sum| sum.usd).sum::<f64>();
    found
        .into_iter()
        .map(|(_, mut month)| {
            (month.purposes).sort_by(|a, b| usd(&b.1).total_cmp(&usd(&a.1)));
            month
        })
        .collect()
}

/// Why the other site has no column, when this one is named.
fn missing_site(overview: &Spend) -> Option<String> {
    let other = match overview.here.site.as_deref()? {
        "SNV" => "PP",
        "PP" => "SNV",
        _ => return None,
    };
    let missing = overview.other.is_none();
    missing.then(|| format!("Náklady z {other} sa teraz nedajú načítať."))
}

/// The sites whose sums lack the newest prices of the voice service.
fn lacking(sites: &[SiteSpend]) -> Vec<String> {
    let lacking = sites.iter().filter(|site| site.lacks_voice);
    let text = |site: &SiteSpend| {
        let of = site.site.as_ref().map(|name| format!(" za {name}"));
        format!(
            "V súčte{} chýbajú najnovšie ceny prepisu a čítania nahlas, teraz sa nedajú načítať.",
            of.unwrap_or_default()
        )
    };
    lacking.map(text).collect()
}

/// What the development cost, and what is not in it.
fn development_text(site: &SiteSpend) -> Option<String> {
    let usd = money(site.key_month_usd?);
    let lacks = match site.lacks_voice {
        true => " bez cien prepisu a čítania nahlas, tie sa teraz nedajú načítať.",
        false => "",
    };
    Some(format!("Vývoj a skúšanie tento mesiac: {usd}{lacks}"))
}

fn cells(sums: &[Sum]) -> Vec<impl IntoView + use<>> {
    let cell = |sum: &Sum| {
        let sum = *sum;
        view! {
            <td>
                {(sum.calls > 0).then(|| view! {
                    <span class="settings__spend-usd">{money(sum.usd)}</span>
                    <span class="settings__spend-calls">{format!("{}×", sum.calls)}</span>
                })}
            </td>
        }
    };
    sums.iter().map(cell).collect()
}

fn month_view(month: Month, sites: &[SiteSpend]) -> impl IntoView + use<> {
    let heads: Vec<_> = (sites.iter())
        .map(|site| {
            let name = site.site.clone().unwrap_or_else(|| "Tu".to_string());
            view! { <th scope="col">{name}</th> }
        })
        .collect();
    let lines: Vec<_> = (month.purposes.iter())
        .map(|(label, sums)| {
            view! {
                <tr data-role="ai-spend-purpose" data-purpose=*label>
                    <th scope="row">{*label}</th>
                    {cells(sums)}
                </tr>
            }
        })
        .collect();
    view! {
        <table class="settings__spend" data-role="ai-spend-month">
            <thead>
                <tr><th scope="col">{month.name}</th>{heads}</tr>
            </thead>
            <tbody>
                {lines}
                <tr class="settings__spend-total" data-role="ai-spend-total">
                    <th scope="row">"Spolu"</th>
                    {cells(&month.total)}
                </tr>
            </tbody>
        </table>
    }
}

fn overview_view(overview: Spend) -> impl IntoView {
    let missing = missing_site(&overview);
    let development = overview.development.as_ref().and_then(development_text);
    let mut sites = vec![overview.here];
    sites.extend(overview.other);
    let months = months(&sites);
    let empty = months.is_empty();
    let lacking: Vec<_> = (lacking(&sites).into_iter())
        .map(|text| view! { <p class="settings__empty" data-role="ai-spend-lacks">{text}</p> })
        .collect();
    let tables: Vec<_> = months
        .into_iter()
        .map(|month| month_view(month, &sites))
        .collect();
    view! {
        {empty.then(|| view! { <p class="settings__empty">"Zatiaľ žiadne platené volanie."</p> })}
        {tables}
        {lacking}
        {missing.map(|text| view! { <p class="settings__empty" data-role="ai-spend-missing">{text}</p> })}
        {development.map(|text| view! {
            <p class="settings__spend-dev" data-role="ai-spend-development">{text}</p>
        })}
    }
}

#[component]
pub fn AiSpendCard() -> impl IntoView {
    let overview = RwSignal::new(Read::<Spend>::Underway);
    let read = move || {
        ask_again(overview);
        leptos::task::spawn_local(async move {
            overview.set(Read::of(call(ReadSpend, (), ()).await));
        });
    };
    read();
    view! {
        <section class="settings__card" data-role="ai-spend-card">
            <header class="settings__card-header">
                <div>
                    <h2>"Náklady AI"</h2>
                    <p>"Koľko stála umelá inteligencia a na čo sa použila, v dolároch."</p>
                </div>
            </header>
            {move || match overview.get() {
                Read::Underway => ().into_any(),
                Read::Here(overview) => overview_view(overview).into_any(),
                Read::Failed(words) => view! {
                    <Unread role="ai-spend-unread" words=words again=move |()| read() />
                }.into_any(),
            }}
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use presenter_api::assistant::PurposeSpend;

    fn site(name: &str, rows: &[(&str, &str, i64, f64)]) -> SiteSpend {
        let row = |&(month, purpose, calls, usd): &(&str, &str, i64, f64)| PurposeSpend {
            month: month.into(),
            purpose: purpose.into(),
            calls,
            usd,
        };
        SiteSpend {
            site: Some(name.into()),
            rows: rows.iter().map(row).collect(),
            key_month_usd: None,
            lacks_voice: false,
        }
    }

    #[test]
    fn both_sites_stand_in_one_month_by_purpose() {
        let sites = [
            site(
                "SNV",
                &[
                    ("2026-12", "chat", 2, 0.25),
                    ("2026-12", "bible_place_article", 1, 0.5),
                    ("2026-12", "bible_thing_article", 1, 0.25),
                    ("2026-12", "talk_summary", 1, 0.125),
                    ("2026-12", "talk", 1, 0.0625),
                    ("2026-11", "chat", 1, 0.125),
                ],
            ),
            site("PP", &[("2026-12", "chat", 3, 1.0)]),
        ];
        let months = months(&sites);
        let names: Vec<_> = months.iter().map(|month| month.name.as_str()).collect();
        assert_eq!(names, ["december 2026", "november 2026"]);
        let sum = |calls, usd| Sum { calls, usd };
        assert_eq!(months[0].total, [sum(6, 1.1875), sum(3, 1.0)]);
        assert_eq!(
            months[0].purposes,
            [
                ("AI asistent", vec![sum(2, 0.25), sum(3, 1.0)]),
                ("Miesta a veci", vec![sum(2, 0.75), sum(0, 0.0)]),
                ("Spracovanie kázní", vec![sum(2, 0.1875), sum(0, 0.0)]),
            ]
        );
    }

    #[test]
    fn money_is_written_the_slovak_way() {
        assert_eq!(money(1.256), "1,26 $");
        assert_eq!(money(0.0004), "< 0,01 $");
        assert_eq!(money(0.0), "0,00 $");
    }

    #[test]
    fn what_a_sum_lacks_is_said_beside_it() {
        let mut dev = site("DEV", &[]);
        assert_eq!(development_text(&dev), None);
        dev.key_month_usd = Some(0.75);
        let whole = "Vývoj a skúšanie tento mesiac: 0,75 $";
        assert_eq!(development_text(&dev).as_deref(), Some(whole));
        dev.lacks_voice = true;
        let part = development_text(&dev).expect("a sum");
        assert!(part.contains("0,75 $ bez cien prepisu"), "{part}");

        let mut pp = site("PP", &[]);
        assert!(lacking(&[site("SNV", &[]), pp.clone()]).is_empty());
        pp.lacks_voice = true;
        let told = lacking(&[site("SNV", &[]), pp]);
        assert!(told.len() == 1 && told[0].contains("za PP"), "{told:?}");
    }

    #[test]
    fn a_missing_site_is_named() {
        let mut overview = Spend {
            here: site("SNV", &[]),
            other: None,
            development: None,
        };
        let text = missing_site(&overview).expect("a note");
        assert!(text.contains("z PP"), "{text}");
        overview.other = Some(site("PP", &[]));
        assert_eq!(missing_site(&overview), None);
        assert_eq!(month_label("2026-13"), "2026-13");
    }
}
