---
name: database
description: Presenter database policy — schema-change/migration rules, deploy safety and backups, settings audit log, manual import workflow, and ProPresenter library management. Use when adding a migration, changing schema, running the Import Data workflow, or touching settings persistence.
---

# Database Policy

## Schema Changes (Pre-release)

Schema is mutable during pre-release:

1. **New columns:** Add an incremental migration (e.g., `m20260408_000001_add_column.rs`) that uses `ALTER TABLE ADD COLUMN` with an idempotent guard (check `pragma_table_info` first). Register it in `lib.rs`. This ensures existing databases are upgraded automatically on startup.
2. **New tables:** May be added to the initial migration (uses `if_not_exists()`) or as an incremental migration.
3. **Destructive schema changes** (column renames, type changes): Add an incremental migration. If data must be re-imported, manually trigger the Import Data workflow after deploy.
4. The server auto-migrates on startup via `Repository::connect()`

## Deploy Safety

- Deploys NEVER delete the database — only binaries and service files are updated
- Database is backed up automatically before each deploy (5 retained in `backups/`)
- Imports happen only via the explicit Import Data workflow. Deploys never touch the database.
- A site without a database is not deployed to at all (`scripts/deploy/require_site_db.sh`): see "Library Management".

## Inspecting a production database (read-only)

