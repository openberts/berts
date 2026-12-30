//! The statistics kept for each side, what adds to each, and the scores
//! recorded from them: [scoring](../../../docs/spec/scoring.toml).

mod saved;

use std::collections::BTreeMap;

use tgdata::{
    Amounts, BuildingKind, Count, CountedAs, EconomyRules, Favorite, Id, Score, Statistic,
};

use crate::hash::{Digest, Hasher, digest, digest_enum};
use crate::triggers::Happening;
use crate::{Ledger, World};

/// Game seconds between recordings of a side's statistics.
const RECORDED_EVERY: f32 = 60.0;

/// The most resources and scores a recording holds, as a saved game does.
const RESOURCES: usize = 10;
const SCORES: usize = 10;
/// The counts a recording holds: all but the hero inventory's size, which
/// isn't kept with them ([scoring#hero-inventory-size]).
///
/// [scoring#hero-inventory-size]: ../../../docs/spec/scoring.toml
const COUNTS: usize = Count::ALL.len() - 1;

/// A side's statistics.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    /// Each count that's been added to. What a side holds now isn't here:
    /// it's counted when it's asked for.
    counts: BTreeMap<Count, f32>,
    /// How much of each resource has been produced.
    produced: Amounts,
    /// What each favourite is chosen from, for those with anything tallied.
    favorites: BTreeMap<Favorite, Favorites>,
    /// Each time its statistics were recorded, oldest first.
    recorded: Vec<Recorded>,
    /// Game seconds since they last were by the minute.
    since: f32,
}

/// What can be a side's favourite: a template, or for its favourite enemy a
/// side.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Favored {
    Template(Id),
    Side(u32),
}

/// The tallies one favourite is chosen from.
#[derive(Debug, Clone, Default, PartialEq)]
struct Favorites {
    /// In the order each was first added to.
    tallies: Vec<(Favored, f32)>,
    /// The one with the highest, the first to reach it of equals.
    first: Option<usize>,
}

impl Favorites {
    fn add(&mut self, favored: Favored, amount: f32) {
        let found = self.tallies.iter().position(|(f, _)| *f == favored);
        let i = found.unwrap_or_else(|| {
            self.tallies.push((favored, 0.0));
            self.tallies.len() - 1
        });
        self.tallies[i].1 += amount;
        let best = self.first.map(|f| self.tallies[f].1);
        if best.is_none_or(|best| self.tallies[i].1 > best) {
            self.first = Some(i);
        }
    }
}

/// What a side's statistics stood at when they were recorded, whether or
/// not the data names them, as a saved game's snapshot holds them.
#[derive(Debug, Clone, PartialEq)]
pub struct Recorded {
    /// How much of each resource had been produced, in the order the data
    /// defines them.
    produced: [f32; RESOURCES],
    /// Each count, in the order of [`Count::ALL`].
    counts: [f32; COUNTS],
    /// Each resource's rate, in the same order as `produced`.
    rates: [f32; RESOURCES],
    hero_inventory: f32,
    /// Each score, in the order the data defines them.
    scores: [f32; SCORES],
}

impl Tally {
    pub(crate) fn add(&mut self, count: Count, amount: f32) {
        *self.counts.entry(count).or_default() += amount;
    }

    /// Raises `count` to `value`, if it's below it.
    fn raise(&mut self, count: Count, value: f32) {
        let held = self.counts.entry(count).or_default();
        *held = held.max(value);
    }

    /// Adds what `ledger` produces in `minutes`.
    pub(crate) fn produce(&mut self, ledger: &Ledger, rules: &EconomyRules, minutes: f32) {
        for resource in &rules.resources {
            let id = resource.id.as_str();
            let more = ledger.produced(rules, id) * minutes;
            self.produced.set(id, self.produced.get(id) + more);
        }
    }

    fn favor(&mut self, favorite: Favorite, favored: Favored, amount: f32) {
        (self.favorites.entry(favorite).or_default()).add(favored, amount);
    }

    fn count(&self, count: Count) -> f32 {
        self.counts.get(&count).copied().unwrap_or(0.0)
    }
}

impl World {
    /// What `player`'s `statistic` stands at now, a score at what it was
    /// last recorded as; `None` for a favourite, and for what isn't kept.
    pub fn statistic(&self, player: u32, statistic: &Statistic) -> Option<f32> {
        let tally = self.tallies.get(&player)?;
        match statistic {
            Statistic::Count(count) => self.count_now(player, *count),
            Statistic::Favorite(_) => None,
            Statistic::Production(resource) => Some(tally.produced.get(resource.as_str())),
            Statistic::Rate(resource) => Some(self.net_rate(&self.ledger(player), resource)),
            Statistic::Score(_) => self.recorded_as(tally.recorded.last()?, statistic),
        }
    }

    /// What `recorded` has for `statistic`; `None` for a favourite, and for
    /// what isn't kept.
    fn recorded_as(&self, recorded: &Recorded, statistic: &Statistic) -> Option<f32> {
        let of = |values: &[f32], resource: &Id| {
            let mut resources = self.rules.economy.resources.iter();
            values
                .get(resources.position(|r| r.id == *resource)?)
                .copied()
        };
        match statistic {
            Statistic::Count(Count::HeroInventorySize) => Some(recorded.hero_inventory),
            Statistic::Count(Count::SettlementLevelsOwned) => None,
            Statistic::Count(count) => recorded.counts.get(*count as usize).copied(),
            Statistic::Favorite(_) => None,
            Statistic::Production(resource) => of(&recorded.produced, resource),
            Statistic::Rate(resource) => of(&recorded.rates, resource),
            Statistic::Score(score) => {
                let i = self.scores().position(|s| s.ids == score.ids)?;
                recorded.scores.get(i).copied()
            }
        }
    }

