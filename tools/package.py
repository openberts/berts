#!/usr/bin/env python3
"""Packs built programs into an archive to download, with all they need to run.

The archive holds one folder: the programs, this project's data, what tells
people how to play, and the licences of everything built into the programs.
"""

import argparse
import json
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GAMES = ["aa", "k2"]
PROGRAMS = [*GAMES, "tgserver", "tgeditor"]
LICENCE_WORDS = ("license", "licence", "copying", "notice", "copyright")
FONT_LICENCES = ("ofl", "ufl")


def version() -> str:
    """The version the games give themselves, which has to be the same."""
    versions = {
        tomllib.loads((ROOT / "crates" / game / "Cargo.toml").read_text("utf-8"))["package"]["version"]
        for game in GAMES
    }
    if len(versions) != 1:
        sys.exit(f"the games' versions differ: {', '.join(sorted(versions))}")
    return versions.pop()


def dependencies(target: str) -> list[dict]:
    """The packages by others that are built into the programs."""
    run = subprocess.run(
        ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", target],
        cwd=ROOT, check=True, stdout=subprocess.PIPE,
    )
    metadata = json.loads(run.stdout)
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    members = set(metadata["workspace_members"])
    waiting = [id for id in members if packages[id]["name"] in PROGRAMS]
    seen = set(waiting)
    while waiting:
        for dep in nodes[waiting.pop()]["deps"]:
            # A kind of null is a normal dependency, not one for tests or builds.
            normal = any(kind["kind"] is None for kind in dep["dep_kinds"])
            if normal and dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                waiting.append(dep["pkg"])
    return sorted((packages[id] for id in seen - members), key=lambda p: (p["name"], p["version"]))


def is_licence(file: Path) -> bool:
    """Whether a package's file is a licence, its own or of something in it."""
    name = file.name.lower()
    if not file.is_file() or file.suffix in (".rs", ".py"):
        return False
    # Some fonts' licences go by the font's own name.
    font = file.suffix == ".txt" and file.with_suffix(".ttf").exists()
    return font or name.startswith(FONT_LICENCES) or any(word in name for word in LICENCE_WORDS)


def licences(packages: list[dict]) -> str:
    """Every package's licence, each text given once after those it's for."""
    lines = [
        "These programs are built with the packages below, each under its own licence.",
        "A package that came without its licence's text has it at the address given.",
        "",
        "Rust's standard library: MIT OR Apache-2.0 (https://github.com/rust-lang/rust)",
    ]
    texts: dict[str, list[str]] = {}
    for package in packages:
        name = f"{package['name']} {package['version']}"
        source = package["repository"] or f"https://crates.io/crates/{package['name']}"
        lines.append(f"{name}: {package['license'] or 'see its text below'} ({source})")
        for file in sorted(Path(package["manifest_path"]).parent.rglob("*")):
            if is_licence(file):
                text = file.read_text("utf-8", errors="replace").strip()
                named = texts.setdefault(text, [])
                if name not in named:
                    named.append(name)
    for text, names in texts.items():
        lines += ["", "=" * 78, ", ".join(names), "=" * 78, "", text]
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--version", action="store_true", help="print the games' version and exit")
    parser.add_argument("--programs", type=Path, help="folder the built programs are in")
    parser.add_argument("--platform", help="what to call the platform in the archive's name")
    parser.add_argument("--target", help="Rust target they were built for")
    parser.add_argument("--out", type=Path, default=ROOT / "target" / "package", help="folder to put the archive in")
    args = parser.parse_args()
    if args.version:
        print(version())
        return
    if not (args.programs and args.platform and args.target):
        parser.error("--programs, --platform and --target are needed")

    windows = "windows" in args.target
    repository = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["repository"]
    name = f"{repository.rsplit('/', 1)[-1]}-{version()}-{args.platform}"
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp) / name
        folder.mkdir()
        for program in PROGRAMS:
            shutil.copy2(args.programs / (program + (".exe" if windows else "")), folder)
        shutil.copytree(ROOT / "data", folder / "data", ignore=shutil.ignore_patterns(".DS_Store"))
        shutil.copy2(ROOT / "LICENSE", folder / "LICENSE.txt")
        shutil.copy2(ROOT / "packaging" / "PLAYING.txt", folder)
        (folder / "THIRD-PARTY-LICENCES.txt").write_text(licences(dependencies(args.target)), "utf-8")
        # Zip files made here would lose that the programs can be run.
        print(shutil.make_archive(str(args.out.resolve() / name), "zip" if windows else "gztar", temp, name))


if __name__ == "__main__":
    main()
