//! Sides' statistics as a saved game holds them: the `kingdom_stats` of
//! [`rmp.ksy`].
//!
//! [`rmp.ksy`]: ../../../../docs/formats/rmp.ksy

use std::collections::HashMap;

use tgdata::{Count, Favorite, Id};
use tgmap::{KingdomStats, Snapshot, Totals};

use super::{COUNTS, Favored, Favorites, RESOURCES, Recorded, SCORES, Tally};
use crate::World;

/// The favourites, in the order a save lists their tallies.
const FAVORITES: [Favorite; 5] = [
    Favorite::Unit,
    Favorite::Hero,
    Favorite::Building,
    Favorite::Enemy,
    Favorite::Organization,
];

/// Whether totals of `version` have a place for `count`.
fn held(version: u32, count: Count) -> bool {
    match count {
        Count::HeroInventorySize => false,
        Count::CitiesCaptured
        | Count::CitiesSurrendered
        | Count::ExperienceGained
        | Count::ExperienceSpent
        | Count::FactionAbilitiesUsed
        | Count::CitiesOwned => version >= 1,
        _ => true,
    }
}

/// How much of each resource, and each count, `totals` hold.
fn read(totals: &Totals) -> ([f32; RESOURCES], [f32; COUNTS]) {
    let mut values = totals.values.iter().copied();
    let mut next = || values.next().unwrap_or(0.0);
    let produced = std::array::from_fn(|_| next());
    let counts = std::array::from_fn(|i| match held(totals.version, Count::ALL[i]) {
        true => next(),
        false => 0.0,
    });
    (produced, counts)
}

fn totals(produced: &[f32; RESOURCES], counts: &[f32; COUNTS]) -> Totals {
    Totals {
        version: 1,
        values: [&produced[..], counts].concat(),
    }
}

impl Recorded {
    fn of(snapshot: &Snapshot) -> Recorded {
        let (produced, counts) = read(&snapshot.totals);
        let values = &snapshot.values;
        Recorded {
            produced,
            counts,
            rates: std::array::from_fn(|i| values[i]),
            hero_inventory: values[RESOURCES],
            scores: std::array::from_fn(|i| values[RESOURCES + 1 + i]),
        }
    }

    fn snapshot(&self) -> Snapshot {
        let mut values = [0.0; RESOURCES + 1 + SCORES];
        values[..RESOURCES].copy_from_slice(&self.rates);
        values[RESOURCES] = self.hero_inventory;
        values[RESOURCES + 1..].copy_from_slice(&self.scores);
        Snapshot {
            totals: totals(&self.produced, &self.counts),
            values,
        }
    }
}

impl World {
    /// Carries on each side's statistics, by player id, from what a saved
    /// game held ([scoring#statistics-carry-on]). Of tied favourites, the
    /// one listed first is the favourite ([scoring#favourites-after-load]).
    ///
    /// [scoring#statistics-carry-on]: ../../../../docs/spec/scoring.toml
    /// [scoring#favourites-after-load]: ../../../../docs/spec/scoring.toml
    pub(crate) fn resume_scores(&mut self, stats: &HashMap<u32, KingdomStats>) {
        for (&player, stats) in stats {
            if !self.contends(player) {
                continue;
            }
            let (produced, counts) = read(&stats.totals);
            let mut tally = Tally {
                recorded: stats.snapshots.iter().map(Recorded::of).collect(),
                // One never recorded is at once, and its minute starts then.
                since: match stats.snapshots.is_empty() {
                    true => 0.0,
                    false => stats.time_since_snapshot,
                },
                ..Tally::default()
            };
            for (resource, amount) in self.rules.economy.resources.iter().zip(produced) {
                tally.produced.set(resource.id.as_str(), amount);
            }
            let counts = Count::ALL.iter().copied().zip(counts);
            tally.counts = counts.filter(|&(_, n)| n != 0.0).collect();
            let saved = &stats.favorites;
            // The oldest version's tallies are ignored.
            let lists = FAVORITES.iter().enumerate().filter(|_| saved.version >= 1);
            for (i, &favorite) in lists {
                let templates = (saved.by_template.get(i).into_iter().flatten())
                    .map(|(t, n)| (Favored::Template(Id::from(t.as_str())), *n));
                let sides = (saved.by_id.get(i).into_iter().flatten())
                    .map(|&(id, n)| (Favored::Side(id), n));
                let mut favorites = Favorites::default();
                match favorite {
                    Favorite::Enemy => sides.for_each(|(f, n)| favorites.add(f, n)),
                    _ => templates.for_each(|(f, n)| favorites.add(f, n)),
                }
                if favorites.first.is_some() {
                    tally.favorites.insert(favorite, favorites);
                }
            }
            self.tallies.insert(player, tally);
        }
    }

    /// `player`'s statistics as a saved game holds them, for a side that
    /// has any.
    pub fn saved_stats(&self, player: u32) -> Option<KingdomStats> {
        let tally = self.tallies.get(&player)?;
        let mut produced = [0.0; RESOURCES];
        for (slot, resource) in produced.iter_mut().zip(&self.rules.economy.resources) {
            *slot = tally.produced.get(resource.id.as_str());
        }
        let counts = std::array::from_fn(|i| self.count_now(player, Count::ALL[i]).unwrap_or(0.0));
        let mut favorites = tgmap::Favorites {
            version: 2,
            by_template: vec![Vec::new(); FAVORITES.len()],
            by_id: vec![Vec::new(); FAVORITES.len()],
        };
        for (i, favorite) in FAVORITES.iter().enumerate() {
            let tallies = tally.favorites.get(favorite).map(|f| &f.tallies);
            for (favored, n) in tallies.into_iter().flatten() {
                match favored {
                    Favored::Template(t) => favorites.by_template[i].push((t.to_string(), *n)),
                    Favored::Side(id) => favorites.by_id[i].push((*id, *n)),
                }
            }
        }
        Some(KingdomStats {
            favorites,
            totals: totals(&produced, &counts),
            snapshots: tally.recorded.iter().map(Recorded::snapshot).collect(),
            time_since_snapshot: tally.since,
        })
    }
}

