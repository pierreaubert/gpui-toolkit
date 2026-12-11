#!/usr/bin/env python3
"""Synchronize the Rust workspace and Python package versions.

Cargo.toml is the canonical version source.  The other version declarations
are deliberately kept in sync because the Python wheel is built from the
workspace root while the runtime crate also has package metadata.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
VERSION_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$"
)

WORKSPACE_VERSION = re.compile(
    r"(?ms)(^\[workspace\.package\].*?^version\s*=\s*\")([^\"]+)(\")"
)
WORKSPACE_MEMBERS = re.compile(r"(?ms)^\[workspace\]\s*\nmembers\s*=\s*\[(.*?)\]")
PACKAGE_NAME = re.compile(r'(?ms)^\[package\](?:(?!^\[).)*?^name\s*=\s*"([^"]+)"')
PACKAGE_VERSION = re.compile(
    r'(?ms)(^\[package\](?:(?!^\[).)*?^version\s*=\s*")([^"]+)(")'
)
PACKAGE_VERSION_INHERITED = re.compile(
    r"(?ms)^\[package\](?:(?!^\[).)*?^version\.workspace\s*=\s*true"
)
PROJECT_VERSION = re.compile(
    r'(?ms)(^\[project\](?:(?!^\[).)*?^version\s*=\s*")([^"]+)(")'
)
PYTHON_VERSION = re.compile(r'(?m)^(__version__\s*=\s*")([^"]+)(")')
METADATA_VERSION = re.compile(r"(?m)^(Version:\s*)([^\r\n]+)(\r?$)")
DEFAULT_LOCKFILE_PACKAGES = ("gpui-python-runtime", "gpui-toolkit")


def workspace_member_manifests() -> list[Path]:
    """Return every workspace member Cargo.toml declared in the root manifest."""
    root_manifest = FILES[0]
    match = WORKSPACE_MEMBERS.search(root_manifest.read_text(encoding="utf-8"))
    if match is None:
        return []
    return [
        root_manifest.parent / relative / "Cargo.toml"
        for relative in re.findall(r'"([^"]+)"', match.group(1))
    ]


def lockfile_package_names() -> tuple[str, ...]:
    """Return all workspace package names that should stay synchronized in Cargo.lock."""
    names = set(DEFAULT_LOCKFILE_PACKAGES)
    for manifest in workspace_member_manifests():
        found = PACKAGE_NAME.search(manifest.read_text(encoding="utf-8"))
        if found is not None:
            names.add(found.group(1))
    return tuple(sorted(names))


def lockfile_version_pattern() -> re.Pattern[str]:
    names_alt = "|".join(re.escape(name) for name in lockfile_package_names())
    return re.compile(
        rf'(?ms)(^\[\[package\]\]\nname = "(?:{names_alt})"\nversion = ")([^"]+)(")(?!\nsource = )'
    )


FILES = (
    ROOT / "Cargo.toml",
    ROOT / "pyproject.toml",
    ROOT / "crates/gpui-python-runtime/pyproject.toml",
    ROOT / "crates/gpui-python-runtime/python/gpui_toolkit/__init__.py",
)
GENERATED_METADATA = (
    ROOT / "crates/gpui-python-runtime/python/gpui_toolkit.egg-info/PKG-INFO"
)


def version_files() -> tuple[tuple[Path, re.Pattern[str]], ...]:
    """Return all version declarations, including generated metadata if present."""
    entries = (
        (FILES[0], WORKSPACE_VERSION),
        (FILES[1], PROJECT_VERSION),
        (FILES[2], PROJECT_VERSION),
        (FILES[3], PYTHON_VERSION),
    )
    lockfile = FILES[0].parent / "Cargo.lock"
    if lockfile.is_file():
        entries += ((lockfile, lockfile_version_pattern()),)
    if GENERATED_METADATA.is_file():
        entries += ((GENERATED_METADATA, METADATA_VERSION),)
    return entries


def _replace_version(path: Path, pattern: re.Pattern[str], version: str) -> str:
    text = path.read_text(encoding="utf-8")
    updated, count = pattern.subn(rf"\g<1>{version}\g<3>", text)
    if count == 0:
        raise ValueError(f"could not find a version declaration in {path}")
    return updated


def _read_version(path: Path, pattern: re.Pattern[str]) -> str:
    matches = pattern.findall(path.read_text(encoding="utf-8"))
    if not matches:
        raise ValueError(f"could not find version declaration in {path}")
    versions = {match[1] for match in matches}
    if len(versions) != 1:
        raise ValueError(f"multiple version declarations disagree in {path}: {sorted(versions)}")
    return versions.pop()


def versions() -> dict[Path, str]:
    return {path: _read_version(path, pattern) for path, pattern in version_files()}


def member_versions(workspace_version: str) -> dict[Path, str]:
    """Return every workspace member's package version.

    All workspace crates are versioned in lockstep with `[workspace.package]`
    and the Python distribution manifests. Members inheriting
    `version.workspace = true` resolve to `workspace_version`.
    """
    members: dict[Path, str] = {}
    for manifest in workspace_member_manifests():
        text = manifest.read_text(encoding="utf-8")
        if PACKAGE_VERSION_INHERITED.search(text):
            members[manifest] = workspace_version
            continue
        found = PACKAGE_VERSION.search(text)
        if found is None:
            raise ValueError(f"could not find package version in {manifest}")
        members[manifest] = found.group(2)
    return members


def validate_version(version: str) -> None:
    if VERSION_RE.fullmatch(version) is None:
        raise ValueError(f"invalid semantic version: {version!r}")


def check(expected: str | None = None, tag: str | None = None) -> str:
    current = versions()
    unique = set(current.values())
    if len(unique) != 1:
        details = ", ".join(f"{path.relative_to(ROOT)}={value}" for path, value in current.items())
        raise ValueError(f"version mismatch: {details}")

    version = next(iter(unique))
    validate_version(version)
    offenders = {
        path: value
        for path, value in member_versions(version).items()
        if value != version
    }
    if offenders:
        details = ", ".join(
            f"{path.relative_to(ROOT)}={value}" for path, value in offenders.items()
        )
        raise ValueError(
            f"member versions out of lockstep with {version}: {details}"
        )
    if expected is not None and version != expected:
        raise ValueError(f"expected version {expected}, found {version}")
    if tag is not None and tag.removeprefix("v") != version:
        raise ValueError(f"tag {tag!r} does not match version {version}")
    return version


def synchronize(version: str) -> None:
    validate_version(version)
    for manifest in workspace_member_manifests():
        text = manifest.read_text(encoding="utf-8")
        if PACKAGE_VERSION_INHERITED.search(text):
            continue
        manifest.write_text(
            _replace_version(manifest, PACKAGE_VERSION, version),
            encoding="utf-8",
        )
    for path, pattern in version_files():
        path.write_text(_replace_version(path, pattern, version), encoding="utf-8")
    check(expected=version)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("version", nargs="?", help="version to write to all package manifests")
    parser.add_argument("--check", action="store_true", help="verify all manifests are synchronized")
    parser.add_argument("--tag", help="also verify a release tag such as v0.10.15")
    args = parser.parse_args()

    if args.check and args.version is not None:
        parser.error("VERSION cannot be combined with --check")
    if not args.check and args.version is None:
        parser.error("provide VERSION or use --check")
    if args.tag is not None and not args.check:
        parser.error("--tag can only be used with --check")

    try:
        if args.check:
            version = check(tag=args.tag)
            print(f"versions synchronized at {version}")
        else:
            synchronize(args.version)
            print(f"synchronized versions at {args.version}")
    except (OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
