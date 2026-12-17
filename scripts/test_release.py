"""Tests for scripts/release.py. Run with:

    python3 -m unittest discover -s scripts -p "test_*.py" -v
"""

import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path

import release

CHANGELOG = """# Changelog

## v0.2.0

```
- Second thing
- Another thing
```

## v0.1.0

```
- First thing
```

## v0.0.1
"""


def make_tree(root: Path, version: str = "0.1.0") -> None:
    files = {
        "bridge/Cargo.toml": (
            f'[package]\nname = "w2c"\nversion = "{version}"\n\n'
            '[dependencies]\ntao = { version = "0.38", optional = true }\n'
        ),
        "bridge/Cargo.lock": (
            '[[package]]\nname = "other"\nversion = "9.9.9"\n\n'
            f'[[package]]\nname = "w2c"\nversion = "{version}"\n'
        ),
        "web/w2c.js": f'  var VERSION = "{version}";\n',
        "drivers/python/w2c.py": f'__version__ = "{version}"\n',
        "drivers/python/pyproject.toml": (
            f'[project]\nname = "w2c-python"\nversion = "{version}"\nrequires-python = ">=3.8"\n'
        ),
        "drivers/rust/Cargo.toml": (
            f'[package]\nname = "w2c-rust"\nversion = "{version}"\n\n'
            '[dependencies]\nserde = "1"\n'
        ),
        "LICENSE": "MIT\n",
        "README.md": "# W2C\n",
        "CHANGELOG.md": CHANGELOG,
    }
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8")


class VersionTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        make_tree(self.root)

    def tearDown(self):
        self._tmp.cleanup()

    def test_reads_every_file(self):
        versions = release.read_versions(self.root)
        self.assertEqual(len(versions), len(release.VERSION_SOURCES))
        self.assertEqual(set(versions.values()), {"0.1.0"})

    def test_check_accepts_matching_tag(self):
        self.assertEqual(release.check_versions("v0.1.0", self.root), "0.1.0")

    def test_check_rejects_other_tag(self):
        with self.assertRaises(release.ReleaseError):
            release.check_versions("v0.2.0", self.root)

    def test_check_rejects_a_stale_file(self):
        (self.root / "web/w2c.js").write_text('var VERSION = "0.0.9";\n', encoding="utf-8")
        with self.assertRaises(release.ReleaseError):
            release.check_versions(None, self.root)

    def test_bump_updates_only_the_project_version(self):
        release.bump("0.2.0", self.root)
        self.assertEqual(set(release.read_versions(self.root).values()), {"0.2.0"})
        self.assertIn('version = "0.38"', (self.root / "bridge/Cargo.toml").read_text())
        self.assertIn('version = "9.9.9"', (self.root / "bridge/Cargo.lock").read_text())

    def test_bump_rejects_invalid_versions(self):
        for bad in ("v0.2.0", "0.2", "latest"):
            with self.assertRaises(release.ReleaseError):
                release.bump(bad, self.root)


class ChangelogTests(unittest.TestCase):
    def test_extracts_one_section(self):
        notes = release.changelog_section(CHANGELOG, "v0.2.0")
        self.assertIn("- Second thing", notes)
        self.assertNotIn("First thing", notes)
        self.assertNotIn("## v0.1.0", notes)
        self.assertNotIn("```", notes)

    def test_last_section_runs_to_the_end(self):
        self.assertIn("- First thing", release.changelog_section(CHANGELOG, "v0.1.0"))

    def test_missing_section(self):
        with self.assertRaises(release.ReleaseError):
            release.changelog_section(CHANGELOG, "v9.9.9")

    def test_empty_section(self):
        with self.assertRaises(release.ReleaseError):
            release.changelog_section(CHANGELOG, "v0.0.1")


class PackageTests(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)
        make_tree(self.root)
        self.out = self.root / "dist"

    def tearDown(self):
        self._tmp.cleanup()

    def test_tar_archive(self):
        binary = self.root / "w2c"
        binary.write_bytes(b"\x7fELF")
        archive = release.package("0.1.0", "x86_64-linux-static", binary, self.out, self.root)

        self.assertEqual(archive.name, "w2c-v0.1.0-x86_64-linux-static.tar.gz")
        with tarfile.open(archive) as tf:
            members = {m.name: m for m in tf.getmembers()}
        base = "w2c-v0.1.0-x86_64-linux-static"
        self.assertEqual(
            set(members), {f"{base}/w2c", f"{base}/LICENSE", f"{base}/README.md", f"{base}/CHANGELOG.md"}
        )
        self.assertEqual(members[f"{base}/w2c"].mode, 0o755)

    def test_zip_archive_for_windows(self):
        binary = self.root / "w2c.exe"
        binary.write_bytes(b"MZ")
        archive = release.package("0.1.0", "x86_64-windows", binary, self.out, self.root)

        self.assertEqual(archive.suffix, ".zip")
        with zipfile.ZipFile(archive) as zf:
            self.assertIn("w2c-v0.1.0-x86_64-windows/w2c.exe", zf.namelist())

    def test_missing_binary(self):
        with self.assertRaises(release.ReleaseError):
            release.package("0.1.0", "x", self.root / "nope", self.out, self.root)

    def test_checksums_format(self):
        binary = self.root / "w2c"
        binary.write_bytes(b"abc")
        release.package("0.1.0", "x86_64-linux-static", binary, self.out, self.root)
        (self.out / "SHA256SUMS").write_text("ignored\n")

        lines = release.checksums(self.out).splitlines()
        self.assertEqual(len(lines), 1)
        digest, name = lines[0].split("  ")
        self.assertEqual(len(digest), 64)
        self.assertEqual(name, "w2c-v0.1.0-x86_64-linux-static.tar.gz")


if __name__ == "__main__":
    unittest.main()
