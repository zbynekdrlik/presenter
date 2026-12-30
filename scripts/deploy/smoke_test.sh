#!/usr/bin/env bash
# Whether Presenter serves what a service needs, asked on its own machine after a deploy:
#   smoke_test.sh <port> [<the guests' port>]
# The guests' port is what the public tunnel without a login reaches (#999): only their page
# may be there, and on the main port the home page.
set -euo pipefail

site="http://localhost:$1"
guests="${2:+http://localhost:$2}"

fail() {
  echo "::error::after the deploy: $1"
  exit 1
}

expect() { # <status> <address>
  local got
  got=$(curl -s -m 20 -o /dev/null -w "%{http_code}" "$2") || true
  [ "$got" = "$1" ] || fail "$2 returned HTTP $got, not $1"
}

# The home page is told by its own links: what else is in it (a font, a style) changes.
is_home() {
  local page
  page=$(curl -sf -m 20 "$1/") || fail "$1/ does not answer"
  [[ $page == *'data-role="home-'* ]]
}

for path in stage stage/snapshot ui/operator; do
  expect 200 "$site/$path"
done
is_home "$site" || fail "$site/ is not the home page"
echo "the stage, the operator's page and the home page answer"

if [ -n "$guests" ]; then
  for path in ui/operator ui/settings settings listen/status libraries/summary; do
    expect 404 "$guests/$path"
  done
  expect 200 "$guests/"
  ! is_home "$guests" || fail "$guests/ serves the home page to the guests"
  echo "the guests get their page and nothing else"
fi