    /// The scores the data defines, in order.
    fn scores(&self) -> impl Iterator<Item = &Score> {
        self.rules.statistics.iter().filter_map(|(_, s)| match s {
            Statistic::Score(score) => Some(score),
            _ => None,
        })
    }

    /// Each time `player`'s statistics were recorded, oldest first: every
    /// one the data defines that has a number, by its id.
    pub fn recordings(&self, player: u32) -> Vec<Vec<(Id, f32)>> {
        let recorded = self.tallies.get(&player).map_or(&[][..], |t| &t.recorded);
        let values = |r: &Recorded| {
            (self.rules.statistics.iter())
                .filter_map(|(id, s)| Some((id.clone(), self.recorded_as(r, s)?)))
                .collect()
        };
        recorded.iter().map(values).collect()
    }

    /// What `player`'s `favorite` is now, if anything's been tallied for it.
    pub fn favorite(&self, player: u32, favorite: Favorite) -> Option<&Favored> {
        let tally = self.tallies.get(&player)?;
        let favorites = tally.favorites.get(&favorite)?;
        Some(&favorites.tallies[favorites.first?].0)
    }

    /// What `ledger` nets of `resource` a minute, as the resource bar has
    /// it ([scoring#rate]).
    ///
    /// [scoring#rate]: ../../../docs/spec/scoring.toml
    fn net_rate(&self, ledger: &Ledger, resource: &Id) -> f32 {
        let (rules, id) = (&self.rules.economy, resource.as_str());
        let over = ledger.production.get(id) - ledger.produced(rules, id);
        ledger.balance(rules).net.get(id) - over
    }

    /// The rate of `resource` as it's recorded: only what's provided of a
    /// limit, and what's used of what the limit is on
    /// ([scoring#score]).
    ///
    /// [scoring#score]: ../../../docs/spec/scoring.toml
    fn recorded_rate(&self, ledger: &Ledger, resource: &Id) -> f32 {
        let (rules, id) = (&self.rules.economy, resource.as_str());
        if rules.limits().any(|(_, by)| by == resource) {
            return ledger.produced(rules, id);
        }
        match rules.limits().any(|(consumed, _)| consumed == resource) {
            true => ledger.upkeep.get(id),
            false => self.net_rate(ledger, resource),
        }
    }

    fn count_now(&self, player: u32, count: Count) -> Option<f32> {
        match count {
            Count::OrganizationsOwned
            | Count::StructuresOwned
            | Count::StructureUpgradesOwned
            | Count::SettlementsOwned
            | Count::TechBuildingsOwned
            | Count::BuildingsOwned
            | Count::BuildingUpgradesOwned
            | Count::CitiesOwned => Some(self.owned(player, count) as f32),
            Count::HeroInventorySize => Some(self.heroes(player).len() as f32),
            // Nothing in play has a settlement's level.
            Count::SettlementLevelsOwned => None,
            _ => Some(self.tallies.get(&player)?.count(count)),
        }
    }

    /// How many things `player` holds now that `count` counts
    /// ([scoring#owned-counts]).
    ///
    /// [scoring#owned-counts]: ../../../docs/spec/scoring.toml
    fn owned(&self, player: u32, count: Count) -> usize {
        let buildings = |fits: &dyn Fn(&CountedAs) -> bool| {
            (self.buildings.iter())
                .filter(|b| b.owner == player && !b.gone() && !b.constructing)
                .filter(|b| fits(&self.counted(&b.template)))
                .count()
        };
        use BuildingKind as Kind;
        let structure = |c: &CountedAs| c.building == Some(Kind::Structure);
        // A city's centre is a building too, but held as a city alone.
        let plain = |c: &CountedAs| {
            matches!(
                c.building,
                Some(Kind::Resource | Kind::Defense | Kind::Other)
            ) && !c.city
        };
        match count {
            Count::OrganizationsOwned => (self.organizations.iter().enumerate())
                .filter(|(_, o)| o.owner == player && self.counted(&o.template).organization)
                .filter(|&(r, _)| !self.destroyed(r))
                .count(),
            Count::SettlementsOwned => (self.settlements.iter())
                .filter_map(|s| self.buildings.iter().find(|b| b.id == s.centre))
                .filter(|b| b.owner == player && !b.gone() && !b.constructing)
                .count(),
            Count::StructuresOwned => buildings(&structure),
            Count::StructureUpgradesOwned => buildings(&|c| structure(c) && c.upgrade),
            Count::TechBuildingsOwned => buildings(&|c| c.building == Some(Kind::Tech) && !c.city),
            Count::BuildingsOwned => buildings(&plain),
            Count::BuildingUpgradesOwned => buildings(&|c| plain(c) && c.upgrade),
            Count::CitiesOwned => buildings(&|c| c.city),
            _ => 0,
        }
    }

    /// What things made from `template` count as.
    pub(crate) fn counted(&self, template: &Id) -> CountedAs {
        (self.rules.counted_as.get(template).copied()).unwrap_or_default()
    }