Many data questions ("did this bug leave bad rows in production?", "how many
favorites are dangling?") are answerable with a single read-only query. The
live service holds the DB open in WAL mode, so a **read-only** handle cannot
disturb it — inspect freely. Never re-derive the invocation from scratch; this
is the standing procedure.

The credential is **never** committed (skills are git-committed). Keep the
value in local memory and reference it via the env-var form:

```bash
# SNV production (presenter.lan) — sqlite3 IS installed at /usr/bin/sqlite3
sshpass -p "$PRESENTER_PROD_PW" ssh newlevel@presenter.lan \
  "sqlite3 -readonly -header /opt/presenter/presenter.db 'SELECT ...'"

# PP (companion-pp.lan) — same path; sqlite3 is installed there too
sshpass -p "$PRESENTER_PROD_PW" ssh newlevel@companion-pp.lan \
  "sqlite3 -readonly -header /opt/presenter/presenter.db 'SELECT ...'"
```

**Always `-readonly` for inspection.** It opens the handle in read-only mode,
guaranteeing no statement can ever write — a safety net independent of the
query text. The DB path is `/opt/presenter/presenter.db` on both hosts.

**A prod-DB write / `DELETE` / `DROP` is a gated destructive action** and needs
explicit user approval every time (per the global `no-destructive-remote-actions`
rule). Inspection never does — but the moment a query mutates state, stop and
ask first. Never run an ad-hoc `DELETE`/`UPDATE`/`DROP` against a production DB
without approval, no matter how harmless it looks.

The useful orientation query when investigating an integrity question — run it
first to get a snapshot of the relevant counts:

```sql
SELECT (SELECT COUNT(*) FROM library_favorites),
       (SELECT COUNT(*) FROM libraries),
       (SELECT COUNT(*) FROM libraries WHERE deleted_at IS NOT NULL);
```

**Fallback when `sqlite3` is unavailable on a host** (a stripped-down image, a
restricted shell): every Python install ships the `sqlite3` stdlib module, so
the same read-only query works through it:

```bash
sshpass -p "$PRESENTER_PROD_PW" ssh newlevel@presenter.lan \
  "python3 -c \"import sqlite3; c=sqlite3.connect('file:/opt/presenter/presenter.db?mode=ro', uri=True); print(list(c.execute('SELECT COUNT(*) FROM library_favorites')))\""
```

The `?mode=ro` URI enforces read-only the same way the CLI's `-readonly` does.

## Settings Audit Log

A small setting without a table of its own lives in `app_settings` and is reached only through a `StoredSetting` (`presenter-persistence/src/repository/stored_setting.rs`): it holds the key and the form of the value. `change_setting` writes it with an audit row, `store_setting` without one (what changes during a service: the stage's layout, text mode and owner).

All settings writes (ableset, osc, resolume hosts, android stage displays, video sources) are recorded in `settings_audit` (append-only). Each entry captures:

- `setting_table`, `setting_id` — which row changed
- `source` — `http_setter` | `companion_setter` | `startup_default` | `schema_migration`
- `actor` — caller IP (from `X-Forwarded-For` or `X-Real-IP`) or `"system"` / `"companion"`
- `before_json`, `after_json` — full row state before and after

Query: `GET /integrations/audit?table=<name>&settingId=<id>&since=<rfc3339>&limit=<n>`.

Startup MUST be read-only against settings tables. The only allowed startup write is creating a singleton row if missing (with `source=startup_default`). A second startup on an unchanged DB produces zero new audit rows — enforced by the regression test in `crates/presenter-persistence/src/repository/tests.rs::second_startup_writes_no_audit_rows`.

## Manual Import

To re-import source data (ProPresenter libraries, Bibles):

1. Go to Actions > "Import Data" > Run workflow
2. Select environment (dev/production) and import type
3. Without `purge`, every library that has the name of a folder is **replaced**: its songs, the operators'
   edits in them and their entries in playlists are gone (cascade); other libraries stay
4. With `purge`, all libraries and playlists go first

## A song's name inside its `.pro` file can be junk (#875)

ProPresenter names a song after its file, so the title inside the file never shows there. LIVING
STONES' files carry conversion leftovers (`Verse 1]`), a few elsewhere a file name (`Song-1.pro`).
`is_usable_title` in the importer falls back to the file name. SNV's `sync_id`s are name-based
UUIDv5 from the #555 backfill, not the file's UUID, so a stored row maps to its file only by slide
text, and that text sits in `worship_main` + `worship_translate` (LIVING STONES: mostly the latter).

## Testing a SQL secondary-sort tie-break — insert the LOSER first (#594 lesson)

When testing that an `order_by_desc(SecondaryColumn)` tie-break actually matters (e.g.
`ensure_library`'s `order_by_desc(UpdatedAt).order_by_desc(SyncId)` in
`sync_apply.rs` — the `SyncId` tie-break decides which of several tombstoned rows sharing an
identical `UpdatedAt` wins), **insert the row that must LOSE the tie-break FIRST and the row that
must WIN it SECOND.** SQLite's `ORDER BY <primary> DESC` with NO secondary sort breaks a tie by
returning matching rows in their natural/insertion order — so if you insert the expected WINNER
first, the test still passes even with the real tie-break clause deleted from production code
(insertion order coincidentally produces the same answer). This is a genuinely vacuous oracle: it
looks like a real regression test but never fails when the thing it claims to test is removed.
Caught by an independent `superpowers:requesting-code-review` pass on #594 (the reviewer
empirically deleted the production tie-break line and reran the test to confirm). The fix costs
nothing — just insert in loser-then-winner order — but you must think about it deliberately; it is
not something `cargo test` or CI catches on its own, only a genuinely adversarial re-read (mutate
the prod line, rerun the test, see if it fails) does.

## Library Management

A site's songs live in its database: operators write and edit them there, and SNV and PP exchange them. The
ProPresenter files are in the private repository `zbynekdrlik/presenter-songs` (#1146: the texts belong to
many authors and this repository is public). No deploy brings songs.

**To add songs from ProPresenter files:** in the operator page, new song → `.pro` file. Nothing else changes.

**Import Data with `propresenter` is not for adding songs.** It takes the whole repository `presenter-songs`,
whose files are from June 2026, and puts them over the site's libraries of the same names (see "Manual Import"),
so on SNV and PP it throws away what was edited since. Use it there only when the owner asks for exactly that.

**A new site** is seeded with a copy of a running site's database, as `scripts/ops/seed_prba_from_snv.sh` did
for PRBA. Its deploy is refused until the database is there (`scripts/deploy/require_site_db.sh`). A site that
lost its database gets the newest file of its `backups/` folder back; ask the owner first, edits are lost.

**Songs of the tests** are invented: `cargo run -p presenter-importer --example make_test_songs --
tests/fixtures/libraries`. `scripts/ci/check_public_data.py` refuses any other tracked `.pro` file.

## SeaORM test seeding: NEVER `ActiveModel::insert()` on String-PK entities (#658)

`playlist_entry`'s `id` has `#[sea_orm(primary_key)]` with no `auto_increment = false`, so the
derive defaults it to auto-increment. `ActiveModel::insert(db)` then re-fetches the inserted row
via `last_insert_rowid()` — which can never find a String PK → `RecordNotFound("Failed to find
inserted item")` at runtime (compiles fine; first CI execution fails). Seed tests the way the real
writers do: `Entity::insert(active_model).exec(&db)` (plain INSERT, no readback) — the pattern in
`repository/playlist.rs`, `sync_apply_review_tests.rs`, `sync_trash_tests.rs`.
