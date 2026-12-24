"""Append-only JSONL results, so an interrupted run picks up where it stopped."""
import json
from pathlib import Path


def read(path):
    path = Path(path)
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()] if path.exists() else []


def append(path, row):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a") as file:
        file.write(json.dumps(row, ensure_ascii=False) + "\n")


def latest(rows, key):
    """One row per key: the last without an error, or the last."""
    kept = {}
    for row in rows:
        at = tuple(row[name] for name in key)
        if at not in kept or not row.get("error") or kept[at].get("error"):
            kept[at] = row
    return list(kept.values())