    /// `player`'s tally, for a side that has one.
    fn tally(&mut self, player: u32) -> Option<&mut Tally> {
        (self.contends(player)).then(|| self.tallies.entry(player).or_default())
    }

    /// Adds `amount` to `player`'s `count`.
    pub(crate) fn count(&mut self, player: u32, count: Count, amount: f32) {
        if let Some(tally) = self.tally(player) {
            tally.add(count, amount);
        }
    }

    /// Adds `amount` to `player`'s tally of `favored` for its `favorite`
    /// ([scoring#favourite-tallies]).
    ///
    /// [scoring#favourite-tallies]: ../../../docs/spec/scoring.toml
    fn favor(&mut self, player: u32, favorite: Favorite, favored: Favored, amount: f32) {
        if let Some(tally) = self.tally(player) {
            tally.favor(favorite, favored, amount);
        }
    }

    /// Raises `player`'s `count` to `value`, if it's below it.
    pub(crate) fn count_most(&mut self, player: u32, count: Count, value: f32) {
        if let Some(tally) = self.tally(player) {
            tally.raise(count, value);
        }
    }

    /// Has `player`'s recruiting of the organization at `r` be done and out
    /// of its building, telling the map's triggers ([scoring#recruited-produced]).
    /// What's delivered isn't counted ([scoring#delivered-not-recruited]).
    ///
    /// [scoring#recruited-produced]: ../../../docs/spec/scoring.toml
    /// [scoring#delivered-not-recruited]: ../../../docs/spec/scoring.toml
    pub(crate) fn recruited(&mut self, player: u32, r: usize) {
        let organization = &self.organizations[r];
        let template = organization.template.clone();
        let into = (organization.unpacks.as_ref()).map(|u| u.building.template.clone());
        let counted = self.counted(&template);
        if counted.organization {
            self.count(player, Count::OrganizationsRecruited, 1.0);
            let favored = Favored::Template(template.clone());
            self.favor(player, Favorite::Organization, favored, 1.0);
            for unit in self.followers(r) {
                self.favor(player, Favorite::Unit, Favored::Template(unit), 1.0);
            }
        }
        if counted.unit && into.is_none() {
            self.count(player, Count::UnitsProduced, 1.0);
            let favored = Favored::Template(template.clone());
            self.favor(player, Favorite::Unit, favored, 1.0);
        }
        if let Some(building) = into {
            self.favor(player, Favorite::Building, Favored::Template(building), 1.0);
        }
        if counted.tech_unit {
            self.count(player, Count::TechUnitsProduced, 1.0);
        }
        self.happen(Happening::Recruited { player, template });
    }

    /// The unit type in each filled slot of the organization at `r` but its
    /// leader's, as it was designed or else as its template has it.
    fn followers(&self, r: usize) -> Vec<Id> {
        let organization = &self.organizations[r];
        let template = &organization.template;
        let Some(design) = &organization.design else {
            return (self.rules.followers.get(template).cloned()).unwrap_or_default();
        };
        let primary = (self.rules.blueprints.get(template)).and_then(|b| b.primary());
        (design.iter().enumerate())
            .filter(|&(i, _)| Some(i) != primary)
            .filter_map(|(_, unit)| unit.clone())
            .collect()
    }

    /// Counts what's been put on the map of the organization at `r`, just
    /// made, its owner and whether it's commanded settled. Members still to
    /// come count as they do.
    pub(crate) fn score_raised(&mut self, r: usize) {
        for u in self.organizations[r].units.clone() {
            if self.units[u].alive() {
                self.score_made(u);
            }
        }
    }

    /// Counts the unit at `u`, just made: in a regiment's place
    /// ([scoring#regiment-units-produced]), or as a hero
    /// ([scoring#heroes-produced]).
    ///
    /// [scoring#regiment-units-produced]: ../../../docs/spec/scoring.toml
    /// [scoring#heroes-produced]: ../../../docs/spec/scoring.toml
    pub(crate) fn score_made(&mut self, u: usize) {
        let unit = &self.units[u];
        let (r, counted) = (unit.organization, self.counted(&unit.template));
        let owner = self.organizations[r].owner;
        if counted.hero {
            self.count(owner, Count::HeroesProduced, 1.0);
        }
        if counted.unit && !self.lone(r) && !self.uncommanded_organization(r) {
            self.count(owner, Count::UnitsProduced, 1.0);
        }
    }

    /// Counts the heroes among the organization at `r`, about to change
    /// hands to `to`.
    pub(crate) fn score_heroes_taken(&mut self, r: usize, to: u32) {
        let organization = &self.organizations[r];
        if organization.owner == to {
            return;
        }
        let hero = |&&u: &&usize| {
            let unit = &self.units[u];
            unit.alive() && self.counted(&unit.template).hero
        };
        let heroes = organization.units.iter().filter(hero).count();
        if heroes > 0 {
            self.count(to, Count::HeroesProduced, heroes as f32);
        }
    }

