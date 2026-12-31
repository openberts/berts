//! Stepping through a side's things one at a time, as Tab does: the order
//! they come in and the sorts they fall into ([selection#tab-sorts]).
//!
//! [selection#tab-sorts]: ../../../docs/spec/selection.toml

use std::collections::HashMap;

use crate::targets::Thing;
use crate::{Ledger, Piece, Target, World};

/// Added to an id to place it after everything the map stores.
const AFTER_STORED: u64 = 1 << 32;

/// Something stepping can select.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Piece(Piece),
    /// By its id.
    Flare(u32),
}

/// What a thing's for, in the order it's tried: the first that fits is its
/// sort.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Hq,
    Attached,
    Regiment,
    City,
    Centre,
    Wall,
    Structure,
    Site,
    Resource,
    Capturable,
    Garrison,
    Recruiter,
    Supplier,
    Defender,
    Building,
    Flare,
    Deployer,
}

/// One of a side's things: what selecting it selects, where it is, and
/// where it comes in the side's order.
struct Entry {
    stop: Stop,
    at: [f32; 2],
    joined: u64,
}

impl World {
    /// When the thing with id `id` joined its side, for putting a side's
    /// things in order: more for a later one ([selection#side-order]).
    ///
    /// [selection#side-order]: ../../../docs/spec/selection.toml
    pub(crate) fn joined(&self, id: u32) -> u64 {
        // Ids are given out in the order things are made.
        let made = || AFTER_STORED + u64::from(id);
        self.joins.get(&id).copied().unwrap_or_else(made)
    }

    /// When the organization at `r` joined its side, as [`World::joined`].
    pub fn organization_joined(&self, r: usize) -> u64 {
        self.joined(self.organizations[r].id)
    }

    /// Has the thing with id `id` join its side now, as one that's changed
    /// sides, taken another's place or only now come onto the map does.
    pub(crate) fn join_side(&mut self, id: u32) {
        let now = AFTER_STORED + u64::from(self.take_ids(1));
        self.joins.insert(id, now);
    }

    /// Has what the map stores join in the order it stores it.
    pub(crate) fn join_as_stored(&mut self, map: &map::Map) {
        let stored = (map.things.iter()).flat_map(|t| std::iter::once(t).chain(t.members()));
        // Twice as far apart as they are, to leave room between them.
        let places: HashMap<u32, u64> = (stored.zip(1..))
            .map(|(t, place)| (t.head.id, 2 * place))
            .collect();
        let organizations = self.organizations.iter().map(|o| o.id);
        let within = self
            .buildings
            .iter()
            .filter_map(|b| b.organization.as_ref());
        let ids = organizations
            .chain(within.map(|o| o.id))
            .chain(self.units.iter().map(|u| u.id))
            .chain(self.buildings.iter().map(|b| b.id));
        // A settlement is stored holding its centre, so just ahead of it.
        let settlements = (self.settlements.iter())
            .filter_map(|s| Some((s.id, places.get(&s.centre)?.saturating_sub(1))));
        self.joins = ids
            .filter_map(|id| Some((id, *places.get(&id)?)))
            .chain(settlements)
            .collect();
    }

