#!/usr/bin/env bash
# #918, #1146: a site's songs, edits and settings are only in its database. A deploy never starts
# a site on a fresh one: a lost database is restored from its backup, and a new site is seeded
# with a copy of a running one (as scripts/ops/seed_prba_from_snv.sh did for PRBA).
# Usage: require_site_db.sh <db_path>   (runs on the target host)
set -euo pipefail

DB_PATH="${1:?usage: require_site_db.sh <db_path>}"
if [ ! -s "$DB_PATH" ]; then
  echo "::error::database missing or empty at $DB_PATH — restore the newest file of $(dirname "$DB_PATH")/backups, or seed a new site with a copy of a running one (skill database)"
  exit 1
fi
echo "Database present: $DB_PATH ($(stat -c %s "$DB_PATH") bytes)"