    /// Counts the unit at `u`, just killed, and its organization with it if
    /// it was the last of it.
    pub(crate) fn score_unit_death(&mut self, u: usize) {
        let unit = &self.units[u];
        let r = unit.organization;
        let organization = &self.organizations[r];
        let owner = organization.owner;
        let commanded = !self.uncommanded_organization(r);
        let killer = |struck| self.killing_hit(struck, owner).map(|s| s.by);
        let lost = (self.counted(&unit.template), killer(unit.struck));
        // A lone unit is its own organization, counted already.
        let last = (!self.lone(r) && self.destroyed(r)).then(|| {
            let counted = self.counted(&organization.template);
            (counted, killer(organization.struck))
        });
        for (counted, killer) in std::iter::once(lost).chain(last) {
            self.score_loss(counted, commanded, owner, killer);
        }
    }

    /// Counts the building at `b`, just destroyed: a defence building not
    /// yet finished as a plain one ([scoring#unfinished-building-destroyed]).
    ///
    /// [scoring#unfinished-building-destroyed]: ../../../docs/spec/scoring.toml
    pub(crate) fn score_building_fall(&mut self, b: usize) {
        let building = &self.buildings[b];
        let (owner, commanded) = (building.owner, !self.uncommanded(b));
        let killer = self.killing_hit(building.struck, owner).map(|s| s.by);
        let mut counted = self.counted(&building.template);
        if building.constructing && counted.building == Some(BuildingKind::Defense) {
            counted.building = Some(BuildingKind::Other);
        }
        self.score_loss(counted, commanded, owner, killer);
    }

    /// Counts the loss of a thing of `owner`'s that counts as `counted`,
    /// and `killer`'s kill of it ([scoring#killed-lost]).
    ///
    /// [scoring#killed-lost]: ../../../docs/spec/scoring.toml
    fn score_loss(&mut self, counted: CountedAs, commanded: bool, owner: u32, killer: Option<u32>) {
        use Count as C;
        let building = match counted.building {
            Some(BuildingKind::Structure) => Some((C::StructuresLost, C::StructuresKilled)),
            Some(BuildingKind::Tech) => Some((C::TechBuildingsLost, C::TechBuildingsKilled)),
            Some(BuildingKind::Resource) => {
                Some((C::ResourceBuildingsLost, C::ResourceBuildingsKilled))
            }
            Some(BuildingKind::Defense) => {
                Some((C::DefenseBuildingsLost, C::DefenseBuildingsKilled))
            }
            Some(BuildingKind::Other) | None => None,
        };
        let when = |fits: bool, counts| fits.then_some(counts);
        let matches = [
            when(
                counted.organization && commanded,
                (C::OrganizationsLost, C::OrganizationsKilled),
            ),
            when(counted.unit && commanded, (C::UnitsLost, C::UnitsKilled)),
            when(counted.tech_unit, (C::TechUnitsLost, C::TechUnitsKilled)),
            when(counted.hero, (C::HeroesLost, C::HeroesKilled)),
            building,
        ];
        for (lost, killed) in matches.into_iter().flatten() {
            self.count(owner, lost, 1.0);
            if let Some(killer) = killer {
                self.count(killer, killed, 1.0);
            }
        }
        if let Some(killer) = killer.filter(|_| counted.unit && commanded) {
            self.favor(killer, Favorite::Enemy, Favored::Side(owner), 1.0);
            self.favor(owner, Favorite::Enemy, Favored::Side(killer), 1.0);
        }
    }

    /// Counts the building at `b`, its construction just finished
    /// ([scoring#built-upgraded]).
    ///
    /// [scoring#built-upgraded]: ../../../docs/spec/scoring.toml
    pub(crate) fn score_built(&mut self, b: usize) {
        let (owner, id) = (self.buildings[b].owner, self.buildings[b].id);
        let template = self.buildings[b].template.clone();
        let counted = self.counted(&template);
        if !counted.wall {
            self.favor(owner, Favorite::Building, Favored::Template(template), 1.0);
        }
        let count = match counted.building {
            Some(BuildingKind::Structure) => Some(Count::StructuresBuilt),
            Some(BuildingKind::Tech) => Some(Count::TechBuildingsBuilt),
            Some(BuildingKind::Resource) => Some(Count::ResourceBuildingsBuilt),
            Some(BuildingKind::Defense) => Some(Count::DefenseBuildingsBuilt),
            Some(BuildingKind::Other) | None => None,
        };
        if let Some(count) = count {
            self.count(owner, count, 1.0);
        }
        if self.settlements.iter().any(|s| s.centre == id) {
            self.count(owner, Count::SettlementsBuilt, 1.0);
        }
    }

    /// Counts the building at `b`, its upgrade just finished
    /// ([scoring#built-upgraded]).
    ///
    /// [scoring#built-upgraded]: ../../../docs/spec/scoring.toml
    pub(crate) fn score_upgraded(&mut self, b: usize) {
        let (owner, id) = (self.buildings[b].owner, self.buildings[b].id);
        let count = match self.counted(&self.buildings[b].template).building {
            Some(BuildingKind::Structure) => Some(Count::StructuresUpgraded),
            Some(BuildingKind::Resource) => Some(Count::ResourceBuildingsUpgraded),
            Some(BuildingKind::Defense) => Some(Count::DefenseBuildingsUpgraded),
            Some(BuildingKind::Tech | BuildingKind::Other) | None => None,
        };
        // Each upgrade of a centre is to its settlement's next level.
        let settlement =
            (self.settlements.iter().any(|s| s.centre == id)).then_some(Count::SettlementsUpgraded);
        for count in count.into_iter().chain(settlement) {
            self.count(owner, count, 1.0);
        }
    }