    /// What stepping on from `selected`, or `back`, selects for `player`,
    /// and where to look: their next thing of its sort, or `None` where
    /// there's no other ([selection#tab-same-sort]). With nothing selected
    /// it's one of those with no sort ([selection#tab-nothing-selected]).
    /// Those that `skip` says can't be selected are passed over.
    ///
    /// [selection#tab-same-sort]: ../../../docs/spec/selection.toml
    /// [selection#tab-nothing-selected]: ../../../docs/spec/selection.toml
    pub fn step_on(
        &self,
        player: u32,
        selected: Option<Stop>,
        back: bool,
        skip: impl Fn(Stop) -> bool,
    ) -> Option<(Stop, [f32; 2])> {
        let sort = selected.and_then(|s| self.sort_of(s));
        let mut entries = match sort {
            Some(sort) => self.sorted(player, sort),
            None => self.unsorted(player),
        };
        entries.retain(|e| !skip(e.stop));
        entries.sort_by_key(|e| std::cmp::Reverse(e.joined));
        // Someone else's thing has no place in the player's order
        // ([selection#tab-someone-elses]).
        //
        // [selection#tab-someone-elses]: ../../../docs/spec/selection.toml
        let from = (selected.filter(|&s| self.stop_owner(s) == Some(player)))
            .and_then(|s| self.stop_joined(s));
        let next = match back {
            false => (entries.iter())
                .find(|e| from.is_some_and(|from| e.joined < from))
                .or(entries.first()),
            true => (entries.iter())
                .rfind(|e| from.is_some_and(|from| e.joined > from))
                .or(entries.last()),
        };
        next.filter(|e| from != Some(e.joined))
            .map(|e| (e.stop, e.at))
    }

    fn stop_owner(&self, stop: Stop) -> Option<u32> {
        match stop {
            Stop::Piece(piece) => Some(self.piece_owner(piece)),
            Stop::Flare(id) => self.flare(id).map(|f| f.owner),
        }
    }

    fn stop_joined(&self, stop: Stop) -> Option<u64> {
        let id = match stop {
            Stop::Piece(Piece::Organization(r)) => self.organizations[r].id,
            // An HQ keeps its regiment's place, packed or not.
            Stop::Piece(Piece::Building(b)) => self.hq_of(b).unwrap_or(self.buildings[b].id),
            Stop::Flare(id) => id,
        };
        Some(self.joined(id))
    }

    fn sort_of(&self, stop: Stop) -> Option<Sort> {
        match stop {
            Stop::Piece(Piece::Organization(r)) => self.organization_sort(r),
            Stop::Piece(Piece::Building(b)) => self.building_sort(b),
            Stop::Flare(_) => Some(Sort::Flare),
        }
    }

    fn organization_sort(&self, r: usize) -> Option<Sort> {
        if self.uncommanded_organization(r) {
            return None;
        }
        let organization = &self.organizations[r];
        if !self.lone(r) {
            let logistics = self.logistics_of(&organization.template);
            return Some(match organization.hq {
                _ if logistics.is_some_and(|l| l.attachments.is_some()) => Sort::Hq,
                Some(_) => Sort::Attached,
                None => Sort::Regiment,
            });
        }
        let purpose = self.purpose_of(&organization.template);
        let earns = || earns(&self.organization_ledger(r));
        common_sort(purpose, earns).or(purpose.deploys.then_some(Sort::Deployer))
    }

    fn building_sort(&self, b: usize) -> Option<Sort> {
        if self.uncommanded(b) {
            return None;
        }
        let building = &self.buildings[b];
        if self.hq_of(b).is_some() {
            return Some(Sort::Hq);
        }
        if building.zone.is_some_and(|zone| zone > 0.0) {
            return Some(Sort::City);
        }
        if let Some(s) = self.home_settlement(b) {
            let settlement = &self.settlements[s];
            return Some(match settlement.centre == building.id {
                true => Sort::Centre,
                false if settlement.walls.contains(&Some(building.id)) => Sort::Wall,
                false => Sort::Structure,
            });
        }
        if building.constructing {
            return Some(Sort::Site);
        }
        let purpose = self.purpose_of(&building.template);
        let of_city = self.city_of(b).is_some();
        if purpose.stands_on && !purpose.garrisons {
            return Some(Sort::Resource);
        }
        if building.fighter.capturable && !of_city {
            return Some(Sort::Capturable);
        }
        if purpose.garrisons {
            return Some(Sort::Garrison);
        }
        common_sort(purpose, || earns(&self.building_ledger(b)))
            .or((purpose.constructs && !of_city).then_some(Sort::Building))
            .or(purpose.deploys.then_some(Sort::Deployer))
    }

