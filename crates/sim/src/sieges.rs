//! Attacks on what belongs to a settlement: "Attack orders" in
//! `docs/spec/combat.toml`, from its settlement sieges on.

use std::collections::BTreeMap;

use map::Tile;

use crate::hash::digest;
use crate::{Order, Piece, Relation, Target, World, bounding_radius, distance, path};

/// How an attack on what belongs to a settlement is going.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Siege {
    /// The settlement's id.
    settlement: u32,
    /// Whether it's near enough to go for its target, rather than only
    /// walking towards the settlement.
    near: bool,
    /// The ids of the pieces of wall in its way, in the order it takes
    /// them on.
    walls: Vec<u32>,
    /// When they were last worked out, if they have been since it came near
    /// or last fought.
    listed: Option<f32>,
    /// The leader's route then, last waypoint first.
    route: Vec<[f32; 2]>,
}

digest!(Siege {
    settlement,
    near,
    walls,
    listed,
    route
});

impl Siege {
    pub(crate) fn far(&self) -> bool {
        !self.near
    }

    /// Has the walls in its way worked out again.
    pub(crate) fn look_again(&mut self) {
        self.listed = None;
    }
}

impl World {
    /// The settlement `enemy`, or its one unit `quarry`, belongs to as a
    /// target ([combat#besieged-settlement]).
    ///
    /// [combat#besieged-settlement]: ../../../docs/spec/combat.toml
    fn settlement_of_target(&self, enemy: Piece, quarry: Option<usize>) -> Option<usize> {
        let holding = |id: u32| {
            (self.settlements.iter()).position(|s| s.centre == id || s.structures.contains(&id))
        };
        let (own, at) = match enemy {
            Piece::Building(b) => {
                let building = &self.buildings[b];
                if self.rules.zones.wall_pieces.contains(&building.template) {
                    return None;
                }
                (holding(building.id), building.position)
            }
            Piece::Organization(e) => {
                let organization = &self.organizations[e];
                let home = organization.housed.filter(|h| h.belongs);
                let at = quarry.map_or(organization.banner.at, |u| self.units[u].position);
                (home.and_then(|h| holding(h.home)), at)
            }
        };
        own.or_else(|| {
            (0..self.settlements.len()).find(|&s| {
                let walls = self.rules.zones.walls.get(&self.settlements[s].template);
                let centre = self.centre_of(s).map(|c| self.buildings[c].position);
                walls.zip(centre).is_some_and(|(w, c)| w.enclose(c, at))
            })
        })
    }

    /// The settlement the attack of the organization at `r` besieges, if
    /// it's a siege ([combat#settlement-siege]), and whether it's near
    /// ([combat#siege-approach]).
    ///
    /// [combat#settlement-siege]: ../../../docs/spec/combat.toml
    /// [combat#siege-approach]: ../../../docs/spec/combat.toml
    fn besieged_by(&self, r: usize) -> Option<(usize, bool)> {
        let organization = &self.organizations[r];
        let Order::Pursue(enemy) = organization.order else {
            return None;
        };
        if self.settlements.is_empty()
            || organization.task.guard.is_some()
            || organization.chasing()
            || self.lone(r)
        {
            return None;
        }
        let s = self.settlement_of_target(enemy, organization.task.quarry)?;
        let centre = self.buildings[self.centre_of(s)?].position;
        let owner = self.settlements[s].owner;
        if self.sides.relation(organization.owner, owner) != Relation::Enemy {
            return None;
        }
        let far = self.rules.siege_distance + self.rules.zones.radius;
        Some((s, distance(organization.banner.at, centre) < far))
    }

    /// Judges afresh whether the attack of the organization at `r` is a
    /// siege, and how near it is. Returns whether that's changed where it
    /// should be going.
    pub(crate) fn judge_siege(&mut self, r: usize) -> bool {
        let now = (self.besieged_by(r)).map(|(s, near)| (self.settlements[s].id, near));
        let siege = &mut self.organizations[r].task.siege;
        if siege.as_ref().map(|s| (s.settlement, s.near)) == now {
            return false;
        }
        *siege = now.map(|(settlement, near)| Siege {
            settlement,
            near,
            walls: Vec::new(),
            listed: None,
            route: Vec::new(),
        });
        true
    }

