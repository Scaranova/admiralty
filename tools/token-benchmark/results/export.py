#!/usr/bin/env python3
"""Writes runs.csv, figures only (no text of any session), from the results of the two roots given. Spends nothing.

    python3 results/export.py ~/.local/share/tb ~/.local/share/tb-ladder
"""
import csv
import json
import sys
from pathlib import Path

FIELDS = ("input", "write_5m", "write_1h", "read", "output", "calls", "usd")


def main() -> None:
    with (Path(__file__).parent / "runs.csv").open("w", newline="") as out:
        w = csv.writer(out)
        w.writerow(["run", "case", "side", "commit", "harness", "status", "passed", "void", "seconds", *FIELDS, "usd_equal_cache_price", "processes", "requests",
                    "refused_writes", "compactions", "orders_done"])
        for root in sys.argv[1:]:
            for f in sorted(Path(root).expanduser().glob("results/*/run.json")):
                d = json.loads(f.read_text())
                t = d["total"]
                w.writerow([d["id"], d["case"], d["side"], (d.get("build") or {}).get("commit", "")[:7], d.get("harness", "")[:7], d["status"], int(d["passed"]),
                            int(bool(d.get("invalid"))), d["seconds"], *(t[k] for k in FIELDS), round(t["usd"] + t["write_5m"] * 3e-6, 6), d["processes"],
                            (d.get("requests") or {}).get("total", ""), d.get("refused_writes", ""), d.get("compactions", ""), d.get("orders_met", "")])


if __name__ == "__main__":
    main()
