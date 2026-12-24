"""Prompt variants: the repo's own prompt files, read through one variant's overrides.

Nothing here writes to the repo. A variant is a folder in variants/ (see variants/README.md); the
prompt files stay where the studio reads them, and `materialize` puts an edited harness in a
temporary folder when code has to run with the variant's words.
"""
from __future__ import annotations

from dataclasses import dataclass
import ast
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import subprocess

EVALS = Path(__file__).resolve().parents[1]
REPO = EVALS.parents[1]
VARIANTS = EVALS / "variants"
STRIP = runpy.run_path(str(REPO / "scripts/strip_sources"))["strip"]    # as the studio export does to research notes


@dataclass(frozen=True)
class Document:
    path: str
    line: int           # the first line's number in the file
    text: str

    @property
    def sha256(self):
        return hashlib.sha256(self.text.encode()).hexdigest()


class Variant:
    def __init__(self, folder, repo=REPO):
        self.folder, self.repo = Path(folder), Path(repo)
        manifest = json.loads((self.folder / "manifest.json").read_text())
        self.id, self.axis, self.hypothesis = manifest["id"], manifest["axis"], manifest["hypothesis"]
        self.files, self.edits = manifest.get("files", {}), manifest.get("edits", [])
        self.touched = {*self.files, *(edit["path"] for edit in self.edits)}
        self.bundles = json.loads((VARIANTS / "baseline/manifest.json").read_text())["bundles"]
        for path in sorted(self.touched):
            self.read(path)             # a stale override fails here, not halfway through a run

    def read(self, path):
        source = self.folder / self.files[path] if path in self.files else self.repo / path
        text = source.read_text()
        for edit in self.edits:
            if edit["path"] != path:
                continue
            if text.count(edit["find"]) != 1:
                raise ValueError(f"{self.id}: {path} holds {text.count(edit['find'])} copies of {edit['find'][:80]!r}, want 1")
            text = text.replace(edit["find"], edit["replace"])
        return text

    def document(self, entry):
        """A bundle entry: a whole file, or the part of a source file from one phrase to another."""
        if isinstance(entry, str):
            text = self.read(entry)
            return Document(entry, 1, STRIP(text) if entry.startswith("notes/research/") else text)
        text = self.read(entry["path"])
        start = text.index(entry["from"])
        end = text.index(entry["to"], start) + len(entry["to"])
        return Document(entry["path"], text.count("\n", 0, start) + 1, text[start:end])

    def bundle(self, name):
        return [self.document(entry) for entry in self.bundles[name]]

    def receipt(self):
        """What identifies the prompts a run used."""
        commit = subprocess.run(["git", "rev-parse", "HEAD"], cwd=self.repo, capture_output=True, text=True).stdout.strip()
        digest = hashlib.sha256()
        for name in sorted(self.bundles):
            for document in self.bundle(name):
                digest.update(document.sha256.encode())
        return {"variant": self.id, "axis": self.axis, "commit": commit, "prompts_sha256": digest.hexdigest()}

    def materialize(self, folder):
        """A copy of harness/ with this variant's words in it."""
        shutil.copytree(self.repo / "harness", folder, ignore=shutil.ignore_patterns("node_modules", "__pycache__", "test*"))
        for path in self.touched:
            if path.startswith("harness/"):
                (Path(folder) / path.removeprefix("harness/")).write_text(self.read(path))
        return Path(folder)

    def constant(self, name):
        """A string the painter bundle takes from Python source, such as OPENING["every"]."""
        source = next(d.text for d in self.bundle("painter") if d.text.startswith(name))
        return ast.literal_eval(source.split("=", 1)[1].strip())


def load(name):
    folder = VARIANTS / name
    return Variant(folder if folder.is_dir() else Path(name))


def visit_message(harness, studio, visit=1):
    """The critic's opening message from the harness's own visit.ts."""
    script = "const [m, s, n] = process.argv.slice(1); process.stdout.write((await import(m)).visitMessage(s, 'sitting', Number(n)))"
    done = subprocess.run(["node", "--input-type=module", "-e", script, str(Path(harness) / "painter/visit.ts"), str(studio), str(visit)],
                          capture_output=True, text=True)
    if done.returncode:
        raise RuntimeError(f"visit.ts: {done.stderr.strip()[-600:]}")
    return done.stdout


def tokens(text):
    """A model-neutral estimate: four characters to a token."""
    return round(len(text) / 4)


def phrase(pattern):
    """A regex whose spaces also match line wraps."""
    return re.compile(pattern.replace(" ", r"\s+"), re.MULTILINE)