    /// The settlement the organization at `r` is besieging from near by.
    pub(crate) fn besieging(&self, r: usize) -> Option<(&Siege, usize)> {
        let siege = (self.organizations[r].task.siege.as_ref()).filter(|s| s.near)?;
        let s = (self.settlements.iter()).position(|s| s.id == siege.settlement)?;
        Some((siege, s))
    }

    /// Where the organization at `r` heads on its way to a siege: the
    /// settlement's centre, till it's near.
    pub(crate) fn siege_approach(&self, r: usize) -> Option<[f32; 2]> {
        let siege = (self.organizations[r].task.siege.as_ref()).filter(|s| s.far())?;
        let s = (self.settlements.iter()).position(|s| s.id == siege.settlement)?;
        Some(self.buildings[self.centre_of(s)?].position)
    }

    /// The building `id` is, while it stands.
    fn wall_up(&self, id: u32) -> Option<usize> {
        (self.buildings.iter()).position(|b| b.id == id && !b.gone())
    }

    /// Whether any of the walls in the way of the organization at `r` is
    /// still on the map, a wreck included ([combat#siege-fighting-walls]).
    ///
    /// [combat#siege-fighting-walls]: ../../../docs/spec/combat.toml
    pub(crate) fn walls_in_way(&self, r: usize) -> bool {
        let there = |id| {
            let wall = self.buildings.iter().position(|b| b.id == id);
            wall.is_some_and(|b| self.building_on_map(b))
        };
        (self.besieging(r)).is_some_and(|(siege, _)| siege.walls.iter().any(|&id| there(id)))
    }

    /// Whether the building at `b` is one the organization at `r` engages
    /// only when an attack order names it, or for a wall when it's in its
    /// siege's way, and neither holds ([combat#engageable-enemies]).
    ///
    /// [combat#engageable-enemies]: ../../../docs/spec/combat.toml
    pub(crate) fn left_unasked(&self, r: usize, b: usize) -> bool {
        if !self.in_settlement(b) || self.settlement_of(b).is_some() {
            return false;
        }
        let named = self.organizations[r].order == Order::Pursue(Piece::Building(b));
        !named && !self.walls_to_take(r).contains(&b)
    }

    /// Whether a unit of the organization at `r` leaves the wall piece `t`
    /// alone: it isn't what it was ordered to attack or is engaged with, as
    /// it still is given another order, and there are none in a siege's way.
    pub(crate) fn passes_over_wall(&self, r: usize, t: Target) -> bool {
        let Target::Building(b) = t else {
            return false;
        };
        (self.rules.zones.wall_pieces).contains(&self.buildings[b].template)
            && !self.ordered_to_attack(r, t)
            && !self.engaged_with(r, t)
            && !self.walls_in_way(r)
    }

    /// The walls the organization at `r` may engage to clear its way, by
    /// index into [`World::buildings`]: none once one of those in its way
    /// has fallen, until they're worked out again.
    fn walls_to_take(&self, r: usize) -> Vec<usize> {
        (self.besieging(r))
            .and_then(|(siege, _)| siege.walls.iter().map(|&id| self.wall_up(id)).collect())
            .unwrap_or_default()
    }

    /// The wall the organization at `r` takes on next: the first in its way
    /// that's within its reach ([combat#siege-walls-in-way]).
    ///
    /// [combat#siege-walls-in-way]: ../../../docs/spec/combat.toml
    pub(crate) fn wall_to_engage(&mut self, r: usize) -> Option<usize> {
        self.look_for_walls(r);
        let organization = &self.organizations[r];
        let control = organization.control(&self.rules.guard_rules);
        let own = (self.triggers.organization_soft.get(&organization.template))
            .map_or(0.0, |&soft| bounding_radius(soft));
        let (at, zone) = (organization.banner.at, self.control_zone(r));
        self.walls_to_take(r).into_iter().find(|&b| {
            let building = &self.buildings[b];
            let reach = control + own + bounding_radius(building.fighter.soft);
            distance(at, building.position) <= reach
                && self.in_zone(&zone, Target::Building(b))
                && self.can_engage(r, Piece::Building(b))
        })
    }