    fn purpose_of(&self, template: &data::Id) -> data::Purpose {
        self.rules
            .purposes
            .get(template)
            .copied()
            .unwrap_or_default()
    }

    /// `player`'s things of `sort`, in no order.
    fn sorted(&self, player: u32, sort: Sort) -> Vec<Entry> {
        let mut out = Vec::new();
        if sort == Sort::Flare {
            let flares = self.flares.iter().filter(|f| f.owner == player);
            out.extend(flares.map(|f| Entry {
                stop: Stop::Flare(f.id),
                at: self.flare_position(f),
                joined: self.joined(f.id),
            }));
            return out;
        }
        let organizations = self.own_organizations(player);
        let buildings = self.own_buildings(player);
        let pieces = organizations
            .map(Piece::Organization)
            .chain(buildings.map(Piece::Building));
        for piece in pieces {
            let stop = Stop::Piece(piece);
            if self.sort_of(stop) == Some(sort) {
                out.extend(self.stop_joined(stop).map(|joined| Entry {
                    stop,
                    at: self.looked_at(piece),
                    joined,
                }));
            }
        }
        out
    }

    /// `player`'s things with no sort, in no order: above all the units in
    /// regiments, each of which selects its regiment.
    fn unsorted(&self, player: u32) -> Vec<Entry> {
        let mut out = Vec::new();
        for r in self.own_organizations(player) {
            if self.organization_sort(r).is_none() {
                out.push(Entry {
                    stop: Stop::Piece(Piece::Organization(r)),
                    at: self.leader_position(r),
                    joined: self.organization_joined(r),
                });
            }
        }
        for (r, organization) in self.organizations.iter().enumerate() {
            if organization.owner != player || self.lone(r) {
                continue;
            }
            let building = organization.unpacked_into;
            let stop = match building.filter(|&b| !self.buildings[b].gone()) {
                Some(b) => Stop::Piece(Piece::Building(b)),
                None => Stop::Piece(Piece::Organization(r)),
            };
            for &u in &organization.units {
                if self.units[u].alive() && self.can_be_picked(Target::Unit(u)) {
                    out.push(Entry {
                        stop,
                        at: self.units[u].position,
                        joined: self.joined(self.units[u].id),
                    });
                }
            }
        }
        for b in self.own_buildings(player) {
            // An unpacked HQ is a member of its regiment, and a city's part
            // with no sort is never a stop.
            let bare = self.building_sort(b).is_none() && self.city_of(b).is_none();
            if bare || self.hq_of(b).is_some() {
                out.push(Entry {
                    stop: Stop::Piece(Piece::Building(b)),
                    at: self.buildings[b].position,
                    joined: self.joined(self.buildings[b].id),
                });
            }
        }
        for (s, settlement) in self.settlements.iter().enumerate() {
            if settlement.owner == player
                && let Some(b) = self.centre_of(s)
            {
                out.push(Entry {
                    stop: Stop::Piece(Piece::Building(b)),
                    at: self.buildings[b].position,
                    joined: self.joined(settlement.id),
                });
            }
        }
        out
    }

