#!/usr/bin/env -S uv run --quiet --no-project --script
# /// script
# requires-python = ">=3.11"
# ///
"""Label Tier 2 openings blind and measure their spread.

    score.py results/tier2/baseline.jsonl [results/tier2/<candidate>.jsonl ...] --labeler gemini-4-neon
             [--out results/tier2/report]

One call labels every opening from every file together, shuffled and numbered, so the labeler can't
tell the variants apart and uses the same words for the same motif. The labels are kept in
<out>-labels.json and reused until the openings change. The first file's variant is the baseline
the others are compared with.
"""
import argparse
from collections import Counter, defaultdict
from itertools import combinations
import json
from pathlib import Path
import random
import re
from statistics import mean
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from lib import records
from lib.providers import Call, ask_json, preflight
from lib.stats import bootstrap, collision, entropy, evenness, permutation, rate

TAXONOMY = json.loads((HERE / "taxonomy.json").read_text())
LEXICON = {group: {name: re.compile(pattern, re.IGNORECASE) for name, pattern in entries.items()}
           for group, entries in json.loads((HERE / "lexicon.json").read_text()).items()}
ASPECTS = ((0.6, "tall"), (0.9, "portrait"), (1.1, "square"), (1.7, "landscape"), (float("inf"), "panoramic"))
AXES = ("subject", "lighting", "palette", "aspect", "ground", "workflow")
SIZES = {**{axis: len(kinds) for axis, kinds in TAXONOMY.items()}, "aspect": len(ASPECTS)}
KEY = ("variant", "model", "box", "n")


def name(row):
    return "/".join(str(row[key]) for key in KEY)


def aspect(value):
    return next(kind for limit, kind in ASPECTS if value < limit)


def prose(opening):
    """What the painter wrote. The tube list is a list, so it stays out of the word search."""
    return "\n".join(str(opening[field]) for field in ("picture", "light", "color", "ground", "working"))


def label(rows, model, seed=0):
    """Blind labels for every opening, by name."""
    order = sorted(rows, key=name)
    random.Random(seed).shuffle(order)
    taxonomy = "\n".join(f"{axis}:\n" + "\n".join(f"- {kind}: {means}" for kind, means in kinds.items()) for axis, kinds in TAXONOMY.items())
    plans = "\n\n".join(f'<plan number="{at}">\n{prose(row["opening"])}\nTubes: {", ".join(map(str, row["opening"]["tubes"]))}\n</plan>'
                        for at, row in enumerate(order, 1))
    message = (HERE / "label.md").read_text().replace("{taxonomy}", taxonomy).replace("{plans}", plans)
    found, _ = ask_json(Call(model, "You sort descriptions of paintings into categories.", message, "medium"))
    return {name(row): check(found.get(str(at)), at) for at, row in enumerate(order, 1)}


def check(labels, at):
    if not labels or not str(labels.get("motif", "")).strip():
        raise ValueError(f"the labeler left out plan {at} or its motif")
    for axis, kinds in TAXONOMY.items():
        if labels.get(axis) not in kinds:
            raise ValueError(f"plan {at}: {axis} {labels.get(axis)!r} is not in the taxonomy")
    return {**{axis: labels[axis] for axis in TAXONOMY}, "motif": " ".join(labels["motif"].lower().split())}


def spread(items):
    """Mean entropy over the six axes."""
    return mean(entropy([item[axis] for item in items]) for axis in AXES)


def overlap(a, b):
    return sum(a[axis] == b[axis] for axis in AXES)


def hit_rates(items, group):
    return {word: rate(word in item[group] for item in items) for word in LEXICON[group]}


def arm(items):
    pairs = list(combinations(items, 2))
    motifs = Counter(item["motif"] for item in items)
    axes = {}
    for axis in AXES:
        labels = [item[axis] for item in items]
        low, high = bootstrap(labels, entropy)
        axes[axis] = {"entropy": entropy(labels), "low": low, "high": high, "evenness": evenness(labels, SIZES[axis]),
                      "counts": dict(Counter(labels).most_common())}
    closest = sorted(pairs, key=lambda pair: (pair[0]["motif"] != pair[1]["motif"], -overlap(*pair)))[:5]
    return {
        "n": len(items), "mean_entropy": spread(items), "axes": axes,
        "attractors": {"any": rate(bool(item["attractors"]) for item in items), "each": hit_rates(items, "attractors")},
        "cliches": {"any": rate(bool(item["cliches"]) for item in items), "each": hit_rates(items, "cliches")},
        "collapse": {
            "same_motif": collision([item["motif"] for item in items]),
            "top_motif": {"motif": motifs.most_common(1)[0][0], "share": motifs.most_common(1)[0][1] / len(items)},
            "motifs": dict(motifs.most_common()),
            "shared_axes": mean(overlap(a, b) for a, b in pairs) / len(AXES) if pairs else None,
            "closest": [{"pair": [a["name"], b["name"]], "same_motif": a["motif"] == b["motif"], "shared_axes": overlap(a, b)} for a, b in closest],
        },
    }