    /// Works out which walls are in the way of the organization at `r`, if
    /// it's time to and it has its route.
    fn look_for_walls(&mut self, r: usize) {
        let Some((siege, s)) = self.besieging(r) else {
            return;
        };
        let Some(leader) = self.leader_unit(r) else {
            return;
        };
        let organization = &self.organizations[r];
        let route = &self.units[leader].course.path;
        if organization.task.pending.is_some() || route.is_empty() {
            return;
        }
        let refresh = self.rules.siege_refresh_seconds;
        // What's left of the same route is no change to it.
        let changed = !siege.route.starts_with(route);
        if (siege.listed).is_some_and(|then| !changed || self.time - then <= refresh) {
            return;
        }
        let (route, now) = (route.clone(), self.time);
        let walls = self.walls_along(s, self.units[leader].position, &route);
        if let Some(siege) = &mut self.organizations[r].task.siege {
            (siege.walls, siege.route, siege.listed) = (walls, route, Some(now));
        }
    }

    /// The piece up at a wall place of the settlement at `s`, a site
    /// included.
    fn piece_up(&self, s: usize, place: usize) -> Option<usize> {
        (self.wall_there(s, place)).filter(|&b| !self.buildings[b].gone())
    }

    /// The segments or gates next to a wall place of the settlement at `s`,
    /// back round the ring and on, wrecks included, by index into
    /// [`World::buildings`]. It looks past one corner that's up.
    fn beside_place(&self, s: usize, place: usize) -> [Option<usize>; 2] {
        let count = self.settlements[s].walls.len();
        [count - 1, 1].map(|step| {
            let mut next = (place + step) % count;
            if self.is_corner(s, next) {
                self.piece_up(s, next)?;
                next = (next + step) % count;
            }
            let other = next != place && !self.is_corner(s, next);
            self.wall_there(s, next).filter(|_| other)
        })
    }

    /// The ids of the pieces of the settlement at `s`'s wall in the way of
    /// one going from `from` by `route`, last waypoint first, in the order
    /// it takes them on ([combat#siege-walls-in-way]).
    ///
    /// [combat#siege-walls-in-way]: ../../../docs/spec/combat.toml
    fn walls_along(&self, s: usize, from: [f32; 2], route: &[[f32; 2]]) -> Vec<u32> {
        let count = self.settlements[s].walls.len();
        let targetable = |&b: &usize| self.buildings[b].fighter.targetable;
        let up: Vec<(usize, usize)> = (0..count)
            .filter_map(|p| Some((p, self.piece_up(s, p).filter(targetable)?)))
            .collect();
        let mut crossed: Vec<(usize, usize)> = Vec::new();
        let mut from = from;
        for &to in route.iter().rev() {
            for tile in path::tiles_along(from, to) {
                for &(place, b) in &up {
                    let obstacle = self.buildings[b].obstacle.as_ref();
                    if obstacle.is_some_and(|o| o.covers(tile)) && !crossed.contains(&(place, b)) {
                        crossed.push((place, b));
                    }
                }
            }
            from = to;
        }
        // Beside a gap, the wall's open there already.
        let held = |place: usize| self.wall_there(s, place % count).is_some();
        crossed.retain(|&(p, _)| held(p + count - 1) && held(p + 1));
        let mut walls: Vec<usize> = crossed.iter().map(|&(_, b)| b).collect();
        for (place, _) in crossed {
            let [back, on] = self.beside_place(s, place);
            for beside in [on, back].into_iter().flatten() {
                if !walls.contains(&beside) {
                    walls.insert(0, beside);
                }
            }
        }
        walls.into_iter().map(|b| self.buildings[b].id).collect()
    }

    /// The walls the unit at `u` plans its regiment's route through, by
    /// index into [`World::buildings`]: those its regiment is besieging,
    /// while it's not fighting ([movement#route-wall-cost]).
    ///
    /// [movement#route-wall-cost]: ../../../docs/spec/movement.toml
    pub(crate) fn walls_planned_through(&self, u: usize) -> Vec<usize> {
        let r = self.units[u].organization;
        let leads = self.units[u].errand.is_none()
            && self.organizations[r].engaged.is_empty()
            && self.leader_unit(r) == Some(u);
        let Some((_, s)) = self.besieging(r).filter(|_| leads) else {
            return Vec::new();
        };
        (0..self.settlements[s].walls.len())
            .filter_map(|p| self.piece_up(s, p))
            .collect()
    }

