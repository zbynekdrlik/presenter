# Presenter

The program that runs our church's screens during services: song lyrics, Bible verses, timers, stage
displays, stream graphics, and live text for the interpreter and for guests. It also has a study Bible and
helps to prepare sermons.

It is one Rust server with a WebAssembly interface and one SQLite file. AbleSet and Ableton start the songs,
Resolume Arena shows them on the LED wall, Bitfocus Companion gives buttons, NDI cameras go to the TVs on
stage, and the preacher's microphone comes over Dante.

It is made for our own services, not as a general product. The code is public so that others can read it.

## Where to read

- [Architecture](docs/architecture.md): the parts and how a change reaches the screens
- [What the church needs](docs/functional-needs.md)
- [Configuration](docs/configuration.md): environment variables and the Companion socket
- [Decision records](docs/adr/README.md) and [the designs the code cites](docs/design/README.md)
- [Runbook](docs/ops/runbook.md): what to do on the machines
- [CLAUDE.md](CLAUDE.md): commands, versions, CI, deploy and the rules of this repository

## Build and run

```bash
bash scripts/build-ui.sh            # the interface; the server embeds it
cargo run -p presenter-server       # PRESENTER_PORT, PRESENTER_DB_URL
cargo test --workspace --all-features
(cd crates/presenter-ui && cargo test --lib)
```

A new machine is prepared with `scripts/ops/bootstrap-host.sh` (system libraries, GStreamer, Rust, browsers
for the tests). NDI needs the NDI runtime, which may not be distributed with the program; see the runbook.

## Licence

MIT. Third-party data and code: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Of the Bible translations
only the public-domain King James Version is in this repository.
