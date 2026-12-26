"""Tests for keeping the campaigns' progress and the tables that show it."""

import copy
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import progress  # noqa: E402

CAMPAIGNS = [{"name": "Allies campaign", "mission": [
    {"map": "one", "name": "One"}, {"map": "two", "name": "Two"}]}]
WON = {"won": True}
LOST = {"won": False}


def run(map="one", game="aa", **more):
    return {"map": map, "game": game, "began": 1798049089, **more}


class Progress(unittest.TestCase):
    def setUp(self):
        self.campaigns = copy.deepcopy(CAMPAIGNS)
        self.games = {"aa": self.campaigns, "k2": []}
        self.one, self.two = self.campaigns[0]["mission"]

    def record(self, *args):
        progress.record(self.games, *args)

    def test_the_repository_tables_are_up_to_date(self):
        self.assertEqual(progress.stale(progress.load_all()), [])

    def test_the_file_reads_back_as_written(self):
        self.record(run(commit="abc1234"), LOST, "blocked", [7, 3])
        self.assertEqual(progress.tomllib.loads(progress.dump(self.campaigns))["campaign"],
                         self.campaigns)

    def test_a_shortfall_keeps_an_earlier_win_but_a_block_replaces_it(self):
        self.record(run(), WON, "won")
        self.record({**run(commit="abc1234"), "began": run()["began"] + 3 * 86400}, LOST, "played")
        self.assertEqual(self.one["agent"]["result"], "won")
        self.assertEqual(self.one["agent"]["commit"], "abc1234")
        self.record({**run(), "began": run()["began"] + 4 * 86400}, LOST, "blocked", [7])
        self.assertEqual(self.one["agent"]["result"], "blocked")

    def test_results_that_dont_hold_together_are_refused(self):
        for args in ((run(), LOST, "won"), (run(), LOST, "blocked"),
                     (run(), LOST, "played", [7]), (run(map="other"), WON, "won"),
                     (run(game="k2"), WON, "won")):
            with self.subTest(args), self.assertRaises(progress.Wrong):
                self.record(*args)

    def test_an_older_run_doesnt_replace_a_later_one(self):
        self.record(run(), WON, "won")
        with self.assertRaises(progress.Wrong):
            self.record({**run(), "began": run()["began"] - 3 * 86400}, LOST, "blocked", [7])
        self.assertEqual(self.one["agent"]["result"], "won")

    def test_the_readme_shows_only_wins_as_playtested(self):
        self.record(run(), WON, "won")
        self.record(run(map="two"), LOST, "played")
        self.assertEqual(progress.readme(self.games, "## Axis and Allies\n| Allies campaign | old |\nb"),
                         "## Axis and Allies\n| Allies campaign   | 🟩⬜ [1 of 2 playtested](docs/progress.md#allies-campaign) |\nb")

    def test_games_with_a_campaign_of_the_same_name_are_kept_apart(self):
        self.games["k2"] = copy.deepcopy(CAMPAIGNS)
        self.record(run(game="k2"), WON, "won")
        self.assertNotIn("agent", self.one)
        row = "| Allies campaign | old |"
        drawn = progress.readme(self.games, f"## Axis and Allies\n{row}\n## Kohan II\n{row}")
        aa, k2 = drawn.split("## Kohan II")
        self.assertIn("⬜⬜ [0 of 2 playtested](docs/progress.md#allies-campaign)", aa)
        self.assertIn("🟩⬜ [1 of 2 playtested](docs/progress.md#allies-campaign-1)", k2)
        aa, k2 = progress.page(self.games, progress.WRITTEN).split("## K2\n")
        self.assertIn("| One | ⬜ | ⬜ |", aa)
        self.assertIn("| One | ⬜ | 🟩 |", k2)

    def test_last_played_is_the_latest_of_a_persons_and_an_agents(self):
        self.record(run(commit="abc1234"), WON, "won")
        agents = progress.last_played(self.one)
        self.assertIn("abc1234", agents)
        for human, last in ((True, agents), ("2000-01-01", agents), ("2100-01-01", "2100-01-01")):
            with self.subTest(human):
                self.one["human"] = human
                self.assertEqual(progress.last_played(self.one), last)
                self.assertEqual(progress.tomllib.loads(progress.dump(self.campaigns))["campaign"],
                                 self.campaigns)
        self.assertEqual(progress.last_played({"human": True}), "")

    def test_a_persons_day_can_be_written_without_quotes(self):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "progress.toml"
            file.write_text('[[campaign]]\nname = "A"\n[[campaign.mission]]\n'
                            'map = "one"\nname = "One"\nhuman = 2026-12-22\n')
            campaigns = progress.load(file)
        self.assertEqual(progress.last_played(campaigns[0]["mission"][0]), "2026-12-22")
        self.assertIn('human = "2026-12-22"', progress.dump(campaigns))

    def test_a_persons_play_counts_as_playtested_but_not_as_an_agents_win(self):
        self.one["human"] = True
        self.record(run(), LOST, "blocked", [7])
        self.assertEqual(progress.tomllib.loads(progress.dump(self.campaigns))["campaign"],
                         self.campaigns)
        self.assertIn("🟩⬜ [1 of 2 playtested]",
                      progress.readme(self.games, "## Axis and Allies\n| Allies campaign | old |"))
        self.assertIn("| One | 🟩 | 🟥 |", progress.page(self.games, progress.WRITTEN))

    def test_the_page_shows_how_a_mission_came_out_and_what_blocks_it(self):
        self.record(run(commit="abc1234"), LOST, "blocked", [7])
        drawn = progress.page(self.games, "Intro\n" + progress.WRITTEN + "old")
        self.assertTrue(drawn.startswith("Intro\n"))
        self.assertNotIn("old", drawn)
        self.assertIn("| One | ⬜ | 🟥 |", drawn)
        self.assertIn(f"([abc1234]({progress.REPO}/commit/abc1234))", drawn)
        self.assertIn(f"| [#7]({progress.REPO}/issues/7) |", drawn)
        self.assertIn("| Two | ⬜ | ⬜ |  |  |", drawn)

    def test_a_missions_screenshot_is_a_thumbnail_in_its_row(self):
        self.one["shot"] = 'The "last" bunker | gate'
        self.assertEqual(progress.tomllib.loads(progress.dump(self.campaigns))["campaign"],
                         self.campaigns)
        with self.assertRaises(progress.Wrong):
            progress.page(self.games, progress.WRITTEN)
        with tempfile.TemporaryDirectory(dir=progress.PAGE.parent) as folder:
            shots = Path(folder)
            (shots / "one.jpg").touch()
            with mock.patch.object(progress, "SHOTS", shots):
                drawn = progress.page(self.games, progress.WRITTEN)
        row = next(line for line in drawn.split("\n") if line.startswith("| One |"))
        self.assertIn(f'<img src="{shots.name}/one.jpg" width="{progress.THUMBNAIL}" '
                      'alt="One: The &quot;last&quot; bunker &#124; gate"', row)
        self.assertNotIn("two.jpg", drawn)


if __name__ == "__main__":
    unittest.main()
