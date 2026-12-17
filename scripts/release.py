#!/usr/bin/env python3
"""Release helpers for W2C, used by the GitHub Actions workflows and handy locally.

    python3 scripts/release.py version
    python3 scripts/release.py check-version [--tag v0.2.0]
    python3 scripts/release.py bump 0.2.0
    python3 scripts/release.py notes v0.2.0
    python3 scripts/release.py package --version 0.2.0 --label x86_64-linux-static --binary PATH
    python3 scripts/release.py checksums dist

Standard library only, Python 3.8+.
"""

from __future__ import annotations

import argparse
import hashlib
import re
import sys
import tarfile
import zipfile
from pathlib import Path
from typing import Dict, Optional

ROOT = Path(__file__).resolve().parent.parent

# Every place that stores the version number: (file, pattern whose first group is the version).
VERSION_SOURCES = (
    ("bridge/Cargo.toml", re.compile(r'^version\s*=\s*"([^"]+)"', re.MULTILINE)),
    ("bridge/Cargo.lock", re.compile(r'name = "w2c"\r?\nversion = "([^"]+)"')),
    ("web/w2c.js", re.compile(r'var VERSION = "([^"]+)"')),
    ("drivers/python/w2c.py", re.compile(r'^__version__ = "([^"]+)"', re.MULTILINE)),
    ("drivers/python/pyproject.toml", re.compile(r'^version\s*=\s*"([^"]+)"', re.MULTILINE)),
    ("drivers/rust/Cargo.toml", re.compile(r'^version\s*=\s*"([^"]+)"', re.MULTILINE)),
)
SEMVER = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")
PACKAGE_EXTRAS = ("LICENSE", "README.md", "CHANGELOG.md")


class ReleaseError(Exception):
    """Something is wrong with the release; the message says what."""


def read_versions(root: Path = ROOT) -> Dict[str, str]:
    versions = {}
    for rel, pattern in VERSION_SOURCES:
        match = pattern.search((root / rel).read_text(encoding="utf-8"))
        if not match:
            raise ReleaseError(f"could not find the version in {rel}")
        versions[rel] = match.group(1)
    return versions


def current_version(root: Path = ROOT) -> str:
    return read_versions(root)["bridge/Cargo.toml"]


def check_versions(tag: Optional[str] = None, root: Path = ROOT) -> str:
    """Returns the version if every file agrees (and matches `tag`, if given)."""
    versions = read_versions(root)
    expected = (tag[1:] if tag.startswith("v") else tag) if tag else versions["bridge/Cargo.toml"]

    for rel, found in versions.items():
        print(f"{'ok ' if found == expected else 'BAD'} {rel}: {found}")
    if any(found != expected for found in versions.values()):
        raise ReleaseError(
            f"version mismatch (expected {expected}); run: python3 scripts/release.py bump {expected}"
        )
    return expected


def bump(version: str, root: Path = ROOT) -> None:
    """Writes `version` to every file that stores it."""
    if not SEMVER.match(version):
        raise ReleaseError(f"{version!r} is not a valid version (expected something like 0.2.0)")

    for rel, pattern in VERSION_SOURCES:
        path = root / rel
        text = path.read_bytes().decode("utf-8")
        match = pattern.search(text)
        if not match:
            raise ReleaseError(f"could not find the version in {rel}")
        start, end = match.span(1)
        path.write_bytes((text[:start] + version + text[end:]).encode("utf-8"))


def changelog_section(text: str, tag: str) -> str:
    """Returns the body of the `## <tag>` section of a changelog."""
    version = tag[1:] if tag.startswith("v") else tag
    heading = re.compile(r"^##\s+v?" + re.escape(version) + r"(?:\s.*)?$")

    lines = text.splitlines()
    start = next((i for i, line in enumerate(lines) if heading.match(line)), None)
    if start is None:
        raise ReleaseError(f"CHANGELOG.md has no section for {tag} (expected a '## {tag}' heading)")

    end = next((i for i in range(start + 1, len(lines)) if lines[i].startswith("## ")), len(lines))
    # The changelog wraps each list in a code fence; drop the fences so the
    # bullets render as a normal list in the GitHub release notes.
    body_lines = [line for line in lines[start + 1 : end] if not line.strip().startswith("```")]
    body = "\n".join(body_lines).strip()
    if not body:
        raise ReleaseError(f"the CHANGELOG.md section for {tag} is empty")
    return body + "\n"


def package(version: str, label: str, binary: Path, out_dir: Path, root: Path = ROOT) -> Path:
    """Archives the binary with the license and docs; returns the archive path."""
    if not binary.is_file():
        raise ReleaseError(f"binary not found: {binary}")

    name = f"w2c-v{version}-{label}"
    is_windows = binary.suffix.lower() == ".exe"
    entries = [(binary, f"{name}/{'w2c.exe' if is_windows else 'w2c'}", 0o755)]
    for extra in PACKAGE_EXTRAS:
        if not (root / extra).is_file():
            raise ReleaseError(f"missing file: {extra}")
        entries.append((root / extra, f"{name}/{extra}", 0o644))

    out_dir.mkdir(parents=True, exist_ok=True)
    if is_windows:
        archive = out_dir / f"{name}.zip"
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as zf:
            for src, arcname, _ in entries:
                zf.write(src, arcname)
    else:
        archive = out_dir / f"{name}.tar.gz"
        with tarfile.open(archive, "w:gz") as tf:
            for src, arcname, mode in entries:
                info = tf.gettarinfo(str(src), arcname)
                info.uid = info.gid = 0
                info.uname = info.gname = ""
                info.mode = mode
                with src.open("rb") as handle:
                    tf.addfile(info, handle)
    return archive


def checksums(directory: Path) -> str:
    """`sha256sum`-compatible listing of every file in `directory`."""
    lines = []
    for path in sorted(directory.iterdir()):
        if path.is_file() and path.name != "SHA256SUMS":
            lines.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}")
    if not lines:
        raise ReleaseError(f"no files to checksum in {directory}")
    return "\n".join(lines) + "\n"


def main(argv: Optional[list] = None) -> int:
    parser = argparse.ArgumentParser(description="W2C release helpers.")
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("version", help="print the current version")

    p = sub.add_parser("check-version", help="fail unless every file has the same version")
    p.add_argument("--tag", help="also require this git tag (for example v0.2.0)")

    p = sub.add_parser("bump", help="set the version in every file")
    p.add_argument("version")

    p = sub.add_parser("notes", help="print the CHANGELOG.md section for a tag")
    p.add_argument("tag")

    p = sub.add_parser("package", help="archive a binary for a release")
    p.add_argument("--version", required=True)
    p.add_argument("--label", required=True, help="for example x86_64-linux-static")
    p.add_argument("--binary", required=True, type=Path)
    p.add_argument("--out", default=Path("dist"), type=Path)

    p = sub.add_parser("checksums", help="print SHA256SUMS for a directory")
    p.add_argument("directory", type=Path)

    args = parser.parse_args(argv)
    try:
        if args.command == "version":
            print(current_version())
        elif args.command == "check-version":
            print(f"All versions are {check_versions(args.tag)}.")
        elif args.command == "bump":
            bump(args.version)
            print(f"Version set to {args.version} in {len(VERSION_SOURCES)} files.")
        elif args.command == "notes":
            sys.stdout.write(changelog_section((ROOT / "CHANGELOG.md").read_text(encoding="utf-8"), args.tag))
        elif args.command == "package":
            print(package(args.version, args.label, args.binary, args.out))
        elif args.command == "checksums":
            sys.stdout.write(checksums(args.directory))
    except ReleaseError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
