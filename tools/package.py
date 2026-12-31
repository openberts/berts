#!/usr/bin/env python3
"""Packs the built program into an archive to download, with all it needs to run.

The archive holds one folder: the program, this project's data and its mods of each game, what tells
people how to play, and the licences of everything built into the program. For macOS the program is
an app, with the data and mods inside it.
"""

import argparse
import json
import plistlib
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = "client"
PROGRAM = "berts"
APP_ID = "io.github.openberts.berts"
LICENCE_WORDS = ("license", "licence", "copying", "notice", "copyright")
FONT_LICENCES = ("ofl", "ufl")


def version() -> str:
    """The version the program gives itself."""
    return tomllib.loads((ROOT / "crates" / CRATE / "Cargo.toml").read_text("utf-8"))["package"]["version"]


def dependencies(target: str) -> list[dict]:
    """The packages by others that are built into the program."""
    run = subprocess.run(
        ["cargo", "metadata", "--format-version=1", "--locked", "--filter-platform", target],
        cwd=ROOT, check=True, stdout=subprocess.PIPE,
    )
    metadata = json.loads(run.stdout)
    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {n["id"]: n for n in metadata["resolve"]["nodes"]}
    members = set(metadata["workspace_members"])
    waiting = [id for id in members if packages[id]["name"] == CRATE]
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
        "This program is built with the packages below, each under its own licence.",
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


def add_program(program: Path, folder: Path, resources: Path) -> None:
    """Puts the program in `folder`, and what it reads as it runs in `resources`."""
    shutil.copy2(program, folder)
    for own in ("data", "mods"):
        # The bench map is only for timing the game.
        shutil.copytree(ROOT / own, resources / own, ignore=shutil.ignore_patterns(".DS_Store", "bench"))


def add_app(program: Path, folder: Path) -> None:
    """Puts the program in `folder` as a macOS app."""
    app = folder / f"{PROGRAM}.app"
    contents = app / "Contents"
    macos, resources = contents / "MacOS", contents / "Resources"
    macos.mkdir(parents=True)
    resources.mkdir()
    add_program(program, macos, resources)
    shutil.copy2(ROOT / "packaging" / "icons" / "icon.icns", resources)
    # Apple's versions are only numbers.
    number = version().split("-")[0]
    info = {
        "CFBundleIdentifier": APP_ID,
        "CFBundleName": PROGRAM,
        "CFBundleExecutable": program.name,
        "CFBundleIconFile": "icon",
        "CFBundlePackageType": "APPL",
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleShortVersionString": number,
        "CFBundleVersion": number,
        "LSApplicationCategoryType": "public.app-category.strategy-games",
        "NSHighResolutionCapable": True,
        "NSLocalNetworkUsageDescription": "To find and play games with others on your network.",
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    # Signed by nobody in particular, without which Apple silicon won't run it.
    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--version", action="store_true", help="print the program's version and exit")
    parser.add_argument("--program", type=Path, help="the built program")
    parser.add_argument("--platform", help="what to call the platform in the archive's name")
    parser.add_argument("--target", help="Rust target it was built for")
    parser.add_argument("--out", type=Path, default=ROOT / "target" / "package", help="folder to put the archive in")
    args = parser.parse_args()
    if args.version:
        print(version())
        return
    if not (args.program and args.platform and args.target):
        parser.error("--program, --platform and --target are needed")

    windows = "windows" in args.target
    name = f"{PROGRAM}-{version()}-{args.platform}"
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp) / name
        folder.mkdir()
        if "apple" in args.target:
            add_app(args.program, folder)
        else:
            add_program(args.program, folder, folder)
        shutil.copy2(ROOT / "LICENSE", folder / "LICENSE.txt")
        shutil.copy2(ROOT / "packaging" / "PLAYING.txt", folder)
        (folder / "THIRD-PARTY-LICENCES.txt").write_text(licences(dependencies(args.target)), "utf-8")
        # Zip files made here would lose that the program can be run.
        print(shutil.make_archive(str(args.out.resolve() / name), "zip" if windows else "gztar", temp, name))


if __name__ == "__main__":
    main()
