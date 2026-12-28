---
paths:
  - "Cargo.lock"
  - "Cargo.toml"
  - "crates/*/Cargo.toml"
  - "deny.toml"
  - ".cargo/audit.toml"
---

# Dependency updates and advisory ignores (#522)

- **An advisory ignore lives in TWO files.** Every RUSTSEC id is listed in both
  `deny.toml` (`[advisories] ignore`) and `.cargo/audit.toml`. Add or remove an id in both
  at once, each entry with its ticket number. Only `cargo audit` reads the interface's own lock
  too (`--file crates/presenter-ui/Cargo.lock`), so an id that only the interface has stands in
  `.cargo/audit.toml` alone, with that said beside it: in `deny.toml` it would hide nothing.
- **Before blaming a transitive parent, run `cargo tree -i <crate>`.** The parent may not
  be the only holder. quick-xml 0.39 was held by gst-plugin-ndi AND by presenter-bible's
  own `quick-xml` dependency (the Strong's lexicon, `presenter-bible/src/lexicon.rs`). A
  direct dependency moves with an API port in the same PR.
- **Keep the lock diff minimal.** After a manifest bump, run `cargo update -p <parent>`
  from the committed lock (`git checkout HEAD -- Cargo.lock` first if needed). Never
  `cargo update -p <crate>@<old-version>`: that re-resolves far more. In #522 it
  silently downgraded 8 `windows-sys` edges. Check with `git diff --stat Cargo.lock`.
- **A parser library bump on an import path:** prove the output is unchanged before you
  decide whether a parser-version bump (and re-import) is owed. Dump the full parse of
  the bundled data with the old and the new code and `cmp` the dumps. #522 did this for
  the lexicon: identical, so `STUDY_PARSER_VERSION` stayed.
- quick-xml 0.42 API: `local_name().as_ref()` is `&str`; `BytesText/BytesRef::decode()`
  became `xml10_content()`; `Attribute::unescape_value()` became
  `normalized_value(XmlVersion::Implicit1_0)` (the old name is a deprecated alias of it).
- **Adding a NEW crate can flip unrelated `windows-sys` edges in the lock** (#1078, cargo 1.99): the
  resolve for `ppp` re-pointed eight `windows-sys 0.59` edges to `0.61` (errno, rustix, tempfile …),
  even with `cargo metadata --offline`. Keep the lock minimal by hand: restore the committed lock,
  insert the new `[[package]]` entry (name, version, source, checksum, dependencies copied from the
  resolved diff) and its name in the consumer's `dependencies`, then prove it with
  `cargo metadata --format-version 1 --offline --locked > /dev/null` (fails if the lock is incomplete).
- **chrono is ignored as unmaintained (RUSTSEC-2026-0543, #972); no vulnerability.** sea-orm / sqlx
  hold it, our own date code uses it too. When you bump one of those, look whether the new
  version still depends on chrono; once the last one lets go, move our code to `jiff` and drop both ignores.
