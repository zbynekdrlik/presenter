---
paths:
  - "crates/presenter-api/**"
  - "crates/presenter-server/src/router/contract.rs"
  - "crates/presenter-ui/src/api/**"
---

# The contract between the server and the pages (#1142)

- A request is one line of `endpoints!` in `presenter-api`: method, address, what fills its braces (`at`),
  what it asks (`ask`) and what it answers. The server serves it with `.serve(ReadChapter, chapter)`, a
  page makes it with `call(ReadChapter, at, ask)`. No address and no wire struct is written anywhere else.
  `scripts/ci/test_wire_types.py` refuses a second one on the page. An address that no page asks (Companion,
  dcontroller, a script) stays a plain route until a page does. What nobody asks, nobody at a hall and no
  test, is removed. A field that a page needed until now is first allowed to be missing (`#[serde(default)]`)
  and removed a release later: a page opened before the deploy still reads the answer. The live messages are types of
  `presenter-core`; the contract names their sockets (`live.rs`).
- `GET` and `DELETE` ask in the address, the others in a JSON body, never both. In the address the fields
  stand in the order of their names and one that is `None` is left out: a browser test that catches a
  request must not count on another order.
- **Keep the wire while changing it:** its answers are recorded (`.claude/rules/recordings.md`). Pages
  that are open during a deploy, Companion, dcontroller, songplayer and the stage launcher use the same
  addresses.
- A type of the contract is what travels. When the state keeps the same fields, the state uses the
  contract's type; a second struct with the same fields is what this crate removed.
- Every refusal has the body `{ "message": … }`, a Slovak sentence for the reader, and sometimes a `detail` for
  a programmer (`repository-error-pattern.md`). On the page `ApiError::Refused(status, sentence)` carries it;
  `Status` means that somebody on the way answered.
- **A failed request is said by `talk.failed("Zmazanie zlyhalo", &err)`**, or `err.told(…)` where the words stand
  in the page: the server's own sentence alone, else what failed and why. `err.why()` is the reason alone, for a
  line that must also say what did not happen ("Verš sa nezobrazil: …"). `ApiError` has no `Display`, so nobody
  prints a number or an English text by accident; the log takes `{err:?}`.
- **What a page reads is a `Read<T>`** (`state/read.rs`): on its way, here, or failed with the words for the page. So
  a list never says "Žiadne…" of what it could not read. `renew` keeps the old rows when a later read fails;
  `components/unread.rs::Unread` is the one picture of a failure, with the key "Skúsiť znova", or without it where the
  page asks again by itself. **A form over a stored value stands in `UntilRead`**: it is closed until the value was
  read. Swallowing that error once made the page store its built-in letter limit over the hall's (1.19.0).
- `send` instead of `call` for a save that must outlive the page (`keepalive`): it hands the request to the
  browser before it returns.
