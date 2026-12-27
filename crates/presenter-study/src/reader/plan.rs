//! A committed reading plan (#1067), every reference bound to the installed
//! translations (the plan's own first, then its fallbacks) with the one
//! resolver. References only: the page reads the text like any chapter.

use anyhow::anyhow;
use presenter_core::bible::reading_plan::{bind_plan, committed_plan, BoundPlan};
use presenter_core::bible::resolver::Versification;
use presenter_kit::Refusal;

use super::Reader;

const LOG_TARGET: &str = "presenter::study::plan";

impl Reader {
    pub async fn plan(&self, id: &str) -> anyhow::Result<BoundPlan> {
        let plan = committed_plan(id)
            .map_err(|err| anyhow!("committed reading plan does not parse: {err}"))?;
        let plan = plan.ok_or_else(|| Refusal::not_there("Plán čítania neexistuje"))?;
        let mut structures = Vec::new();
        for code in plan.source_codes() {
            // A translation that is not installed has no rows: nothing binds to it.
            structures.push((code, self.scripture.versification(code).await?));
        }
        let sources: Vec<(&str, &Versification)> = structures
            .iter()
            .map(|(code, structure)| (*code, structure))
            .collect();
        let bound = bind_plan(&plan, &sources);
        let unbound: Vec<&str> = bound
            .days
            .iter()
            .flat_map(|day| &day.passages)
            .filter(|passage| passage.translation.is_none())
            .map(|passage| passage.label.as_str())
            .collect();
        match unbound.first() {
            None => tracing::debug!(target: LOG_TARGET, plan = %plan.id, "plan bound"),
            Some(first) => tracing::warn!(
                target: LOG_TARGET,
                plan = %plan.id,
                missing = unbound.len(),
                first,
                "plan passages no installed translation has"
            ),
        }
        Ok(bound)
    }
}
