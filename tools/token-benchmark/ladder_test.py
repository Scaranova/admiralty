#!/usr/bin/env python3
"""The table of LADDER-TEST.md, and with --gate its check before the repeats. Reads $TB_ROOT/results; spends nothing."""
import argparse
import json
import os
import statistics
import sys
from pathlib import Path

RUNGS = ("haiku", "sonnet", "opus", "fable")
CEILING = {"light": "haiku", "standard": "sonnet", "deep": "opus"}
SIDES = {"v120": "1.2.0, ladder off", "v130": "1.2.0 with flexible effort, ladder on"}


def rung(model: str) -> str:
    return next((r for r in RUNGS if r in model), model or "not started")


def lower(order: dict) -> bool:
    """Whether the order started below the model its effort names."""
    start, ceiling = rung(order["started_on"]), CEILING.get(order["effort"])
    return start in RUNGS and ceiling is not None and RUNGS.index(start) < RUNGS.index(ceiling)


def spread(values: list[float], form: str) -> str:
    return f"{statistics.median(values):{form}} ({min(values):{form}} to {max(values):{form}})" if values else "-"


def apart(a: list[float], b: list[float]) -> str:
    if len(a) < 3 or len(b) < 3:
        return "not proven (fewer than three runs)"
    change = f"{statistics.median(b) / statistics.median(a) - 1:+.0%}"
    return change if max(a) < min(b) or max(b) < min(a) else f"{change}, not proven (runs overlap)"


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--gate", action="store_true")
    options = p.parse_args()
    root = Path(os.environ.get("TB_ROOT", "~/.local/share/tb-ladder")).expanduser()
    runs = [json.loads(f.read_text()) for f in sorted(root.glob("results/*/run.json"))]
    void, runs = [r for r in runs if r["invalid"]], [r for r in runs if not r["invalid"]]
    if options.gate:
        on = [r for r in runs if r["side"] == "v130"]
        if not on:
            print("no valid run with the ladder on yet")
            return 1
        low = [o for o in on[0]["orders"] if lower(o)]
        print(f"{on[0]['id']}: {len(low)} of {len(on[0]['orders'])} orders started on a lower rung")
        return 0 if low else 1
    for case in sorted({r["case"] for r in runs}):
        print(f"\n### {case}\n\n| Side | Checks passed | All orders done | USD, those runs | Seconds, those runs | Orders started lower | Climbs | Orders sent back |\n|---|---|---|---|---|---|---|---|")
        cost, time = {}, {}
        for side, name in SIDES.items():
            mine = [r for r in runs if r["case"] == case and r["side"] == side]
            orders = [o for r in mine for o in r["orders"]]
            whole = [r for r in mine if r["orders_met"]]        # a run with orders left open did not do the whole job
            cost[side], time[side] = [r["total"]["usd"] for r in whole], [r["seconds"] for r in whole]
            print(f"| {name} | {sum(r['passed'] for r in mine)}/{len(mine)} | {sum(bool(r['orders_met']) for r in mine)}/{len(mine)} | {spread(cost[side], '.3f')} | {spread(time[side], '.0f')} | "
                  f"{sum(map(lower, orders))}/{len(orders)} | {sum(len(o['climbs']) for o in orders)} | {sum(bool(o['sent_back']) for o in orders)} |")
        if short := [r["id"] for r in runs if r["case"] == case and not r["orders_met"]]:
            print(f"\nLeft out of cost and time: {', '.join(short)} ended with orders open, so part of the work was not done.")
        print(f"\nLadder on against off: cost {apart(cost['v120'], cost['v130'])}; time {apart(time['v120'], time['v130'])}.")
    print("\nEach run:")
    for r in runs:
        print(f"- {r['id']}: {'passed' if r['passed'] else 'FAILED'}, {r['status']}, {r['total']['usd']:.3f} USD, {r['seconds']:.0f} s, orders "
              f"{r['orders_handed_out']}/{r['orders_given']} done: " + ", ".join(f"{o['ship']} {o['effort']} on {rung(o['started_on'])}" for o in r["orders"]))
    for r in void:
        print(f"- void: {r['id']}: {r['invalid'][0]}, {r['total']['usd']:.3f} USD")
    return 0


if __name__ == "__main__":
    sys.exit(main())