    /// Counts `by`'s capture of the building at `b`, still its loser's
    /// ([scoring#captured-surrendered]).
    ///
    /// [scoring#captured-surrendered]: ../../../docs/spec/scoring.toml
    pub(crate) fn score_capture(&mut self, b: usize, by: u32) {
        use Count as C;
        let building = &self.buildings[b];
        let (owner, counted) = (building.owner, self.counted(&building.template));
        let settlement = self.settlements.iter().any(|s| s.centre == building.id);
        let tech = counted.building == Some(BuildingKind::Tech);
        for (fits, surrendered, captured) in [
            (
                settlement,
                C::SettlementsSurrendered,
                C::SettlementsCaptured,
            ),
            (counted.city, C::CitiesSurrendered, C::CitiesCaptured),
            (tech, C::TechBuildingsSurrendered, C::TechBuildingsCaptured),
        ] {
            if fits {
                self.count(owner, surrendered, 1.0);
                self.count(by, captured, 1.0);
            }
        }
    }

    /// Records the statistics of each side that has none recorded yet, as
    /// play starts.
    pub(crate) fn start_score(&mut self) {
        let sides: Vec<u32> = tgmap::sides(&self.sides.players).map(|p| p.id).collect();
        for player in sides {
            if (self.tally(player)).is_some_and(|t| t.recorded.is_empty()) {
                self.record(player);
            }
        }
    }

    /// Adds a tick to the time each side's heroes have been in play, where
    /// the data has a statistic it's for.
    fn time_heroes(&mut self) {
        let kept = |(_, s): &(Id, Statistic)| *s == Statistic::Favorite(Favorite::Hero);
        if !self.rules.statistics.iter().any(kept) {
            return;
        }
        let heroes: Vec<(u32, Id)> = (self.units.iter())
            .filter(|u| u.alive() && self.counted(&u.template).hero)
            .map(|u| (self.organizations[u.organization].owner, u.template.clone()))
            .collect();
        let step = self.step();
        for (player, hero) in heroes {
            self.favor(player, Favorite::Hero, Favored::Template(hero), step);
        }
    }

    /// Plays a tick of sides' statistics: the time they hold tech
    /// buildings and have heroes for, and recording them each minute,
    /// whether or not the match is decided.
    pub(crate) fn keep_score(&mut self) {
        self.time_heroes();
        let step = self.step();
        let players: Vec<u32> = self.tallies.keys().copied().collect();
        for player in players {
            let tech = self.owned(player, Count::TechBuildingsOwned) as f32;
            let tally = self.tallies.get_mut(&player).expect("listed");
            if tech > 0.0 {
                tally.add(Count::TechBuildingsPossessionTime, tech * step);
                tally.raise(Count::TechBuildingsMaxOwned, tech);
            }
            tally.since += step;
            if tally.since >= RECORDED_EVERY {
                tally.since -= RECORDED_EVERY;
                self.record(player);
            }
        }
    }

    /// Records every side's statistics one last time, for whoever is
    /// leaving the match to call on their own copy of it as they do
    /// ([scoring#recording]): it's no longer the others' match after.
    ///
    /// [scoring#recording]: ../../../docs/spec/scoring.toml
    pub fn record_leaving(&mut self) {
        let players: Vec<u32> = self.tallies.keys().copied().collect();
        for player in players {
            self.record(player);
        }
    }

    /// Records `player`'s statistics as they stand, working out its scores
    /// ([scoring#score]).
    ///
    /// [scoring#score]: ../../../docs/spec/scoring.toml
    fn record(&mut self, player: u32) {
        let ledger = self.ledger(player);
        let value = |s: &Statistic| self.recordable(player, s, &ledger).unwrap_or(0.0);
        let mut recorded = Recorded {
            produced: [0.0; RESOURCES],
            counts: std::array::from_fn(|i| value(&Statistic::Count(Count::ALL[i]))),
            rates: [0.0; RESOURCES],
            hero_inventory: value(&Statistic::Count(Count::HeroInventorySize)),
            scores: [0.0; SCORES],
        };
        for (i, resource) in (self.rules.economy.resources.iter().enumerate()).take(RESOURCES) {
            recorded.produced[i] = value(&Statistic::Production(resource.id.clone()));
            recorded.rates[i] = value(&Statistic::Rate(resource.id.clone()));
        }
        for (slot, score) in recorded.scores.iter_mut().zip(self.scores()) {
            *slot = value(&Statistic::Score(score.clone()));
        }
        if let Some(tally) = self.tally(player) {
            tally.recorded.push(recorded);
        }
    }

    /// What `statistic` is recorded as for `player`, whose ledger is
    /// `ledger`.
    fn recordable(&self, player: u32, statistic: &Statistic, ledger: &Ledger) -> Option<f32> {
        match statistic {
            Statistic::Rate(resource) => Some(self.recorded_rate(ledger, resource)),
            Statistic::Score(Score { terms, .. }) => Some(
                (terms.iter())
                    .filter_map(|(s, factor)| Some(self.recordable(player, s, ledger)? * factor))
                    .sum(),
            ),
            _ => self.statistic(player, statistic),
        }
    }
}

digest!(Tally {
    counts,
    produced,
    favorites,
    recorded,
    since
});

digest!(Recorded {
    produced,
    counts,
    rates,
    hero_inventory,
    scores
});

digest!(Favorites { tallies, first });

digest_enum!(Favored {
    Template(id),
    Side(player),
});

