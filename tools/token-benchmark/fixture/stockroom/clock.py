"""The current time, always aware and in UTC."""

import os
from datetime import datetime, timezone


def now() -> datetime:
    fixed = os.environ.get("STOCKROOM_NOW")
    if fixed:
        return parse(fixed)
    return datetime.now(timezone.utc).replace(microsecond=0)


def parse(text: str) -> datetime:
    """ISO 8601; a time without an offset is UTC."""
    moment = datetime.fromisoformat(text.replace("Z", "+00:00"))
    if moment.tzinfo is None:
        moment = moment.replace(tzinfo=timezone.utc)
    return moment.astimezone(timezone.utc)


def stamp(moment: datetime) -> str:
    return moment.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