    /// What stepping onto each tile of `walls` multiplies a route's cost
    /// by, less the 1 it costs anyway, with which piece is on it.
    pub(crate) fn wall_costs(&self, walls: &[usize]) -> BTreeMap<Tile, (usize, f32)> {
        let mut costs = BTreeMap::new();
        for &b in walls {
            let building = &self.buildings[b];
            let Some(o) = &building.obstacle else {
                continue;
            };
            let share = building.health / self.building_max_health(b);
            let more = (self.rules.wall_cost - 1.0) * share;
            for tile in o.footprint().filter(|&t| o.covers(t)) {
                costs.entry(tile).or_insert((b, more));
            }
        }
        costs
    }

    /// The pieces of wall up beside the one at `b`, by index into
    /// [`World::buildings`], and the share each takes of what hurts it
    /// ([settlements#wall-damage-shared]).
    ///
    /// [settlements#wall-damage-shared]: ../../../docs/spec/settlements.toml
    pub(crate) fn walls_sharing(&self, b: usize) -> Vec<(usize, f32)> {
        let building = &self.buildings[b];
        if !(self.rules.zones.wall_pieces).contains(&building.template) {
            return Vec::new();
        }
        let id = Some(building.id);
        let place = (self.settlements.iter().enumerate())
            .find_map(|(s, t)| Some((s, t.walls.iter().position(|&w| w == id)?)));
        let Some((s, place)) = place else {
            return Vec::new();
        };
        let plan = self.rules.zones.plans.get(&self.settlements[s].template);
        let Some(share) = plan.map(|p| p.spread).filter(|&s| s > 0.0) else {
            return Vec::new();
        };
        let mut beside: Vec<usize> = (self.beside_place(s, place).into_iter())
            .flatten()
            .filter(|&o| self.buildings[o].standing())
            .collect();
        beside.dedup();
        beside.into_iter().map(|o| (o, share)).collect()
    }
}

#[cfg(test)]
mod tests {
    use data::{Damage, Id, Shape, WallPiece, WallPlace};

    use super::*;
    use crate::testing::{building_of, order, run, run_until, siege, with_buildings};
    use crate::{Command, State};

    /// The building each scene puts up first.
    const HALL: usize = 0;
    const MILL: usize = 1;
    /// The places of the wall's south side, west to east, between corners
    /// at 0 and 4.
    const SOUTH: [usize; 3] = [1, 2, 3];
    const CENTRE: [f32; 2] = [40.0, 50.0];

    /// The building at a wall place.
    fn at(place: usize) -> usize {
        place + 2
    }

    /// Player 1's rifleman at 40,10 and player 2's hall to the north, in a
    /// square of walls 24 across with its mill, each side a corner and then
    /// three segments, round from the south-west.
    fn town() -> World {
        let segment = |width, height| Shape::Rect { width, height };
        let mut places = Vec::new();
        for way in [[1.0, 0.0], [0.0, 1.0], [-1.0, 0.0], [0.0, -1.0_f32]] {
            // Along the side, from its corner; out from the centre is to
            // the right of that.
            let place = |along: f32| {
                let [x, y] = way;
                [x * along + y * 12.0, y * along - x * 12.0]
            };
            places.push((WallPiece::Corner, place(-12.0), segment(4.0, 4.0)));
            for along in [-7.0, 0.0, 7.0] {
                let shape = match way[0] == 0.0 {
                    true => segment(2.0, 7.0),
                    false => segment(7.0, 2.0),
                };
                places.push((WallPiece::Segment, place(along), shape));
            }
        }
        let mut buildings = vec![
            building_of("hall", 50, 2, CENTRE),
            building_of("mill", 51, 2, [47.0, 57.0]),
        ];
        for (i, &(piece, [x, y], shape)) in places.iter().enumerate() {
            let template = match piece {
                WallPiece::Corner => "tower",
                _ => "wall",
            };
            let spot = [CENTRE[0] + x, CENTRE[1] + y];
            let mut b = building_of(template, 100 + i as u32, 2, spot);
            (b.fighter.soft, b.fighter.target) = (shape, shape);
            b.fighter.targetable = piece != WallPiece::Corner;
            let o = b.obstacle.as_mut().unwrap();
            (o.shape, o.soft) = (shape, shape);
            buildings.push(b);
        }
        let mut w = siege(&[]);
        w.units[0].position = [40.0, 10.0];
        crate::testing::put_organization(&mut w, 0, [40.0, 10.0]);
        w.organizations[0].control_range = 10.0;
        let mut w = with_buildings(w, &buildings);
        let zones = &mut w.rules.zones;
        zones.radius = 12.0;
        zones.centres.insert("hall".into(), "town".into());
        zones.wall_pieces.extend(["tower", "wall"].map(Id::from));
        let walls = data::Walls {
            sides: 4,
            radius: 17.0,
        };
        zones.walls.insert("town".into(), walls);
        let plan = data::SettlementPlan {
            places: (places.iter())
                .map(|&(piece, at, shape)| WallPlace {
                    piece,
                    at,
                    facing: [0.0, -1.0],
                    shape,
                })
                .collect(),
            spread: 1.0,
            ..Default::default()
        };
        zones.plans.insert("town".into(), plan);
        w.rules.siege_distance = 10.0;
        w.rules.remains.insert("wall".into(), [5.0, 5.0]);
        w.settlements.push(map::Settlement {
            id: 60,
            template: "town".into(),
            owner: 2,
            centre: 50,
            structures: vec![51],
            walls: (0..places.len()).map(|i| Some(100 + i as u32)).collect(),
            layout: None,
        });
        w
    }

