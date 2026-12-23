"""The event log: what happened to stock and orders, in order."""

from . import clock


def record(store, event: str, **details) -> None:
    store.events.append({"at": clock.stamp(clock.now()), "event": event, "details": details})


def tail(store, last: int | None = None) -> list[dict]:
    if last is None:
        return list(store.events)
    return store.events[-last:] if last > 0 else []


def line(event: dict) -> str:
    details = " ".join(f"{key}={value}" for key, value in event["details"].items())
    return f"{event['at']}  {event['event']}  {details}"
