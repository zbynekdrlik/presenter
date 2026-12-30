---
paths:
  - "crates/presenter-persistence/src/repository/**"
  - "crates/presenter-core/src/missing.rs"
  - "crates/presenter-kit/src/refusal.rs"
  - "crates/presenter-server/src/router.rs"
  - "crates/presenter-server/src/router/**"
  - "crates/presenter-server/src/state/**"
  - "crates/presenter-ndi/src/manager/**"
  - "crates/presenter-ndi/src/pipeline/**"
---

# What the server refuses, and what broke in it

A **refusal** is an answer: it has a type, a status and a sentence that a page shows as it is. A **fault** is
everything else: the log has the whole of it (`target: "presenter::fault"`), the page is told `FAULT`
("server má problém"), 500. So an error without a type (`anyhow!("… not found")`) reaches nobody as
a sentence; give the refusal a type where it is decided.

| Who refuses | Type | Status |
|---|---|---|
| the database layer | `RepositoryError::NotFound` (the thing of the address), `TargetNotFound` (a thing named in the body), `Conflict` / `ConflictDetail` (its state changed, read again), `Invalid` | 404, 422, 409, 422 |
| a part of the server (library, study, sermons …) | `presenter_kit::Refusal` with `Why` | by `Why` |
| a rule of the core | its own small `thiserror` enum | 422 by `AppError::by_rule::<Rule>` |
| the NLT over the internet | `RemoteBibleError` | 503 unreachable, 502 unusable |

- **In a route a bare `?` is enough.** `From<anyhow::Error>` in `router/app_error.rs` finds the type through
  every `.context(…)`. No helper of a route's own for these types, and no `.map_err(AppError::bad_request)`
  around a whole call: it blames the page for a fault (#615, #652).
- **The sentence is Slovak, for who works on the page.** "… už neexistuje" is written once, in
  `presenter_core::missing`. `scripts/ci/check_refusals.py` goes through all the sentences and fails on an
  English one; a file whose answers no page shows is in its `LEFT_OUT` with the reason. A rule with a
  `const TOLD` is told by that sentence, and its own words are for the log.
- What a programmer needs (a field the server does not know, a broken table in a font) goes into `detail`
  (`AppError::because`, `not_understood`).
- **Ask before a statement of the database would fail.** A taken name and a parent that is gone (also one in
  the bin) are refused before the insert, or `util::name_taken` translates the broken UNIQUE; else the page
  gets a fault for a mistake of its own.
- Not every "not found" has a page behind it: a background task logs and goes on.
- The page side is `ApiError::told` (`api-contract.md`).

## Traps

- `.ok_or(RepositoryError::NotFound(missing::SONG))?`, not `ok_or_else`: Clippy refuses the lazy form.
- A write reads camelCase fields and there is no `deny_unknown_fields`: a wrong field name in a trial with curl
  looks like success or like a missing field.
- A state method may ask for the same thing before the repository does; both have to refuse with a type.
- A test that calls a route only to store something binds the answer: `let _ = handler(…).await.unwrap();`.
- A helper that proves that a field is there gives the field back (`Result<(&Model, DateTime), _>`), so nobody
  needs `.expect()` after it (#644).
- **A restore of what was deleted together** compares the decoded times in Rust, never with a SQL `.eq(…)`: the
  time is stored as the text of `to_rfc3339()`, and a bound value need not spell the same (#644).
- A constant used only by the tests is imported inside their module, or the build without tests warns.
- `router/**` in a `paths:` list does not match `router.rs`; both are listed above.