    /// `player`'s organizations that can be picked, but for those standing
    /// unpacked, which their buildings are picked for.
    fn own_organizations(&self, player: u32) -> impl Iterator<Item = usize> + '_ {
        (0..self.organizations.len()).filter(move |&r| {
            let organization = &self.organizations[r];
            let unpacked = organization.unpacked_into;
            organization.owner == player
                && unpacked.is_none_or(|b| self.buildings[b].gone())
                && organization.units.iter().any(|&u| self.units[u].alive())
                && (!self.lone(r) || self.can_be_picked(Target::Unit(organization.units[0])))
        })
    }

    fn own_buildings(&self, player: u32) -> impl Iterator<Item = usize> + '_ {
        (0..self.buildings.len()).filter(move |&b| {
            let building = &self.buildings[b];
            building.owner == player && !building.gone() && self.can_be_picked(Target::Building(b))
        })
    }

    /// Whether `t` is `targetable`, as what can be stepped to is
    /// ([selection#tab-passed-over]).
    ///
    /// [selection#tab-passed-over]: ../../../docs/spec/selection.toml
    fn can_be_picked(&self, t: Target) -> bool {
        self.fighter(t).is_some_and(|f| f.targetable)
    }

    fn looked_at(&self, piece: Piece) -> [f32; 2] {
        match piece {
            Piece::Organization(r) => self.leader_position(r),
            Piece::Building(b) => self.buildings[b].position,
        }
    }

    /// Has `t`, just come over to another side, join it now, with what it
    /// brings.
    pub(crate) fn join_new_side(&mut self, t: Thing) {
        let ids: Vec<u32> = match t {
            Thing::Organization(r) => {
                let organization = &self.organizations[r];
                let units = organization.units.iter().map(|&u| self.units[u].id);
                std::iter::once(organization.id).chain(units).collect()
            }
            Thing::Building(b) => {
                let own = self.buildings[b].id;
                (self.hq_of(b).into_iter()).chain([own]).collect()
            }
            Thing::Unit(_) | Thing::Prop(_) => Vec::new(),
        };
        for id in ids {
            self.join_side(id);
        }
    }
}

/// The sort of a building or lone unit by what `purpose` its template has,
/// for the sorts both can be of, given whether it `earns`.
fn common_sort(purpose: data::Purpose, earns: impl Fn() -> bool) -> Option<Sort> {
    if purpose.recruits {
        Some(Sort::Recruiter)
    } else if purpose.supplies || earns() {
        Some(Sort::Supplier)
    } else {
        purpose.defends.then_some(Sort::Defender)
    }
}

fn earns(ledger: &Ledger) -> bool {
    ledger.production.iter().any(|(_, amount)| amount > 0.0)
}

#[cfg(test)]
mod tests {
    use data::{Id, Purpose};

    use super::*;
    use crate::testing::*;

    fn organization(r: usize) -> Stop {
        Stop::Piece(Piece::Organization(r))
    }

    fn building_stop(b: usize) -> Stop {
        Stop::Piece(Piece::Building(b))
    }

    /// What Tab selects for player 1.
    fn on(w: &World, from: impl Into<Option<Stop>>) -> Option<Stop> {
        Some(w.step_on(1, from.into(), false, |_| false)?.0)
    }

    /// What Shift-Tab does.
    fn back(w: &World, from: impl Into<Option<Stop>>) -> Option<Stop> {
        Some(w.step_on(1, from.into(), true, |_| false)?.0)
    }

    fn purpose(w: &mut World, template: &str, purpose: Purpose) {
        w.rules.purposes.insert(Id::from(template), purpose);
    }

    /// Three regiments of player 1's and one of player 2's.
    fn regiments() -> World {
        battle(&[1, 1, 1, 2], vec![soldier(Vec::new()); 4], at_war())
    }

    /// Player 1's buildings of `templates`, 10 apart, whose templates are
    /// for `purposes`.
    fn buildings(kinds: &[(&str, Purpose)]) -> World {
        let made: Vec<_> = (kinds.iter().enumerate())
            .map(|(i, (t, _))| {
                let at = [30.0, 5.0 + 10.0 * i as f32];
                map::Building {
                    template: Id::from(*t),
                    ..building(100 + i as u32, 1, at)
                }
            })
            .collect();
        let mut w = with_buildings(open_ground(), &made);
        for &(t, p) in kinds {
            purpose(&mut w, t, p);
        }
        w
    }

    #[test]
    fn steps_go_newest_first_and_wrap_round() {
        // `selection#side-order`
        let w = regiments();
        assert_eq!(on(&w, organization(2)), Some(organization(1)));
        assert_eq!(on(&w, organization(0)), Some(organization(2)));
        assert_eq!(back(&w, organization(0)), Some(organization(1)));
        assert_eq!(back(&w, organization(2)), Some(organization(0)));
    }

