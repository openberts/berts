#!/usr/bin/env python3
"""Keeps how far agents and people have got through AA's campaigns and scenario
maps, and the tables that show it: a square for each in the README, and
docs/progress.md. The scenario maps are kept as a campaign of their own.

    tools/playtest/progress.py record RUN won|played|blocked [--by ISSUE...]
    tools/playtest/progress.py write
    tools/playtest/progress.py check

record puts a judged run's result in aa/progress.toml and writes the tables
again. write only writes the tables, for after an edit by hand, which is how a
person's win goes in, `human = "2026-12-22"` on the mission for the day they
played it, or `true` if that isn't known, and a screenshot's caption,
`shot = "..."`, with the picture in docs/screenshots/missions/, named for the
map. check exits non-zero if the tables aren't what the file says.
"""

import argparse
import html
import json
import sys
import time
import tomllib
from datetime import date
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
PROGRESS = HERE / "aa" / "progress.toml"
README = ROOT / "README.md"
PAGE = ROOT / "docs" / "progress.md"
SHOTS = PAGE.parent / "screenshots" / "missions"
THUMBNAIL = 96  # pixels wide
# What's after this in the page is written by this script.
WRITTEN = "<!-- tools/playtest/progress.py writes the rest -->\n"
REPO = "https://github.com/rowanseymour/aak2"

SQUARES = {"won": "🟩", "played": "🟨", "blocked": "🟥", None: "⬜"}


class Wrong(Exception):
    """What's asked for, or what the files hold, doesn't hold together."""


def load(file=PROGRESS):
    campaigns = tomllib.loads(file.read_text(encoding="utf-8"))["campaign"]
    for mission in (m for c in campaigns for m in c["mission"]):
        # A day written by hand without its quotes is read as a date.
        if isinstance(mission.get("human"), date):
            mission["human"] = mission["human"].isoformat()
    return campaigns


def dump(campaigns):
    """The progress file's text, which load reads back the same."""
    lines = ["# How agents' playtests of each mission and scenario map came out (agent), and whether",
             "# or when a person won it (human), with the caption of its screenshot (shot).",
             "# progress.py records a run here; docs/progress.md says what the results mean."]
    for campaign in campaigns:
        lines += ["", "[[campaign]]", f"name = {json.dumps(campaign['name'])}"]
        for mission in campaign["mission"]:
            lines += ["", "[[campaign.mission]]", f"map = {json.dumps(mission['map'])}",
                      f"name = {json.dumps(mission['name'], ensure_ascii=False)}"]
            if mission.get("human"):
                lines.append(f"human = {json.dumps(mission['human'])}")
            if "shot" in mission:
                lines.append(f"shot = {json.dumps(mission['shot'], ensure_ascii=False)}")
            if "agent" in mission:
                fields = ", ".join(f"{k} = {json.dumps(v)}" for k, v in mission["agent"].items())
                lines.append(f"agent = {{ {fields} }}")
    return "\n".join(lines) + "\n"


def record(campaigns, run, report, result, blocked_by=()):
    """Puts a run's result in its mission's place."""
    mission = next((m for c in campaigns for m in c["mission"] if m["map"] == run["map"]), None)
    if run["game"] != "aa" or mission is None:
        raise Wrong(f"{run['map']} isn't one of AA's missions or scenario maps")
    if result == "won" and not report["won"]:
        raise Wrong("the run's report says it wasn't won")
    if (result == "blocked") != bool(blocked_by):
        raise Wrong("a blocked mission, and no other, needs the issues that block it")
    day = time.strftime("%Y-%m-%d", time.localtime(run["began"]))
    had = mission.get("agent")
    if had and day < had["played"]:
        raise Wrong(f"a later run, on {had['played']}, is already recorded")
    # A run that only fell short says nothing against an earlier win, but is
    # still the last played.
    if result == "played" and had and had["result"] == "won":
        result = "won"
    kept = {"result": result, "played": day}
    if run.get("commit"):
        kept["commit"] = run["commit"]
    if blocked_by:
        kept["blocked_by"] = sorted(blocked_by)
    mission["agent"] = kept


def playtested(mission):
    """Whether anyone, person or agent, has won a mission."""
    return bool(mission.get("human")) or mission.get("agent", {}).get("result") == "won"


