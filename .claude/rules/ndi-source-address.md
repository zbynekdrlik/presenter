---
paths:
  - "crates/presenter-ndi/src/link.rs"
  - "crates/presenter-ndi/src/discovery.rs"
  - "crates/presenter-ndi/src/pipeline/build.rs"
  - "crates/presenter-ndi/src/manager/lifecycle.rs"
  - "crates/presenter-ndi/src/manager/supervisor.rs"
  - "crates/presenter-ndi/src/manager/silent_streak.rs"
  - "crates/presenter-cameras/src/status.rs"
  - "crates/presenter-cameras/src/turn.rs"
---

# Where an NDI source is, and why it is silent (#925, #1126, #1142)

- **Presenter knows the name, our library (nstack) the address.** `ndisrc` gets `ndi-name` and never
  `url-address`. The library looks the name up again for every connection, tries every address of the source,
  stays off the Dante network (`NSTACK_KEEP_OFF`) and leaves a sender that says another name.
- **Never nstack below 0.7.1 (nstack#59):** older ones stay with a foreign source that took the port of a dead one,
  and nothing here notices it any more.
- **Do not choose an address here again.** Until 1.7.4 presenter did (867 lines), because the closed library
  chose badly: it dialled a Dante address nobody answers at (#925), and an address dialled once is whoever
  stands there later: Arena's `out1` took the port of SP-program and was shown under its name (#1126). A fault
  in finding a source goes to nstack (a ticket with the journal of both computers).
- **The address in `GET /ndi/sources` is the first one the finder knows**, of a source with several maybe the
  Dante one. It is for the eyes; never connect to it or test it.
- **"Nedá sa pripojiť" or "Zapni výstup NDI"?** After a start without a picture `link::reaches` asks the library
  with a second receiver that takes sound only (`-10`, "texts only", means everything to nstack), from the second
  silent start on. A listed source without a connection is `unreachable`, a connected one stays `not-broadcasting`.
  The count and the address live in `SilentStreak`, and the Settings row reads that one, never a copy. The journal
  says it once for each silence, on the second start.
- **A dead connection must end in a pipeline EOS** (dev 2026-11-10: a sender came back on another port, black for
  more than 120 s). `ndisrc` posts EOS after 5 s without frames (`timeout`), and only `Stopped` makes the
  supervisor rebuild. A bin posts EOS only when EVERY sink got one, so no sink may wait for a pad that may never
  come: the audio fakesink is created in `pad-added` (`add_demux_branches`), never up front.
- **Proof at a hall:** `ss -tnp` (`ESTAB` to an address of the church's network), never one in `10.77.7.0/24`.
