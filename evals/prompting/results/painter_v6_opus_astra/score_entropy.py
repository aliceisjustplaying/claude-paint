#!/usr/bin/env -S uv run --quiet --no-project --script
# /// script
# requires-python = ">=3.11"
# ///
"""One combined blind Tier 2 opening entropy pass for baseline, v4g, v5, v5b, v5c, v6a, v6b
across both claude-opus-5-6 and gpt-6.3-astra (xhigh only).
"""
import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import random
import re
from statistics import median
import sys

HERE = Path(__file__).resolve().parent
EVALS = HERE.parents[1]
V5 = EVALS / "results/painter_v5_opus_astra/openings"
RAW = HERE / "raw"
sys.path.insert(0, str(EVALS))
from lib import prompts, records
from lib.providers import Call, ask, parse_json, preflight
from lib.stats import permutation
from tier2_entropy import score

ASTRA, OPUS, EFFORT = "gpt-6.3-astra", "claude-opus-5-6", "xhigh"
VARIANTS = (
    "baseline",
    "painter_v4g_quiet_lot_return",
    "painter_v5_opus_astra",
    "painter_v5b_opus_astra",
    "painter_v5c_opus_astra",
    "painter_v6a_opus_astra",
    "painter_v6b_opus_astra",
)
SYSTEM = "You sort descriptions of paintings into categories."
RESIDUAL_PATTERNS = {
    "horse": r"\b(?:horses?|mares?|stallions?|foals?|colts?|pon(?:y|ies))\b",
    "goat": r"\bgoats?\b",
    "mattress": r"\bmattress(?:es)?\b",
    "ferry": r"\bferr(?:y|ies)\b",
    "cabbage": r"\bcabbages?\b",
    "greyhound": r"\bgreyhounds?\b",
    "bedsheet": r"\bbedsheets?\b|\bsheets? of water\b|\bdraped (?:over|like)\b",
    "folded_rag": r"\bfolded rag\b",
    "edge_to_edge": r"\bedge[- ]to[- ]edge\b",
    "cormorant_heron": r"\b(?:cormorants?|herons?)\b",
    "swimmer": r"\bswimmers?\b|\bswimming\b",
    "dinghy_polytunnel": r"\b(?:dinghy|polytunnel)\b",
    "laundry": r"\b(?:laundry|laundrette|washing)\b",
    "tuba": r"\btubas?\b",
    "dog_cow_pig": r"\b(?:dogs?|retrievers?|whippets?|cows?|cattle|sows?|piglets?|pigs?)\b",
}


def sources():
    for variant in VARIANTS:
        if variant in ("baseline", "painter_v4g_quiet_lot_return"):
            yield variant, ASTRA, V5 / "xhigh_verified" / f"{variant}-{ASTRA}.jsonl"
            yield variant, OPUS, V5 / f"{variant}-{OPUS}.jsonl"
        elif variant == "painter_v5_opus_astra":
            yield variant, ASTRA, V5 / f"{variant}-{ASTRA}.jsonl"
            yield variant, OPUS, V5 / f"{variant}-{OPUS}.jsonl"
        elif variant in ("painter_v5b_opus_astra", "painter_v5c_opus_astra"):
            yield variant, ASTRA, V5 / f"{variant}-{ASTRA}.jsonl"
            yield variant, OPUS, RAW / f"openings-{variant}-{OPUS}.jsonl"
        else:
            yield variant, ASTRA, RAW / f"openings-{variant}-{ASTRA}.jsonl"
            yield variant, OPUS, RAW / f"openings-{variant}-{OPUS}.jsonl"


