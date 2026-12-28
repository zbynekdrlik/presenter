#!/usr/bin/env bash
# Our own NDI library, nstack, in the version that nstack_pin.json names (#1142).
#
#   nstack.sh fetch <folder>   puts it there as libndi.so.6, the name NDI programs look for
#   nstack.sh install <host>   the same into /usr/lib/nstack of the host, when another one is there
#
# The repository of nstack is private: its file belongs into no artifact and no release of ours. `gh`
# reads it with the login of the account the runner works under.
# A new version: version and sha256 (the release's libnstack.so.sha256) in the pin. The NDI tests of the
# pipeline fetch the same pin, so no hall gets a version they have not passed.
set -euo pipefail

HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
FOLDER=/usr/lib/nstack
FILE=libndi.so.6
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

read -r VERSION SHA < <(python3 -I -c \
  'import json, sys; pin = json.load(open(sys.argv[1])); print(pin["version"], pin["sha256"])' "$HERE/nstack_pin.json")
if [[ ! $VERSION =~ ^[0-9.]+$ || ! $SHA =~ ^[0-9a-f]{64}$ ]]; then
  echo "::error::nstack_pin.json needs a version and a sha256" >&2
  exit 1
fi

download() {
  gh release download "v$VERSION" --repo zbynekdrlik/nstack --pattern libnstack.so --dir "$WORK"
  echo "$SHA  $WORK/libnstack.so" | sha256sum --check --quiet -
}

case "${1:-} ${2:-}" in
  "fetch "?*)
    download
    install -D -m 0755 "$WORK/libnstack.so" "$2/$FILE"
    echo "nstack $VERSION is in $2"
    ;;
  "install "?*)
    # No file is an answer (an empty one); a host that cannot be reached ends the deploy here.
    HAVE=$(ssh "$2" "if [ -f $FOLDER/$FILE ]; then sha256sum < $FOLDER/$FILE; fi" < /dev/null)
    if [ "${HAVE%% *}" = "$SHA" ]; then
      echo "nstack $VERSION is already on $2"
      exit 0
    fi
    download
    # Checked again at the far end and loaded once (a build for a newer system would leave the hall without
    # a picture), then renamed: a server that runs keeps the file it has open.
    ssh "$2" "set -e; sudo install -d -m 0755 $FOLDER; sudo tee $FOLDER/$FILE.new > /dev/null
      sudo chmod 0755 $FOLDER/$FILE.new
      { echo '$SHA  $FOLDER/$FILE.new' | sha256sum --check --quiet - &&
        python3 -I -c 'import ctypes, sys; ctypes.CDLL(sys.argv[1])' $FOLDER/$FILE.new; } ||
        { sudo rm -f $FOLDER/$FILE.new; exit 1; }
      sudo mv -f $FOLDER/$FILE.new $FOLDER/$FILE" < "$WORK/libnstack.so"
    echo "nstack $VERSION is on $2"
    ;;
  *)
    echo "usage: nstack.sh fetch <folder> | install <host>" >&2
    exit 2
    ;;
esac
