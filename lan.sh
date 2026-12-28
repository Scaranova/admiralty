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

# rustup installs here; a terminal opened before the installation does not have it in its PATH yet.
export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"

if command -v mise >/dev/null; then CARGO=(mise exec rust@stable -- cargo)
elif command -v cargo >/dev/null; then CARGO=(cargo)
else
    echo "Rust is missing. Install it, then run this script again:" >&2
    echo "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal" >&2
    exit 1
fi

# The desktop window is compiled in, so its libraries are needed even for `serve`.
if ! command -v cc >/dev/null || ! command -v pkg-config >/dev/null || ! pkg-config --exists webkit2gtk-4.1 gtk+-3.0; then
    if command -v apt-get >/dev/null; then
        echo "Installing the build libraries (once; sudo may ask for your password)…"
        sudo apt-get update || true  # an unrelated broken repository must not stop us
        sudo apt-get install -y build-essential pkg-config libgtk-3-dev libwebkit2gtk-4.1-dev
    else
        echo "Missing build libraries: install a C compiler, pkg-config, and the GTK 3 and webkit2gtk-4.1 development packages." >&2
        exit 1
    fi
fi

# What ufw's settings ($1) say of the firewall. Its service is no sign: it counts as active with the firewall off. The rules
# in force are for root to read.
firewall() {
    local allow="sudo ufw allow from ${IP%.*}.0/24 to any port $PORT proto tcp"
    case "$(sed -n 's/^ENABLED=//p' "$1" 2>/dev/null | tail -n 1)" in
        yes) printf '%s\n' "Firewall: ufw is set to be on. If the page does not open, allow your network once:" "  $allow" ;;
        no) echo "Firewall: ufw is set to be off, so it protects nothing here. Another firewall may be running; this script cannot tell." ;;
        *) if command -v ufw >/dev/null || [ -e "$1" ]; then echo "Firewall: ufw is installed, but its settings cannot be read. To see whether it is on: sudo ufw status"; fi ;;
    esac
}

"${CARGO[@]}" build --release

IP="$(ip -4 route get 1.1.1.1 2>/dev/null | sed -n 's/.* src \([0-9.]*\).*/\1/p' || true)"
echo
echo "From another machine:  http://${IP:-<this PC>}:$PORT"
firewall /etc/ufw/ufw.conf
echo "No login: anyone on this network can command the ships. Stop with Ctrl+C."
echo

# The quick judge of requests, and what the benchmark was run with: on unless set to 0 (docs/efficiency-switches.md): ADMIRALTY_CACHE_5M=0 ./lan.sh
for switch in QUICK_JUDGE SHORT_TOOLS ONE_CALL_VERDICT CACHE_5M COMPACT_BY_DEBT COMPACT_AT_EXPIRY; do
    name="ADMIRALTY_$switch"
    export "$name=${!name:-1}"
done

ADMIRALTY_ADDR="0.0.0.0:$PORT" exec ./target/release/admiralty "$@"