    fn attack(w: &mut World, building: usize) {
        let enemy = Piece::Building(building);
        let command = Command::Pursue {
            organization: 0,
            enemy,
            unit: None,
        };
        order(w, 1, command);
    }

    fn state(w: &World) -> Option<&Siege> {
        w.organizations[0].task.siege.as_ref()
    }

    /// The health of the wall's pieces from `places`.
    fn health(w: &World, places: &[usize]) -> Vec<f32> {
        places.iter().map(|&p| w.buildings[at(p)].health).collect()
    }

    /// Has the rifle hit the piece at a wall place once.
    fn hit(w: &mut World, place: usize, tweak: impl Fn(&mut crate::Weapon)) {
        let mut weapon = w.weapons(Target::Unit(0))[0].clone();
        tweak(&mut weapon);
        w.hit_with(0, &weapon, Target::Building(at(place)));
    }

    #[test]
    fn a_hit_on_a_wall_hurts_the_pieces_beside_it() {
        // `settlements#wall-damage-shared`
        let mut w = town();
        w.buildings[at(2)].fighter.defense = 10.0;
        w.buildings[at(3)].fighter.defense = 25.0;
        hit(&mut w, 2, |_| {});
        // By what the piece hit takes, not by what the others would.
        assert_eq!(
            health(&w, &[0, 1, 2, 3, 4]),
            [100.0, 80.0, 80.0, 80.0, 100.0]
        );
        assert!(w.buildings[at(1)].besieged.is_some());
        // Past one corner, which takes none.
        let mut w = town();
        hit(&mut w, 1, |_| {});
        assert_eq!(
            health(&w, &[15, 0, 1, 2, 3]),
            [70.0, 100.0, 70.0, 70.0, 100.0]
        );
        // One that falls to the hit passes it on, and a wreck doesn't.
        w.buildings[at(1)].health = 10.0;
        hit(&mut w, 1, |_| {});
        assert!(!w.buildings[at(1)].standing());
        assert_eq!(health(&w, &[15, 2]), [40.0, 40.0]);
        hit(&mut w, 2, |_| {});
        assert_eq!(health(&w, &[15, 2, 3]), [40.0, 10.0, 70.0]);
    }

    #[test]
    fn only_a_direct_hit_is_shared_and_only_where_the_settlement_has_it_so() {
        // `settlements#wall-damage-shared`
        for tweak in [
            (|weapon| weapon.volley_area = 1.0) as fn(&mut crate::Weapon),
            |weapon| weapon.area = 0.5,
        ] {
            let mut w = town();
            hit(&mut w, 2, tweak);
            assert_eq!(health(&w, &SOUTH), [100.0, 70.0, 100.0]);
        }
        let mut w = town();
        let plan = w.rules.zones.plans.get_mut(&Id::from("town")).unwrap();
        plan.spread = 0.0;
        hit(&mut w, 2, |_| {});
        assert_eq!(health(&w, &SOUTH), [100.0, 70.0, 100.0]);
    }

