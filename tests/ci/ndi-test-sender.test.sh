#!/usr/bin/env bash
# scripts/ci/ndi-test-sender.sh: a sender that crashed is started again, and
# stopping the script stops the sender too.
set -euo pipefail

SCRIPT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/../../scripts/ci/ndi-test-sender.sh"
home="$(mktemp -d)"
trap 'rm -rf "$home"' EXIT

cat > "$home/sender" <<'SENDER'
#!/usr/bin/env bash
# Crashes the first time, then stays.
echo $$ >> "$(dirname "$0")/starts"
[ "$(wc -l < "$(dirname "$0")/starts")" -gt 1 ] || kill -ABRT $$
exec sleep 60
SENDER
chmod +x "$home/sender"
touch "$home/starts"

NDI_TEST_SENDER_PAUSE=0.1 bash "$SCRIPT" "$home/sender" > "$home/log" 2>&1 &
script=$!
for _ in $(seq 100); do
    [ "$(wc -l < "$home/starts")" -ge 2 ] && break
    sleep 0.1
done
second="$(sed -n 2p "$home/starts")"
if [ -z "$second" ] || ! kill -0 "$second"; then
    echo "FAIL: the sender was not started again"
    cat "$home/log"
    exit 1
fi
grep -q "ended with 134" "$home/log" || { echo "FAIL: the crash is not told"; cat "$home/log"; exit 1; }

kill "$script"
wait "$script" || true
for _ in $(seq 50); do
    kill -0 "$second" 2>/dev/null || { echo "PASS"; exit 0; }
    sleep 0.1
done
echo "FAIL: the sender goes on after the script ended"
kill "$second"
exit 1