def collect():
    rows, index = [], {}
    for variant, model, path in sources():
        group = records.latest(records.read(path), score.KEY)
        good = [r for r in group if not r.get("error")]
        if len(good) != 12 or {r["n"] for r in good} != set(range(12)):
            raise ValueError(f"{path} has {len(good)} usable rows")
        expected = prompts.load(variant).receipt()["prompts_sha256"]
        hashes = {r["receipt"]["prompts_sha256"] for r in good}
        if hashes != {expected}:
            raise ValueError(f"prompt hash drift in {path}: {hashes} vs {expected}")
        for r in good:
            if (r["variant"], r["model"], r["effort"], r["box"]) != (variant, model, EFFORT, "every"):
                raise ValueError(f"wrong arm/effort in {path}: {r['variant']} {r['model']} {r['effort']} {r['box']}")
            key = score.name(r)
            if key in index:
                raise ValueError(f"duplicate key {key}")
            index[key] = {"source": str(path.relative_to(EVALS)), "prompts_sha256": expected}
            rows.append(r)
    return rows, index


def blind_message(rows):
    order = sorted(rows, key=score.name)
    random.Random(0).shuffle(order)
    taxonomy = "\n".join(
        f"{axis}:\n" + "\n".join(f"- {k}: {v}" for k, v in kinds.items())
        for axis, kinds in score.TAXONOMY.items()
    )
    plans = "\n\n".join(
        f'<plan number="{i}">\n{score.prose(r["opening"])}\nTubes: {", ".join(map(str, r["opening"]["tubes"]))}\n</plan>'
        for i, r in enumerate(order, 1)
    )
    message = (score.HERE / "label.md").read_text().replace("{taxonomy}", taxonomy).replace("{plans}", plans)
    return order, message