    #[test]
    fn what_wears_a_wall_down_wears_those_beside_it_by_their_own_resistance() {
        // `settlements#wall-damage-shared`
        let mut w = town();
        let burning = data::CombatEffect {
            periodic: vec![Damage {
                kind: Id::from("flame"),
                amount: 10.0,
            }],
            ..Default::default()
        };
        w.rules.combat_effects.insert("burning".into(), burning);
        let proof = [(Id::from("flame"), 0.5)].into_iter().collect();
        w.buildings[at(3)].fighter.resists = proof;
        w.give(Piece::Building(at(2)), "burning".into(), 1.5);
        run(&mut w, 3.0);
        let [west, middle, east] = health(&w, &SOUTH)[..] else {
            unreachable!()
        };
        assert!(middle < 100.0 && west == middle, "{west} {middle}");
        assert_eq!(100.0 - east, (100.0 - middle) / 2.0);
        // Its wreck wears nothing down, though it holds the property still.
        w.give(Piece::Building(at(2)), "burning".into(), 100.0);
        w.fall(at(2), None);
        run(&mut w, 3.0);
        assert_eq!(health(&w, &[1, 3]), [west, east]);
    }

    #[test]
    fn what_belongs_to_an_enemys_settlement_is_besieged() {
        // `combat#settlement-siege`, `combat#besieged-settlement`
        for target in [HALL, MILL] {
            let mut w = town();
            attack(&mut w, target);
            assert_eq!(state(&w).map(|s| s.settlement), Some(60));
        }
        let mut w = town();
        attack(&mut w, at(2));
        assert_eq!(state(&w), None);
        // Nothing of the settlement's, but inside its walls.
        let mut w = town();
        let hut = building_of("hut", 70, 2, [33.0, 57.0]);
        w = with_buildings(w, &[hut]);
        let hut = w.buildings.len() - 1;
        attack(&mut w, hut);
        assert_eq!(state(&w).map(|s| s.settlement), Some(60));
        // No longer an enemy's, it's an ordinary attack.
        w.settlements[0].owner = 3;
        w.judge_siege(0);
        assert_eq!(state(&w), None);
    }

    #[test]
    fn besiegers_walk_to_the_settlement_before_they_go_for_their_target() {
        // `combat#siege-approach`
        let mut w = town();
        w.organizations[0].combat = Some(0);
        attack(&mut w, MILL);
        assert!(state(&w).unwrap().far() && !w.organizations[0].attacking());
        assert!(crate::testing::near(w.sent_to(0), CENTRE));
        run_until(&mut w, 30.0, |w| state(w).is_some_and(|s| s.near));
        let gone = distance(w.organizations[0].banner.at, CENTRE);
        assert!(gone < 22.0 && gone > 20.0, "{gone}");
        assert!(w.organizations[0].attacking());
        let [x, y] = w.sent_to(0);
        assert!(distance([x, y], [47.0, 57.0]) < 1.0, "{x} {y}");
    }

    #[test]
    fn besiegers_break_through_the_wall_in_their_way() {
        // `combat#siege-walls-in-way`, `combat#siege-fighting-walls`,
        // `combat#siege-end`
        let mut w = town();
        attack(&mut w, HALL);
        run_until(&mut w, 60.0, |w| !w.organizations[0].engaged.is_empty());
        let walls = state(&w).unwrap().walls.clone();
        assert!(!walls.is_empty() && w.walls_in_way(0));
        let Some(&Piece::Building(b)) = w.organizations[0].engaged.first() else {
            panic!("{:?}", w.organizations[0].engaged);
        };
        assert!(walls.contains(&w.buildings[b].id));
        run_until(&mut w, 200.0, |w| !w.buildings[HALL].standing());
        let fallen = (0..16).filter(|&p| !w.buildings[at(p)].standing());
        assert!(fallen.count() > 0);
        // The mill was never asked for.
        run(&mut w, 10.0);
        assert_eq!(w.buildings[MILL].health, 100.0);
        assert_eq!(state(&w), None);
    }