def last_played(mission):
    """The day of the latest play recorded, a person's or an agent's, with the
    commit an agent's was on."""
    agent, human = mission.get("agent", {}), mission.get("human")
    day = agent.get("played", "")
    if isinstance(human, str) and human > day:
        return human
    if "commit" in agent:
        day += f" ([{agent['commit']}]({REPO}/commit/{agent['commit']}))"
    return day


def readme(campaigns, text):
    """The README with each campaign's row showing which missions are playtested."""
    lines = text.split("\n")
    for campaign in campaigns:
        rows = [i for i, line in enumerate(lines)
                if line.startswith("|") and line.split("|")[1].strip() == campaign["name"]]
        if len(rows) != 1:
            raise Wrong(f"the README has {len(rows)} rows for {campaign['name']}, not one")
        through = [playtested(m) for m in campaign["mission"]]
        squares = "".join(SQUARES["won" if t else None] for t in through)
        # GitHub's own anchor for the campaign's heading on the page.
        anchor = campaign["name"].lower().replace(" ", "-")
        lines[rows[0]] = (f"| {campaign['name']:<17} | {squares} [{sum(through)} of "
                          f"{len(through)} playtested](docs/progress.md#{anchor}) |")
    return "\n".join(lines)


def shot(mission):
    """A mission's screenshot as a thumbnail linked to itself at full size, if it has one."""
    if "shot" not in mission:
        return ""
    file = SHOTS / f"{mission['map']}.jpg"
    if not file.is_file():
        raise Wrong(f"{mission['map']} has a caption but no {file.relative_to(ROOT)}")
    src = file.relative_to(PAGE.parent).as_posix()
    # A bare | would end the table's cell.
    says = html.escape(f"{mission['name']}: {mission['shot']}").replace("|", "&#124;")
    return f'<a href="{src}"><img src="{src}" width="{THUMBNAIL}" alt="{says}" title="{says}"></a>'


def page(campaigns, text):
    """The missions' page, with its tables as they stand."""
    if WRITTEN not in text:
        raise Wrong("docs/progress.md has lost the line its tables go after")
    lines = []
    for campaign in campaigns:
        lines += ["", f"## {campaign['name']}", "",
                  "| Map | Person | Agent | Last played | Blocked by | Screenshot |",
                  "|---|:-:|:-:|---|---|:-:|"]
        for mission in campaign["mission"]:
            agent = mission.get("agent", {})
            cells = [mission["name"], SQUARES["won" if mission.get("human") else None],
                     SQUARES[agent.get("result")], last_played(mission),
                     ", ".join(f"[#{n}]({REPO}/issues/{n})" for n in agent.get("blocked_by", [])),
                     shot(mission)]
            lines.append("| " + " | ".join(cells) + " |")
    return text.split(WRITTEN)[0] + WRITTEN + "\n".join(lines) + "\n"


def tables(campaigns):
    """Each file with a table in it, with what it holds and what it should."""
    for file, drawn in ((README, readme), (PAGE, page)):
        text = file.read_text(encoding="utf-8")
        yield file, text, drawn(campaigns, text)


def write(campaigns):
    for file, _, should in list(tables(campaigns)):
        file.write_text(should, encoding="utf-8")


def stale(campaigns):
    """The files whose tables aren't what the progress file says."""
    return [file for file, text, should in tables(campaigns) if text != should]


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    asked = parser.add_subparsers(dest="step", required=True)
    recording = asked.add_parser("record", help="record a judged run's result")
    recording.add_argument("run", type=Path, help="the run's folder")
    recording.add_argument("result", choices=["won", "played", "blocked"])
    recording.add_argument("--by", type=int, nargs="+", default=[], metavar="ISSUE",
                           help="the issues that stop the mission being won")
    asked.add_parser("write", help="write the tables from the progress file")
    asked.add_parser("check", help="check the tables are what the progress file says")
    args = parser.parse_args()
    try:
        campaigns = load()
        if args.step == "check":
            if old := stale(campaigns):
                raise Wrong(f"run tools/playtest/progress.py write: out of date are "
                            f"{', '.join(str(f.relative_to(ROOT)) for f in old)}")
            return
        if args.step == "record":
            run, report = (json.loads((args.run / f).read_text())
                           for f in ("run.json", "report.json"))
            record(campaigns, run, report, args.result, args.by)
            PROGRESS.write_text(dump(campaigns), encoding="utf-8")
        write(campaigns)
    except (Wrong, OSError) as e:
        sys.exit(f"progress: {e}")


if __name__ == "__main__":
    main()