crate::hash::digest_fieldless!(Count, Favorite);

impl Digest for Amounts {
    fn digest(&self, h: &mut Hasher) {
        self.nonzero().for_each(|amount| amount.digest(h));
    }
}

#[cfg(test)]
mod tests {
    use tgdata::{BuildingKind, Count, CountedAs, Favorite, Id, Score, Statistic};

    use crate::testing::*;
    use crate::{Command, Favored, SpecialOp, World};

    fn counts_as(w: &mut World, template: &str, counted: CountedAs) {
        w.rules.counted_as.insert(template.into(), counted);
    }

    fn unit() -> CountedAs {
        CountedAs {
            unit: true,
            ..CountedAs::default()
        }
    }

    fn regiment() -> CountedAs {
        CountedAs {
            organization: true,
            ..CountedAs::default()
        }
    }

    fn built_as(kind: BuildingKind) -> CountedAs {
        CountedAs {
            building: Some(kind),
            ..CountedAs::default()
        }
    }

    fn count(w: &World, player: u32, count: Count) -> f32 {
        w.statistic(player, &Statistic::Count(count)).unwrap()
    }

    /// Two regiments at war, of the units and regiments the counts tell
    /// apart.
    fn regiments() -> World {
        let mut w = battle(&[1, 2], vec![soldier(vec![]), soldier(vec![])], at_war());
        for r in 0..2 {
            w.organizations[r].template = "regiment".into();
            let template = w.units[r].template.clone();
            w.rules.counted_as.insert(template, unit());
        }
        counts_as(&mut w, "regiment", regiment());
        w.start_score();
        w
    }

    #[test]
    fn a_kill_counts_for_the_side_whose_hit_it_was_and_the_last_of_a_regiment_for_two() {
        use Count as C;
        let mut w = regiments();
        assert_eq!(count(&w, 2, C::OrganizationsOwned), 1.0);
        hit_by(&mut w, 1, 0);
        w.kill(1);
        for (killed, lost) in [
            (C::UnitsKilled, C::UnitsLost),
            (C::OrganizationsKilled, C::OrganizationsLost),
        ] {
            assert_eq!((count(&w, 1, killed), count(&w, 2, killed)), (1.0, 0.0));
            assert_eq!((count(&w, 1, lost), count(&w, 2, lost)), (0.0, 1.0));
        }
        assert_eq!(count(&w, 2, C::OrganizationsOwned), 0.0);
    }

    #[test]
    fn a_strikes_kill_counts_for_its_side_and_an_old_hits_for_no_one() {
        let mut w = regiments();
        w.units[1].struck = Some(struck(1, None, w.time));
        w.kill(1);
        assert_eq!(count(&w, 1, Count::UnitsKilled), 1.0);
        let mut w = regiments();
        hit_by(&mut w, 1, 0);
        w.time += w.rules.kill_credit_seconds + 1.0;
        w.kill(1);
        assert_eq!(count(&w, 1, Count::UnitsKilled), 0.0);
        assert_eq!(count(&w, 2, Count::UnitsLost), 1.0);
    }

    #[test]
    fn what_no_player_commands_is_no_loss() {
        let mut w = regiments();
        w.organizations[1].uncommanded = true;
        hit_by(&mut w, 1, 0);
        w.kill(1);
        assert_eq!(count(&w, 1, Count::UnitsKilled), 0.0);
        assert_eq!(count(&w, 2, Count::OrganizationsLost), 0.0);
    }

    #[test]
    fn recruiting_counts_regiments_and_units_but_not_trucks_that_unpack() {
        use Count as C;
        let mut w = headquarters();
        let mut tank = truck();
        tank.template = "tank".into();
        tank.members[0].template = "tank".into();
        tank.unpacks = None;
        recruits(&mut w, "house", tank, 1.0);
        let squad = raised_company(&mut w, 0);
        recruits(&mut w, "house", squad, 1.0);
        let tech = CountedAs {
            tech_unit: true,
            ..unit()
        };
        counts_as(&mut w, "truck", tech);
        counts_as(&mut w, "soldier", tech);
        counts_as(&mut w, "tank", unit());
        counts_as(&mut w, "company", regiment());
        // Two slots of its three, the leader's left out.
        let followers = ["soldier", "soldier"].map(Id::from).to_vec();
        w.rules.followers.insert("company".into(), followers);
        for template in ["truck", "tank", "company"] {
            w.apply(1, commission(0, template)).unwrap();
        }
        run_until(&mut w, 30.0, |w| w.organizations.len() == 3);
        // The tank and the regiment's three.
        assert_eq!(count(&w, 1, C::UnitsProduced), 4.0);
        // The truck, but none of the regiment's.
        assert_eq!(count(&w, 1, C::TechUnitsProduced), 1.0);
        assert_eq!(count(&w, 1, C::OrganizationsRecruited), 1.0);
        assert_eq!(count(&w, 1, C::OrganizationsOwned), 1.0);
        // `scoring#favourite-tallies`: the tank came first, but the
        // regiment has two slots of soldiers.
        let depot = truck().unpacks.unwrap().building.template;
        for (favorite, template) in [
            (Favorite::Unit, "soldier"),
            (Favorite::Organization, "company"),
            (Favorite::Building, depot.as_str()),
        ] {
            assert_eq!(w.favorite(1, favorite), Some(&thing(template)));
            assert_eq!(w.favorite(2, favorite), None);
        }
    }