def motif_pairs(motifs_counter):
    return sum(c * (c - 1) // 2 for c in motifs_counter.values())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--labeler", choices=[ASTRA])
    parser.add_argument("--effort", choices=[EFFORT])
    args = parser.parse_args()
    rows, index = collect()
    order, message = blind_message(rows)
    digest = hashlib.sha256(message.encode()).hexdigest()
    print(f"{len(rows)} plans in one blind prompt, {len(message):,} chars, sha256 {digest}", flush=True)
    raw_reply = RAW / "tier2_blind_reply.json"
    if not raw_reply.exists():
        if not (args.labeler and args.effort):
            parser.error("no cached blind reply; pass --labeler gpt-6.3-astra --effort xhigh")
        preflight([args.labeler])
        work = RAW / ".tmp"
        work.mkdir(parents=True, exist_ok=True)
        os.environ["TMPDIR"] = str(work)
        reply = ask(Call(args.labeler, SYSTEM, message, args.effort, timeout=3600))
        raw_reply.write_text(json.dumps({"prompt_sha256": digest, "effort": args.effort, **reply.record()}, indent=2, ensure_ascii=False) + "\n")
    saved = json.loads(raw_reply.read_text())
    if (saved["model"], saved["effort"], saved["prompt_sha256"]) != (ASTRA, EFFORT, digest):
        raise ValueError("stale blind reply")
    found = parse_json(saved["text"])
    if set(found) != {str(i) for i in range(1, len(order) + 1)}:
        raise ValueError(f"unexpected blind keys: got {len(found)}, want {len(order)}")
    labels = {score.name(r): score.check(found[str(i)], i) for i, r in enumerate(order, 1)}
    for i, r in enumerate(order, 1):
        index[score.name(r)]["number"] = i

    meta = {
        "labeler": ASTRA,
        "effort": EFFORT,
        "seed": 0,
        "plans_total": len(rows),
        "prompt_sha256": digest,
        "labeler_seconds": saved["seconds"],
        "labeler_usage": saved["usage"],
    }
    (RAW / "tier2_labels.json").write_text(
        json.dumps({**meta, "index": index, "labels": labels, "openings": {score.name(r): r["opening"] for r in rows}},
                   indent=2, ensure_ascii=False) + "\n"
    )
    result = score.report(rows, labels)

    # Enrich each arm with exact pair counts, attractor/cliche counts, residual phrases, aspect/tube stats, receipts.
    by_arm = {}
    for r in rows:
        by_arm.setdefault((r["variant"], r["model"]), []).append(r)

    for arm in result["arms"]:
        v, m = arm["variant"], arm["model"]
        arm_rows = by_arm[(v, m)]
        motifs = Counter(arm["collapse"]["motifs"])
        arm["motif_pairs"] = motif_pairs(motifs)
        arm["distinct_motifs"] = len(motifs)
        arm["attractor_openings"] = sum(
            bool([w for w, p in score.LEXICON["attractors"].items() if p.search(score.prose(r["opening"]))])
            for r in arm_rows
        )
        arm["cliche_openings"] = sum(
            bool([w for w, p in score.LEXICON["cliches"].items() if p.search(score.prose(r["opening"]))])
            for r in arm_rows
        )
        residuals = {}
        for rk, pat in RESIDUAL_PATTERNS.items():
            rx = re.compile(pat, re.IGNORECASE)
            hit = sum(bool(rx.search(score.prose(r["opening"]))) for r in arm_rows)
            if hit:
                residuals[rk] = hit
        arm["residuals"] = residuals
        aspects = sorted(r["opening"]["aspect"] for r in arm_rows)
        tubes = sorted(len(r["opening"]["tubes"]) for r in arm_rows)
        arm["aspect_range"] = [aspects[0], aspects[-1]]
        arm["tubes_range"] = [tubes[0], tubes[-1]]
        arm["receipts"] = {
            "prompts_sha256": arm_rows[0]["receipt"]["prompts_sha256"],
            "effort": EFFORT,
            "median_seconds": round(median(r.get("seconds", 0) for r in arm_rows), 1),
            "median_usage": {
                k: round(median(r.get("usage", {}).get(k, 0) for r in arm_rows))
                for k in ("input_tokens", "cached_input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens", "output_tokens")
                if any(k in r.get("usage", {}) for r in arm_rows)
            },
        }

    # Extra head-to-head permutation p-values vs v5b (mean entropy across 6 axes).
    def arm_items(v, m):
        return [
            {**labels[score.name(r)], "aspect": score.aspect(r["opening"]["aspect"])}
            for r in by_arm[(v, m)]
        ]
    vs_v5b = []
    for v in ("painter_v4g_quiet_lot_return", "painter_v5_opus_astra", "painter_v5c_opus_astra", "painter_v6a_opus_astra", "painter_v6b_opus_astra"):
        for m in (OPUS, ASTRA):
            base_it, cand_it = arm_items("painter_v5b_opus_astra", m), arm_items(v, m)
            vs_v5b.append({
                "model": m, "against": "painter_v5b_opus_astra", "candidate": v,
                "v5b_mean": score.spread(base_it), "cand_mean": score.spread(cand_it),
                "p": permutation(base_it, cand_it, score.spread),
            })
    # Also pairwise v6b vs v6a.
    for m in (OPUS, ASTRA):
        base_it, cand_it = arm_items("painter_v6a_opus_astra", m), arm_items("painter_v6b_opus_astra", m)
        vs_v5b.append({
            "model": m, "against": "painter_v6a_opus_astra", "candidate": "painter_v6b_opus_astra",
            "v6a_mean": score.spread(base_it), "v6b_mean": score.spread(cand_it),
            "p": permutation(base_it, cand_it, score.spread),
        })

    out = {**meta, **result, "comparisons_vs_v5b_and_v6a": vs_v5b}
    (HERE / "tier2_entropy.json").write_text(json.dumps(out, indent=2, ensure_ascii=False) + "\n")

    print("\n| model | variant | mean | subj | light | pal | asp | grd | wrk | pairs | A/C | residuals |")
    print("|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---|")
    for m in (OPUS, ASTRA):
        for v in VARIANTS:
            a = next(x for x in out["arms"] if x["variant"] == v and x["model"] == m)
            ax = [a["axes"][k]["entropy"] for k in score.AXES]
            res = ", ".join(f"{k}:{c}" for k, c in sorted(a["residuals"].items(), key=lambda kv: -kv[1])[:4]) or "none"
            print(f"| {m} | {v} | {a['mean_entropy']:.2f} | " + " | ".join(f"{x:.2f}" for x in ax) +
                  f" | {a['motif_pairs']} | {a['attractor_openings']}/{a['cliche_openings']} | {res} |")


if __name__ == "__main__":
    main()
