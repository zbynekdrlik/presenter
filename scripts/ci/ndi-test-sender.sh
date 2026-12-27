#!/usr/bin/env bash
# ndi-test-sender.sh <program>: the sender of the test picture, started again
# when it ends.
#
# It sends through the closed NDI library, as the programs in the hall do. That
# library can end the whole program when listeners come and go ("terminate
# called after throwing an instance of 'std::system_error'", 27.12.2026), and
# without the sender every later test of the lane fails. The server's own side
# of it, a source that ends and comes back, has its own test.
set -euo pipefail

sender=""
trap 'if [ -n "$sender" ]; then kill "$sender" 2>/dev/null || true; fi; exit 0' TERM INT

while true; do
    "$1" &
    sender=$!
    ended=0
    wait "$sender" || ended=$?
    echo "::warning::the sender of the test picture ended with $ended; starting it again"
    sleep "${NDI_TEST_SENDER_PAUSE:-1}"
done
