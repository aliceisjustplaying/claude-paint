# Prompt variants

A variant is a folder with a `manifest.json` that says which words change. Every tier takes `--variant <folder name>` or a path. The prompt files in the repo are never edited: the overrides are applied as they are read, and Tier 1 runs an edited copy of `harness/` from a temporary folder.

`baseline/` changes nothing. Its manifest also lists the files that make up each bundle (`painter`, `critic`, `atelier`, `agy`), which every variant shares.

## Making one

```json
{
  "id": "neutral-curve-example",
  "axis": "subject nouns in the geometry guide",
  "hypothesis": "A shoreline in the outline example pulls free-choice subjects toward landscape.",
  "edits": [
    {
      "path": "notes/easel_guide.md",
      "find": "shore = outline{{0, 500}, {500, 480}, {1000, 550}, open=true}\nland = shore:below()",
      "replace": "edge = outline{{0, 500}, {500, 480}, {1000, 550}, open=true}\nlower = edge:below()"
    }
  ]
}
```

- `edits` replace one passage each. `find` has to occur exactly once, so an edit that `main` has overtaken stops the run instead of silently doing nothing.
- `files` replaces a whole file, for a rewrite: `"files": {"harness/painter/critic_system_prompt.md": "critic.md"}`, with `critic.md` in the variant's folder.
- `id` names the variant in results. Use a new one when the words change, because runs skip what is already recorded under the same `id`.

Change one axis at a time, so a difference in the scores has one explanation. To combine two changes that each helped, make a third variant with both.

## Climbing

1. Lint the variant with Tier 0 to see that the attractor is gone and nothing else moved.
2. For critic prompts, run Tier 1 on `dev`. For painter prompts, run Tier 2 with the same `--n` as the baseline.
3. Score it together with the baseline.
4. Run Tier 1 on `val` once, for the variant you mean to keep, before changing the real prompt files.