    #[test]
    fn the_only_one_of_its_sort_steps_nowhere() {
        // `selection#tab-same-sort`
        let mut w = regiments();
        w.organizations[1].hq = Some(900);
        assert_eq!(on(&w, organization(1)), None);
        assert_eq!(back(&w, organization(1)), None);
        // The detached are another sort.
        assert_eq!(on(&w, organization(2)), Some(organization(0)));
    }

    #[test]
    fn someone_elses_steps_to_the_ends_of_the_players_own() {
        // `selection#tab-someone-elses`
        let mut w = regiments();
        assert_eq!(on(&w, organization(3)), Some(organization(2)));
        assert_eq!(back(&w, organization(3)), Some(organization(0)));
        w.destroy(1);
        w.destroy(2);
        assert_eq!(on(&w, organization(3)), Some(organization(0)));
        w.destroy(0);
        assert_eq!(on(&w, organization(3)), None);
    }

    #[test]
    fn nothing_selected_steps_to_the_ends_of_the_units_in_regiments() {
        // `selection#tab-nothing-selected`
        let mut w = regiments();
        w.units[2].position = [3.0, 4.0];
        let newest = w.step_on(1, None, false, |_| false);
        assert_eq!(newest, Some((organization(2), [3.0, 4.0])));
        assert_eq!(back(&w, None), Some(organization(0)));
        // One left out by the caller is passed over.
        let skipped = w.step_on(1, None, false, |s| s == organization(2));
        assert_eq!(skipped.map(|(s, _)| s), Some(organization(1)));
    }

    #[test]
    fn one_with_no_sort_steps_from_its_own_place() {
        // `selection#tab-nothing-selected`
        let mut w = regiments();
        w.organizations[1].uncommanded = true;
        assert_eq!(on(&w, organization(2)), Some(organization(0)));
        assert_eq!(on(&w, organization(1)), Some(organization(0)));
    }

    #[test]
    fn what_changes_sides_joins_as_the_newest() {
        // `selection#side-order`
        let mut w = regiments();
        w.change_side(3, 1);
        assert_eq!(on(&w, organization(0)), Some(organization(3)));
        w.change_side(0, 2);
        w.change_side(0, 1);
        assert_eq!(on(&w, organization(1)), Some(organization(0)));
        assert_eq!(on(&w, organization(0)), Some(organization(3)));
    }

    #[test]
    fn what_isnt_targetable_is_passed_over() {
        // `selection#tab-passed-over`
        let bunker = Purpose {
            defends: true,
            ..Default::default()
        };
        let mut w = buildings(&[("a", bunker), ("b", bunker), ("c", bunker)]);
        assert_eq!(on(&w, building_stop(2)), Some(building_stop(1)));
        w.buildings[1].fighter.targetable = false;
        assert_eq!(on(&w, building_stop(2)), Some(building_stop(0)));
    }

    #[test]
    fn buildings_sort_by_the_first_purpose_that_fits() {
        // `selection#tab-sorts`
        let built = Purpose {
            constructs: true,
            ..Default::default()
        };
        let w = buildings(&[
            (
                "corps",
                Purpose {
                    recruits: true,
                    supplies: true,
                    ..built
                },
            ),
            (
                "depot",
                Purpose {
                    supplies: true,
                    deploys: true,
                    ..built
                },
            ),
            (
                "bunker",
                Purpose {
                    defends: true,
                    ..built
                },
            ),
            ("airfield", built),
            (
                "mine",
                Purpose {
                    stands_on: true,
                    ..built
                },
            ),
            (
                "fort",
                Purpose {
                    stands_on: true,
                    garrisons: true,
                    recruits: true,
                    ..built
                },
            ),
        ]);
        let sorts: Vec<_> = (0..6).map(|b| w.building_sort(b).unwrap()).collect();
        assert_eq!(
            sorts,
            [
                Sort::Recruiter,
                Sort::Supplier,
                Sort::Defender,
                Sort::Building,
                Sort::Resource,
                Sort::Garrison,
            ]
        );
        let mut w = w;
        w.buildings[3].constructing = true;
        assert_eq!(w.building_sort(3), Some(Sort::Site));
        w.buildings[5].fighter.capturable = true;
        assert_eq!(w.building_sort(5), Some(Sort::Capturable));
        w.buildings[2].uncommanded = true;
        assert_eq!(w.building_sort(2), None);
    }