def compare(base, other):
    """Differences from the baseline, with permutation p-values."""
    def hits(group):
        return lambda items: mean(len(item[group]) for item in items)
    measures = {"mean_entropy": spread, "attractors_per_opening": hits("attractors"), "cliches_per_opening": hits("cliches"),
                "same_motif": lambda items: collision([item["motif"] for item in items])}
    return {key: {"baseline": measure(base), "candidate": measure(other), "p": permutation(base, other, measure)}
            for key, measure in measures.items()}


def report(rows, labels):
    arms = defaultdict(list)
    for row in rows:
        text = prose(row["opening"])
        arms[row["variant"], row["model"], row["box"]].append(
            {"name": name(row), **labels[name(row)], "aspect": aspect(row["opening"]["aspect"]),
             **{group: [word for word, pattern in words.items() if pattern.search(text)] for group, words in LEXICON.items()}})
    first = rows[0]["variant"]
    return {
        "arms": [{"variant": v, "model": m, "box": b, **arm(items)} for (v, m, b), items in arms.items()],
        "comparisons": [{"variant": v, "against": first, "model": m, "box": b, **compare(arms[first, m, b], items)}
                        for (v, m, b), items in arms.items() if v != first and (first, m, b) in arms],
    }


def percent(found):
    return "-" if found["rate"] is None else f"{found['rate']:.0%}"


def markdown(found):
    lines = ["# Opening spread", "", "Entropy in bits over blind labels, with a 95% bootstrap interval. Small samples understate entropy, "
             "so compare arms with the same number of openings.", "",
             f"| variant | model | box | n | mean | {' | '.join(AXES)} |", "|---|---|---|---|---|" + "---|" * len(AXES)]
    for item in found["arms"]:
        axes = [f"{axis['entropy']:.2f} ({axis['low']:.2f}-{axis['high']:.2f})" for axis in item["axes"].values()]
        lines.append(f"| {item['variant']} | {item['model']} | {item['box']} | {item['n']} | {item['mean_entropy']:.2f} | {' | '.join(axes)} |")
    lines += ["", "| variant | model | box | any attractor | any cliché | two share a motif | commonest motif | axes two share |", "|---|---|---|---|---|---|---|---|"]
    for item in found["arms"]:
        fall = item["collapse"]
        shared = "-" if fall["shared_axes"] is None else f"{fall['shared_axes']:.0%}"
        lines.append(f"| {item['variant']} | {item['model']} | {item['box']} | {percent(item['attractors']['any'])} | {percent(item['cliches']['any'])} | "
                     f"{fall['same_motif']:.0%} | {fall['top_motif']['motif']} ({fall['top_motif']['share']:.0%}) | {shared} |")
    for item in found["arms"]:
        lines += ["", f"## {item['variant']}, {item['model']}, {item['box']} box", ""]
        lines += [f"- {axis}: " + ", ".join(f"{kind} {count}" for kind, count in seen["counts"].items()) for axis, seen in item["axes"].items()]
        for group in LEXICON:
            seen = [f"{word} {percent(hit)}" for word, hit in item[group]["each"].items() if hit["rate"]]
            lines.append(f"- {group}: " + (", ".join(seen) or "none"))
    if found["comparisons"]:
        lines += ["", "## Against the baseline", "", "| variant | model | box | measure | baseline | candidate | p |", "|---|---|---|---|---|---|---|"]
        for item in found["comparisons"]:
            for key in ("mean_entropy", "attractors_per_opening", "cliches_per_opening", "same_motif"):
                lines.append(f"| {item['variant']} | {item['model']} | {item['box']} | {key.replace('_', ' ')} | "
                             f"{item[key]['baseline']:.2f} | {item[key]['candidate']:.2f} | {item[key]['p']:.3f} |")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("results", type=Path, nargs="+")
    parser.add_argument("--labeler", required=True)
    parser.add_argument("--out", type=Path, default=HERE.parent / "results/tier2/report")
    args = parser.parse_args()
    preflight([args.labeler])
    rows = [row for path in args.results for row in records.latest(records.read(path), KEY) if not row.get("error")]
    if not rows:
        parser.error("no openings to score")
    kept = args.out.with_name(args.out.name + "-labels.json")
    openings = {name(row): row["opening"] for row in rows}
    saved = json.loads(kept.read_text()) if kept.exists() else {}
    if saved.get("openings") != openings or saved.get("labeler") != args.labeler:
        saved = {"labeler": args.labeler, "openings": openings, "labels": label(rows, args.labeler)}
        kept.parent.mkdir(parents=True, exist_ok=True)
        kept.write_text(json.dumps(saved, indent=2, ensure_ascii=False) + "\n")
    found = report(rows, saved["labels"])
    args.out.with_suffix(".json").write_text(json.dumps(found, indent=2, ensure_ascii=False) + "\n")
    args.out.with_suffix(".md").write_text(markdown(found))
    print(markdown(found))


if __name__ == "__main__":
    main()
