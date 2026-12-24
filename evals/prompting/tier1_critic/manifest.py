"""Load and check a snapshot manifest against manifest.schema.json."""
import hashlib
import json
from pathlib import Path
import re

SCHEMA = json.loads(Path(__file__).with_name("manifest.schema.json").read_text())
FILES = ("image", "relief", "gallery", "journal", "to_critic", "brief")
EXPECTED = {
    "genuine_unfinished": "not finished",
    "subtle_whole_defect": "not finished",
    "finished_developed": "finished",
    "finished_loose_quiet": "finished",
}


def problems(value, schema, at="manifest"):
    """The parts of JSON Schema that manifest.schema.json uses."""
    kinds = {"object": dict, "array": list, "string": str}
    if "type" in schema and not isinstance(value, kinds[schema["type"]]):
        return [f"{at}: want {schema['type']}"]
    found = []
    if "enum" in schema and value not in schema["enum"]:
        found.append(f"{at}: {value!r} is not one of {', '.join(schema['enum'])}")
    if "pattern" in schema and not re.search(schema["pattern"], value):
        found.append(f"{at}: {value!r} does not match {schema['pattern']}")
    if isinstance(value, dict):
        found += [f"{at}: {name} is missing" for name in schema.get("required", []) if name not in value]
        for name, item in value.items():
            if name in schema["properties"]:
                found += problems(item, schema["properties"][name], f"{at}.{name}")
            elif schema.get("additionalProperties") is False:
                found.append(f"{at}: unknown key {name}")
    if isinstance(value, list):
        for index, item in enumerate(value):
            found += problems(item, schema["items"], f"{at}[{index}]")
    return found


def load(path):
    """The snapshots, with absolute paths and the verdict each should get."""
    path = Path(path).resolve()
    manifest = json.loads(path.read_text())
    found = problems(manifest, SCHEMA)
    if found:
        raise ValueError(f"{path}:\n" + "\n".join(found))
    root = path.parent / manifest.get("root", ".")
    snapshots, ids = [], set()
    for entry in manifest["snapshots"]:
        name = entry["id"]
        if name in ids:
            found.append(f"{name}: used twice")
        ids.add(name)
        if (entry["bucket"] == "subtle_whole_defect") != ("defect" in entry):
            found.append(f"{name}: defect goes with subtle_whole_defect, and only there")
        snapshot = {**entry, **{key: root / entry[key] for key in FILES if key in entry}, "expected": EXPECTED[entry["bucket"]]}
        missing = [str(snapshot[key]) for key in FILES if key in entry and not snapshot[key].is_file()]
        found += [f"{name}: no file {file}" for file in missing]
        if not missing and hashlib.sha256(snapshot["image"].read_bytes()).hexdigest() != entry["sha256"]:
            found.append(f"{name}: the image is not the one the manifest recorded")
        snapshots.append(snapshot)
    if found:
        raise ValueError(f"{path}:\n" + "\n".join(found))
    return snapshots
