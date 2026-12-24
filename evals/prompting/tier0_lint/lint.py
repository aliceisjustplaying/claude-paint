#!/usr/bin/env -S uv run --quiet --no-project --script
# /// script
# requires-python = ">=3.11"
# ///
"""Tier 0: what the prompts suggest without meaning to.

    lint.py [--variant baseline] [--out results/baseline_tier0.json]

Reports where the audit's attractors (A1-A20) still stand in the text painters and critics read,
how often each file names subjects, lights, pigments and techniques, its size, and places where two
prompts disagree. It reports; it does not pass or fail. No model runs.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from lib.prompts import load, phrase, tokens

RULES = json.loads(Path(__file__).with_name("rules.json").read_text())


def find(pattern, document):
    for match in phrase(pattern).finditer(document.text):
        yield {"path": document.path, "line": document.line + document.text.count("\n", 0, match.start()),
               "quote": " ".join(match[0].split())}


def attractors(bundles):
    """One finding per rule; a passage shared by two bundles counts once."""
    for rule in RULES["attractors"]:
        hits = {}
        for name, documents in bundles.items():
            for document in documents:
                for pattern in rule["patterns"]:
                    for hit in find(pattern, document):
                        key = (hit["path"], hit["line"], hit["quote"])
                        hits.setdefault(key, {**hit, "bundles": []})["bundles"].append(name)
        yield {key: rule[key] for key in ("id", "severity", "kind", "effect")} | {"hits": [hits[key] for key in sorted(hits)]}


def contradictions(variant):
    def look(claim):
        text = variant.read(claim["path"])
        match = phrase(claim["pattern"]).search(text)
        return match and {"path": claim["path"], "line": text.count("\n", 0, match.start()) + 1, "quote": " ".join(match[0].split())}
    for rule in RULES["contradictions"]:
        present = [look(claim) for claim in rule["present"]]
        if all(present) and not any(look(claim) for claim in rule.get("absent", [])):
            yield {"id": rule["id"], "summary": rule["summary"], "evidence": present}


def lexicon(text):
    """Words of each kind outside tables, where a tube list has to name its tubes."""
    prose = "\n".join(line for line in text.splitlines() if not line.startswith("|"))
    counts = {}
    for kind, words in RULES["lexicon"].items():
        found = Counter(match.lower() for match in re.findall(rf"\b(?:{words})s?\b", prose, re.IGNORECASE))
        counts[kind] = dict(found.most_common())
    return counts


def lint(variant):
    bundles = {name: variant.bundle(name) for name in variant.bundles}
    findings = list(attractors(bundles))
    present = [finding for finding in findings if finding["hits"]]
    sizes = {}
    for name, documents in bundles.items():
        files = []
        for document in documents:
            words = lexicon(document.text)
            files.append({"path": document.path, "sha256": document.sha256, "tokens_estimate": tokens(document.text),
                          "words": {kind: sum(found.values()) for kind, found in words.items()},
                          "top": {kind: dict(list(found.items())[:5]) for kind, found in words.items() if found}})
        sizes[name] = {"tokens_estimate": sum(file["tokens_estimate"] for file in files), "files": files}
    return {
        **variant.receipt(),
        "summary": {
            "attractors_present": len(present),
            "attractors_known": len(findings),
            "hits": sum(len(finding["hits"]) for finding in present),
            "by_severity": dict(Counter(finding["severity"] for finding in present)),
            "by_kind": dict(Counter(finding["kind"] for finding in present)),
            "tokens_estimate": {name: size["tokens_estimate"] for name, size in sizes.items()},
        },
        "attractors": present,
        "cleared": [finding["id"] for finding in findings if not finding["hits"]],
        "contradictions": list(contradictions(variant)),
        "bundles": sizes,
    }


def show(report):
    summary = report["summary"]
    print(f"{report['variant']} at {report['commit'][:8]}: {summary['attractors_present']} of {summary['attractors_known']} "
          f"attractors present, {summary['hits']} passages, {len(report['contradictions'])} contradictions")
    for name, count in summary["tokens_estimate"].items():
        print(f"  {name}: about {count:,} tokens")
    for finding in report["attractors"]:
        print(f"\n{finding['id']} {finding['severity']} {finding['kind']}: {finding['effect']}")
        for hit in finding["hits"]:
            print(f"  {hit['path']}:{hit['line']}: {hit['quote'][:100]}")
    for finding in report["contradictions"]:
        print(f"\n{finding['id']} {finding['summary']}")
        for hit in finding["evidence"]:
            print(f"  {hit['path']}:{hit['line']}: {hit['quote'][:100]}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--variant", default="baseline", help="a folder in variants/, or a path")
    parser.add_argument("--out", type=Path, help="write the full report here as JSON")
    args = parser.parse_args()
    report = lint(load(args.variant))
    show(report)
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")


if __name__ == "__main__":
    main()
