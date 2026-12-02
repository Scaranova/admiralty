#!/usr/bin/env bash
# Start Admiralty so that other machines of the local network can open it.
#
#   ./lan.sh              daemon + window on this PC
#   ./lan.sh serve        daemon only
#   PORT=8080 ./lan.sh    another port (default 7341)
#
# There is no login: whoever opens the address commands the ships, and they act on this PC. Trusted networks only.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
PORT="${PORT:-7341}"

if [ -n "$(ss -Hltn "sport = :$PORT")" ]; then
    echo "Port $PORT is already in use: close the running Admiralty first, or choose another one with PORT=…" >&2
    exit 1
fi

if command -v mise >/dev/null; then mise exec rust@stable -- cargo build --release
else cargo build --release; fi

IP="$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p')"
echo
echo "From another machine:  http://${IP:-<this PC>}:$PORT"
if systemctl is-active --quiet ufw; then
    echo "The firewall is on. If the page does not open, allow your network once:"
    echo "  sudo ufw allow from ${IP%.*}.0/24 to any port $PORT proto tcp"
fi
echo "No login: anyone on this network can command the ships. Stop with Ctrl+C."
echo

ADMIRALTY_ADDR="0.0.0.0:$PORT" exec ./target/release/admiralty "$@"