    fn thing(template: &str) -> Favored {
        Favored::Template(template.into())
    }

    #[test]
    fn a_favourite_is_only_overtaken_by_a_higher_tally() {
        let mut w = regiments();
        let mut favor = |template: &str| {
            w.favor(1, Favorite::Unit, thing(template), 1.0);
            w.favorite(1, Favorite::Unit).cloned().unwrap()
        };
        assert_eq!(favor("tank"), thing("tank"));
        assert_eq!(favor("gun"), thing("tank"));
        assert_eq!(favor("gun"), thing("gun"));
        assert_eq!(favor("tank"), thing("gun"));
    }

    #[test]
    fn a_kill_makes_each_side_the_others_favourite_enemy() {
        // `scoring#favourite-tallies`
        let mut w = regiments();
        hit_by(&mut w, 1, 0);
        w.kill(1);
        for (player, enemy) in [(1, 2), (2, 1)] {
            let favorite = w.favorite(player, Favorite::Enemy);
            assert_eq!(favorite, Some(&Favored::Side(enemy)));
        }
        // One nobody's credited with makes no enemy.
        let mut w = regiments();
        w.kill(1);
        assert_eq!(w.favorite(2, Favorite::Enemy), None);
    }

    #[test]
    fn the_favourite_hero_is_the_one_in_play_longest_with_its_type_together() {
        // `scoring#favourite-tallies`
        let soldiers = (0..3).map(|_| soldier(vec![])).collect();
        let mut w = battle(&[1, 1, 1], soldiers, at_war());
        let hero = CountedAs {
            hero: true,
            ..unit()
        };
        for (u, template) in ["ann", "bob", "bob"].into_iter().enumerate() {
            w.units[u].template = template.into();
            counts_as(&mut w, template, hero);
        }
        run(&mut w, 1.0);
        assert_eq!(w.favorite(1, Favorite::Hero), None);
        let kept = Statistic::Favorite(Favorite::Hero);
        w.rules.statistics = vec![("FAVORITE_HERO".into(), kept)];
        run(&mut w, 2.0);
        assert_eq!(w.favorite(1, Favorite::Hero), Some(&thing("bob")));
        w.kill(1);
        w.kill(2);
        run(&mut w, 1.0);
        assert_eq!(w.favorite(1, Favorite::Hero), Some(&thing("bob")));
        run(&mut w, 4.0);
        assert_eq!(w.favorite(1, Favorite::Hero), Some(&thing("ann")));
    }

    #[test]
    fn a_captured_city_counts_for_both_sides_and_moves_between_what_they_own() {
        use Count as C;
        let mut w = siege(&city());
        w.buildings[0].template = "centre".into();
        let city = CountedAs {
            city: true,
            ..built_as(BuildingKind::Other)
        };
        counts_as(&mut w, "centre", city);
        let from = w.buildings[0].owner;
        let to = 3 - from;
        w.start_score();
        assert_eq!(count(&w, from, C::CitiesOwned), 1.0);
        assert_eq!(count(&w, from, C::BuildingsOwned), 0.0);
        w.change_hands(0, to);
        assert_eq!(count(&w, from, C::CitiesOwned), 0.0);
        assert_eq!(count(&w, to, C::CitiesOwned), 1.0);
        assert_eq!(count(&w, from, C::CitiesSurrendered), 1.0);
        assert_eq!(count(&w, to, C::CitiesCaptured), 1.0);
    }

    #[test]
    fn a_settlement_counts_by_its_centre() {
        use Count as C;
        let mut w = siege(&[building(20, 2, [10.0, 20.0])]);
        w.settlements.push(tgmap::Settlement {
            id: 21,
            template: "village".into(),
            owner: 2,
            centre: 20,
            structures: Vec::new(),
            walls: Vec::new(),
            layout: None,
        });
        w.start_score();
        assert_eq!(count(&w, 2, C::SettlementsOwned), 1.0);
        w.change_hands(0, 1);
        assert_eq!(count(&w, 2, C::SettlementsOwned), 0.0);
        assert_eq!(count(&w, 1, C::SettlementsOwned), 1.0);
        assert_eq!(count(&w, 2, C::SettlementsSurrendered), 1.0);
        assert_eq!(count(&w, 1, C::SettlementsCaptured), 1.0);
    }

    #[test]
    fn a_building_counts_as_built_once_finished_and_as_lost_once_destroyed() {
        use Count as C;
        let mut w = siege(&[building(20, 2, [10.0, 20.0])]);
        counts_as(&mut w, "house", built_as(BuildingKind::Defense));
        w.buildings[0].constructing = true;
        w.buildings[0].health = 1.0;
        w.start_score();
        assert_eq!(count(&w, 2, C::BuildingsOwned), 0.0);
        w.heal(crate::Target::Building(0), 1e6, None);
        assert_eq!(count(&w, 2, C::DefenseBuildingsBuilt), 1.0);
        assert_eq!(count(&w, 2, C::BuildingsOwned), 1.0);
        assert_eq!(w.favorite(2, Favorite::Building), Some(&thing("house")));
        w.buildings[0].fighter.destructible = true;
        w.buildings[0].struck = Some(struck(1, None, w.time));
        w.fall(0, None);
        assert_eq!(count(&w, 2, C::DefenseBuildingsLost), 1.0);
        assert_eq!(count(&w, 1, C::DefenseBuildingsKilled), 1.0);
        assert_eq!(count(&w, 2, C::BuildingsOwned), 0.0);
    }