    #[test]
    fn what_earns_sorts_with_what_supplies_while_it_does() {
        // `selection#tab-sorts`
        let built = Purpose {
            constructs: true,
            ..Default::default()
        };
        let mut w = buildings(&[("pool", built)]);
        assert_eq!(w.building_sort(0), Some(Sort::Building));
        let economy = data::Economy {
            production: amounts(&[("unit_limit_provided", 5.0)]),
            ..Default::default()
        };
        w.rules.economies.insert(Id::from("pool"), economy);
        assert_eq!(w.building_sort(0), Some(Sort::Supplier));
        w.buildings[0].state = crate::State::Disabled;
        assert_eq!(w.building_sort(0), Some(Sort::Building));
    }

    #[test]
    fn a_citys_part_is_a_stop_only_while_it_has_a_sort() {
        // `selection#tab-city-parts`
        let mut w = siege(&city());
        let house = w.buildings[1].template.clone();
        let built = Purpose {
            constructs: true,
            ..Default::default()
        };
        w.rules.purposes.insert(house.clone(), built);
        assert_eq!(w.building_sort(0), Some(Sort::City));
        assert_eq!(w.building_sort(1), None);
        let stops = |w: &World| {
            let entries = w.unsorted(2);
            entries.iter().any(|e| e.stop == building_stop(1))
        };
        assert!(!stops(&w));
        let economy = data::Economy {
            production: amounts(&[("money", 5.0)]),
            ..Default::default()
        };
        w.rules.economies.insert(house, economy);
        assert_eq!(w.building_sort(1), Some(Sort::Supplier));
    }

    #[test]
    fn a_lone_truck_and_its_building_join_afresh_as_they_change() {
        // `selection#side-order`
        let mut w = open_ground();
        let first = numbered_truck(&mut w, 20, 1, [10.0, 10.0]);
        numbered_truck(&mut w, 21, 1, [30.0, 10.0]);
        let stamp = w.joined(20);
        assert!(stamp < w.joined(21));
        order(&mut w, 1, unpack(first, [10.0, 20.0]));
        run_until(&mut w, 30.0, |w| !w.buildings.is_empty());
        assert_eq!(w.buildings[0].id, 20);
        assert!(w.joined(20) > w.joined(21));
    }

    #[test]
    fn an_hq_keeps_its_place_unpacked() {
        // `selection#side-order`, `selection#tab-sorts`
        let mut w = regiments();
        let logistics = data::Logistics {
            supply_used: false,
            detached: false,
            shortfall_damage: 0.0,
            attachments: Some(4),
            recruit_full: false,
        };
        let hq = w.organizations[0].template.clone();
        w.rules.logistics.insert(hq, logistics);
        let stamp = w.organization_joined(0);
        assert_eq!(w.organization_sort(0), Some(Sort::Hq));
        w.buildings = with_buildings(open_ground(), &[building(500, 1, [30.0, 30.0])]).buildings;
        w.buildings[0].unpacked_from = Some(0);
        w.organizations[0].unpacked_into = Some(0);
        assert_eq!(w.building_sort(0), Some(Sort::Hq));
        assert_eq!(w.stop_joined(building_stop(0)), Some(stamp));
        // It stands for its regiment, which is no stop of its own.
        let stops: Vec<_> = (w.sorted(1, Sort::Hq).iter()).map(|e| e.stop).collect();
        assert!(stops.contains(&building_stop(0)));
        assert!(!stops.contains(&organization(0)));
    }
}
