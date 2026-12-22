"""Regression check for the Hopper note's exported painter copy.

    python3 scripts/tests/test_strip_sources.py
"""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


REPO = Path(__file__).resolve().parents[2]


class HopperPainterCopy(unittest.TestCase):
    def test_all_source_keys_are_removed(self):
        source = REPO / "notes/research/hopper_materials.md"
        original = source.read_text(encoding="utf-8")
        with tempfile.TemporaryDirectory(prefix="strip-sources-") as directory:
            copy = Path(directory) / "hopper.md"
            copy.write_text(original, encoding="utf-8")
            result = subprocess.run(
                [sys.executable, str(REPO / "scripts/strip_sources"), str(copy)],
                capture_output=True, text=True,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            painter = copy.read_text(encoding="utf-8")
        self.assertNotRegex(painter, r"\[[A-Z0-9][^\[\]]*\]")
        self.assertNotRegex(painter, r"https?://|www\.")
        self.assertNotIn("## Sources", painter)
        self.assertNotIn("<!--", painter)
        self.assertNotIn("91.9 × 127.2 cm", painter)
        self.assertIn("## Night and artificial light", painter)
        self.assertIn("almost painting white on white", " ".join(painter.split()))
        self.assertEqual(source.read_text(encoding="utf-8"), original)

    def test_exported_artist_notes_have_no_dangling_source_refs_or_broken_citations(self):
        import runpy
        strip = runpy.run_path(str(REPO / "scripts/strip_sources"))["strip"]
        notes = [
            "alma_tadema_materials.md",
            "cezanne_materials.md",
            "every_materials.md",
            "friedrich_materials.md",
            "giverny_materials.md",
            "hopper_materials.md",
            "impressionist_materials.md",
            "inness_materials.md",
            "keegan_materials.md",
            "keegan_paintings.md",
            "keegan_process.md",
            "oil_paint_physics.md",
            "sargent_materials.md",
            "seurat_materials.md",
            "trees.md",
            "wet_on_wet.md",
        ]
        for name in notes:
            path = REPO / "notes/research" / name
            if not path.is_file():
                continue
            with self.subTest(note=name):
                stripped = strip(path.read_text(encoding="utf-8"))
                self.assertNotIn("## Sources", stripped)
                self.assertNotRegex(stripped, r"(?i)source keys?|sources section|sources are listed")
                self.assertNotRegex(stripped, r"(?i)\b(?:this |the )?repository\b|\b(?:in |the )Drive\b")
                self.assertNotRegex(stripped, r"\b(?:In|as discussed in),\s")
                self.assertNotRegex(stripped, r"\bfrom and:")
                self.assertNotRegex(stripped, r"\.\s+(?:is|also)\s+")


if __name__ == "__main__":
    unittest.main()