    #[test]
    fn a_wall_is_no_favourite_building() {
        // `scoring#favourite-tallies`
        let mut w = siege(&[building(20, 2, [10.0, 20.0])]);
        let wall = CountedAs {
            wall: true,
            ..built_as(BuildingKind::Other)
        };
        counts_as(&mut w, "house", wall);
        w.score_built(0);
        assert_eq!(w.favorite(2, Favorite::Building), None);
    }

    #[test]
    fn an_unfinished_defence_building_destroyed_counts_nowhere() {
        use Count as C;
        for (kind, lost, counted) in [
            (BuildingKind::Defense, C::DefenseBuildingsLost, 0.0),
            (BuildingKind::Resource, C::ResourceBuildingsLost, 1.0),
        ] {
            let mut w = siege(&[building(20, 2, [10.0, 20.0])]);
            counts_as(&mut w, "house", built_as(kind));
            w.buildings[0].constructing = true;
            w.buildings[0].fighter.destructible = true;
            w.start_score();
            w.fall(0, None);
            assert_eq!(count(&w, 2, lost), counted);
        }
    }

    #[test]
    fn tech_buildings_count_the_time_theyre_held_and_the_most_held() {
        let mut w = headquarters();
        counts_as(&mut w, "house", built_as(BuildingKind::Tech));
        run(&mut w, 10.0);
        w.buildings[0].owner = 2;
        run(&mut w, 5.0);
        let time = Count::TechBuildingsPossessionTime;
        assert_eq!((count(&w, 1, time), count(&w, 2, time)), (10.0, 5.0));
        assert_eq!(count(&w, 1, Count::TechBuildingsMaxOwned), 1.0);
        assert_eq!(count(&w, 1, Count::TechBuildingsOwned), 0.0);
    }

    #[test]
    fn experience_counts_what_a_side_gains_and_what_it_pays() {
        use Count as C;
        let mut w = regiments();
        w.rules.experience_per_second = 1.0;
        let reveal = tgdata::Operation::Reveal { seconds: 1.0 };
        w.rules.operations.insert("scan".into(), reveal);
        w.lead(
            1,
            5.0,
            Some(12.0),
            vec![SpecialOp::new("scan".into(), 5.0, 0.0)],
        );
        let scan = Command::Operate {
            operation: 0,
            at: [0.0, 0.0],
            on: None,
        };
        w.apply(1, scan).unwrap();
        assert_eq!(count(&w, 1, C::ExperienceSpent), 5.0);
        assert_eq!(count(&w, 1, C::FactionAbilitiesUsed), 1.0);
        // What it starts with isn't gained, but what's past the most it
        // can hold is.
        run(&mut w, 20.0);
        assert_eq!(count(&w, 1, C::ExperienceGained), 20.0);
    }

    /// [`economy`], with statistics of money's production and rate and a
    /// score of twice the one and the other.
    fn scored() -> World {
        let mut w = economy();
        let money = Id::from("money");
        let production = Statistic::Production(money.clone());
        let rate = Statistic::Rate(money);
        let score = Statistic::Score(Score {
            ids: "score".into(),
            terms: vec![(production.clone(), 2.0), (rate.clone(), 1.0)],
        });
        w.rules.statistics = vec![
            ("money_production".into(), production),
            ("money_rate".into(), rate),
            ("score".into(), score),
        ];
        w
    }

    fn of(w: &World, i: usize) -> f32 {
        let statistic = w.rules.statistics[i].1.clone();
        w.statistic(1, &statistic).unwrap()
    }

    #[test]
    fn scores_stand_as_last_recorded_each_minute() {
        let mut w = scored();
        run(&mut w, 30.0);
        // 25 a minute, of which the score is yet to see any.
        let rate = of(&w, 1);
        assert!((of(&w, 0) - 12.5).abs() < 0.01);
        assert_eq!(of(&w, 2), rate);
        run(&mut w, 31.0);
        assert!((of(&w, 2) - (50.0 + rate)).abs() < 0.1);
        assert_eq!(w.recordings(1).len(), 2);
    }

    #[test]
    fn statistics_are_recorded_as_the_match_is_left_not_as_its_decided() {
        let mut w = scored();
        run(&mut w, 30.0);
        w.over = true;
        run(&mut w, 1.0);
        assert_eq!(w.recordings(1).len(), 1);
        w.record_leaving();
        assert_eq!(w.recordings(1).len(), 2);
        assert!((of(&w, 2) - (2.0 * of(&w, 0) + of(&w, 1))).abs() < 0.1);
    }

    #[test]
    fn a_limit_is_recorded_as_whats_provided_and_whats_used() {
        let mut w = economy();
        let house = w.rules.economies.get_mut(&Id::from("house")).unwrap();
        house.production.set("building_limit_provided", 30.0);
        w.rules.statistics = ["building_limit_provided", "building_limit_consumed"]
            .map(|r| (Id::from(r), Statistic::Rate(r.into())))
            .to_vec();
        w.start_score();
        let recorded = &w.recordings(1)[0];
        // Cut to the most there can be.
        let values: Vec<f32> = recorded.iter().map(|&(_, v)| v).collect();
        assert_eq!(values, [20.0, 1.0]);
    }
}