#[cfg(test)]
mod tests {
    use tgdata::{Score, Statistic};

    use super::*;
    use crate::testing::*;

    /// [`economy`], with a score of what money's been produced.
    fn scored() -> World {
        let mut w = economy();
        let money = Statistic::Production("money".into());
        let score = Statistic::Score(Score {
            ids: "score".into(),
            terms: vec![(money.clone(), 1.0)],
        });
        w.rules.statistics = vec![("money".into(), money), ("score".into(), score)];
        w
    }

    fn loaded(w: &World) -> World {
        let mut again = scored();
        again.resume_scores(&HashMap::from([(1, w.saved_stats(1).unwrap())]));
        again
    }

    #[test]
    fn statistics_carry_on_from_a_save_as_if_never_left() {
        let mut w = scored();
        run(&mut w, 90.0);
        w.count(1, Count::CitiesCaptured, 3.0);
        for (unit, n) in [("tank", 2.0), ("truck", 5.0)] {
            w.favor(1, Favorite::Unit, Favored::Template(unit.into()), n);
        }
        w.favor(1, Favorite::Enemy, Favored::Side(2), 4.0);
        let mut again = loaded(&w);
        assert_eq!(again.tallies[&1], w.tallies[&1]);
        let truck = Favored::Template("truck".into());
        assert_eq!(again.favorite(1, Favorite::Unit), Some(&truck));
        // The next is recorded when it would have been.
        run(&mut again, 29.0);
        assert_eq!(again.recordings(1).len(), 2);
        run(&mut again, 2.0);
        assert_eq!(again.recordings(1).len(), 3);
    }

    #[test]
    fn of_favourites_tied_in_a_save_the_first_listed_is_shown() {
        // `scoring#favourites-after-load`
        let mut w = scored();
        run(&mut w, 1.0);
        let mut stats = w.saved_stats(1).unwrap();
        stats.favorites.by_template[0] = [("jeep", 1.0), ("tank", 3.0), ("truck", 3.0)]
            .map(|(t, n)| (t.into(), n))
            .to_vec();
        let mut again = scored();
        again.resume_scores(&HashMap::from([(1, stats)]));
        let shown = |w: &World| w.favorite(1, Favorite::Unit).cloned();
        let of = |t: &str| Some(Favored::Template(t.into()));
        assert_eq!(shown(&again), of("tank"));
        again.favor(1, Favorite::Unit, Favored::Template("truck".into()), 1.0);
        assert_eq!(shown(&again), of("truck"));
    }

    #[test]
    fn the_heroes_a_side_holds_are_recorded_and_saved() {
        // `scoring#hero-inventory-size`
        let mut w = scored();
        let size = Statistic::Count(Count::HeroInventorySize);
        w.rules.statistics.push(("heroes".into(), size));
        w.pools.insert(
            1,
            vec![crate::heroes::Pooled {
                hero: "andyr".into(),
                health: 1.0,
                experience: 0.0,
                level: 0,
                experience_max: None,
                fallen: false,
                unit: None,
            }],
        );
        run(&mut w, 1.0);
        let heroes = |w: &World| w.recordings(1)[0].last().cloned();
        assert_eq!(heroes(&w), Some(("heroes".into(), 1.0)));
        let stats = w.saved_stats(1).unwrap();
        assert_eq!(stats.snapshots[0].values[RESOURCES], 1.0);
    }

    #[test]
    fn a_save_with_nothing_recorded_yet_is_recorded_at_once() {
        // `saved-games#load-not-redone`, `scoring#statistics-carry-on`
        let mut w = scored();
        run(&mut w, 50.0);
        let mut stats = w.saved_stats(1).unwrap();
        stats.snapshots.clear();
        let mut again = scored();
        again.resume_scores(&HashMap::from([(1, stats)]));
        again.tick();
        assert_eq!(again.recordings(1).len(), 1);
        // Its minute starts then too, whatever had gone toward the next.
        run(&mut again, 58.0);
        assert_eq!(again.recordings(1).len(), 1);
        run(&mut again, 3.0);
        assert_eq!(again.recordings(1).len(), 2);
    }

    #[test]
    fn older_totals_have_no_place_for_some_counts() {
        let mut values = vec![0.0; 60];
        let place = |count| RESOURCES + Count::ALL.iter().position(|&c| c == count).unwrap();
        values[place(Count::ResourceBuildingsLost)] = 7.0;
        // Straight after it, where version 1 has the cities captured.
        values[place(Count::CitiesCaptured)] = 8.0;
        let (_, counts) = read(&Totals { version: 0, values });
        let of = |count| counts[place(count) - RESOURCES];
        assert_eq!(of(Count::ResourceBuildingsLost), 7.0);
        assert_eq!(of(Count::CitiesCaptured), 0.0);
        assert_eq!(of(Count::OrganizationsOwned), 8.0);
    }
}