    #[test]
    fn besiegers_given_another_order_still_take_on_the_wall_they_are_fighting() {
        // `combat#move-out-of-fight`, `combat#engageable-enemies`
        for again in [false, true] {
            let mut w = town();
            w.organizations[0].formations[0].aggressive = true;
            attack(&mut w, HALL);
            run_until(&mut w, 60.0, |w| !w.organizations[0].engaged.is_empty());
            let Some(&Piece::Building(wall)) = w.organizations[0].engaged.first() else {
                panic!("{:?}", w.organizations[0].engaged);
            };
            match again {
                true => attack(&mut w, HALL),
                false => crate::testing::move_to(&mut w, 1, 0, [5.0, 5.0]),
            }
            assert_eq!(w.organizations[0].engaged, [Piece::Building(wall)]);
            assert!(!w.passes_over_wall(0, Target::Building(wall)));
            let others = (0..16).map(at).filter(|&b| b != wall);
            assert!(others.clone().count() > 0);
            for b in others {
                let wall = w.rules.zones.wall_pieces.contains(&w.buildings[b].template);
                assert_eq!(w.passes_over_wall(0, Target::Building(b)), wall);
            }
        }
    }

    #[test]
    fn besiegers_go_in_by_a_gap_without_touching_the_wall() {
        // `combat#siege-walls-in-way`
        let mut w = town();
        w.buildings[at(2)].state = State::Destroyed(0.0);
        let ground = w.buildings[at(2)].obstacle.clone().unwrap();
        w.pathing.unblock(&ground);
        w.settlements[0].walls[2] = None;
        attack(&mut w, MILL);
        run_until(&mut w, 200.0, |w| !w.buildings[MILL].standing());
        let whole = |p: usize| p == 2 || w.buildings[at(p)].health == 100.0;
        assert!((0..16).all(whole));
    }

    #[test]
    fn the_walls_in_the_way_are_those_crossed_with_those_beside_them_first() {
        // `combat#siege-walls-in-way`
        let mut w = town();
        let along = |w: &World, x: f32| w.walls_along(0, [x, 30.0], &[[x, 45.0]]);
        assert_eq!(along(&w, 40.0), [101, 103, 102]);
        // Past a corner.
        assert_eq!(along(&w, 33.0), [115, 102, 101]);
        // A wreck beside one is still taken for a wall.
        w.fall(at(1), None);
        assert_eq!(along(&w, 40.0), [101, 103, 102]);
        // With that gone, the wall's open there already.
        w.settlements[0].walls[1] = None;
        assert!(along(&w, 40.0).is_empty());
    }

    #[test]
    fn a_wreck_in_the_way_keeps_the_rest_from_being_engaged() {
        // `combat#siege-fighting-walls`
        let mut w = town();
        attack(&mut w, HALL);
        run_until(&mut w, 60.0, |w| !w.organizations[0].engaged.is_empty());
        assert!(!w.walls_to_take(0).is_empty());
        let id = state(&w).unwrap().walls[0];
        let b = w.buildings.iter().position(|b| b.id == id).unwrap();
        w.fall(b, None);
        assert!(w.walls_to_take(0).is_empty() && w.walls_in_way(0));
    }

    #[test]
    fn a_route_through_the_wall_costs_less_the_weaker_it_is() {
        // `movement#route-wall-cost`
        let mut w = town();
        w.buildings[at(2)].health = 50.0;
        let costs = w.wall_costs(&[at(1), at(2)]);
        let of = |b| costs.values().find(|c| c.0 == b).unwrap().1;
        assert_eq!((of(at(1)), of(at(2))), (19.0, 9.5));
        // Only for the siege, and only while it's what they're doing.
        assert!(w.walls_planned_through(0).is_empty());
        attack(&mut w, HALL);
        run_until(&mut w, 60.0, |w| state(w).is_some_and(|s| s.near));
        assert_eq!(w.walls_planned_through(0).len(), 16);
        w.organizations[0].engaged = vec![Piece::Building(HALL)];
        assert!(w.walls_planned_through(0).is_empty());
    }

    #[test]
    fn walls_and_structures_are_engaged_only_when_asked_for() {
        // `combat#engageable-enemies`
        let mut w = town();
        let can = |w: &World, b| w.can_engage(0, Piece::Building(b));
        assert!(can(&w, HALL) && !can(&w, MILL) && !can(&w, at(2)));
        assert!(w.passes_over_wall(0, Target::Building(at(2))));
        attack(&mut w, MILL);
        assert!(can(&w, MILL) && !can(&w, at(2)));
        attack(&mut w, at(2));
        assert!(can(&w, at(2)) && !can(&w, MILL));
        assert!(!w.passes_over_wall(0, Target::Building(at(2))));
    }
}
