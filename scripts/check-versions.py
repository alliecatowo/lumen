#!/usr/bin/env python3
"""Semantic versioning checks for the workspace (CI job `semver`).

Always: the workspace version is SemVer, the pins between the crates and
rust/lumen-wasm agree with it, and it is not older than the newest v* tag.
--api: when the version is newer than that tag, run cargo-semver-checks so the
bump is large enough for the library API changes since the release.
--tag NAME: require NAME to be v<workspace version> (release.yml).
"""

import argparse
import pathlib
import re
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIBRARIES = ["lumen-compiler", "lumen-runtime"]
SEMVER = re.compile(
    r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-((?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*))?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
)


def load(path):
    with open(ROOT / path, "rb") as handle:
        return tomllib.load(handle)


def precedence(version):
    """Sort key following SemVer 2.0.0 precedence; None if not SemVer."""
    match = SEMVER.fullmatch(version)
    if not match:
        return None
    pre = match.group(4)
    identifiers = tuple(
        (0, int(part), "") if part.isdigit() else (1, 0, part)
        for part in (pre.split(".") if pre else [])
    )
    core = tuple(int(match.group(i)) for i in (1, 2, 3))
    return (core, pre is None, identifiers)


def consistency_errors(version):
    errors = []
    wasm = load("rust/lumen-wasm/Cargo.toml")["package"]["version"]
    if wasm != version:
        errors.append(f"rust/lumen-wasm is {wasm}, workspace is {version}")
    for manifest in sorted(ROOT.glob("rust/*/Cargo.toml")):
        data = load(manifest.relative_to(ROOT))
        for table in ("dependencies", "build-dependencies", "dev-dependencies"):
            for name, spec in data.get(table, {}).items():
                if not (name.startswith("lumen-") and isinstance(spec, dict)):
                    continue
                pin = spec.get("version")
                if pin is not None and pin != version:
                    errors.append(
                        f"{manifest.relative_to(ROOT)}: {name} pinned to {pin}, expected {version}"
                    )
    return errors


def latest_tag():
    tags = subprocess.run(
        ["git", "tag", "--list", "v[0-9]*"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout.split()
    valid = [tag for tag in tags if precedence(tag[1:])]
    return max(valid, key=lambda tag: precedence(tag[1:]), default=None)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--api", action="store_true")
    parser.add_argument("--tag")
    args = parser.parse_args()

    version = load("Cargo.toml")["workspace"]["package"]["version"]
    if precedence(version) is None:
        sys.exit(f"error: workspace version {version!r} is not SemVer")
    errors = consistency_errors(version)
    if args.tag and args.tag != f"v{version}":
        errors.append(f"tag {args.tag} does not match workspace version {version}")

    previous = None if args.tag else latest_tag()
    if previous and precedence(version) < precedence(previous[1:]):
        errors.append(f"workspace version {version} is older than released {previous}")

    if errors:
        sys.exit("\n".join(f"error: {e}" for e in errors))
    print(f"version {version} is consistent (last release: {previous or 'not checked'})")

    if args.api and previous and precedence(version) > precedence(previous[1:]):
        command = ["cargo", "semver-checks", "--baseline-rev", previous]
        for crate in LIBRARIES:
            command += ["--package", crate]
        sys.exit(subprocess.run(command, cwd=ROOT).returncode)


if __name__ == "__main__":
    main()
