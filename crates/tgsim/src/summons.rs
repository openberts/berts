//! Special operations that bring something new onto the map for their
//! user, put down where they're aimed or flown in there.

use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};
use tgdata::{Id, Shape, Summon, Weapon};
use tgmap::pathing::CELL_SIZE;
use tgmap::{Domain, Obstacle, Tile};

use crate::delivery::{Cargo, spot};
use crate::{Notice, Order, Piece, Refused, ShotAt, Target, World, ahead, bounding_radius};

/// The way what's summoned faces.
pub(crate) const FACING: [f32; 2] = [0.0, -1.0];

/// How far from where a single thing is aimed a clear spot is looked for,
/// in rings a world unit apart of [`RING`] spots each.
pub(crate) const RINGS: u32 = 12;
const RING: u32 = 8;

/// The rings a regiment's members look through, each spaced by its own
/// size.
pub(crate) const REGIMENT_RINGS: u32 = 10;

/// What a special operation or a unit's ability put on the map, for one
/// held to one at a time to wait on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Summoned {
    pub player: u32,
    pub operation: Id,
    pub piece: Piece,
    /// The unit or building whose ability it was; none for a side's
    /// operation, or an ability used on dying.
    pub by: Option<Target>,
    /// When it was put there.
    pub at: f32,
}

/// The summons of an ability `by` has just used.
pub(crate) struct Cast {
    pub by: Target,
    pub ability: Id,
    pub summons: Vec<Summon>,
    /// What it was used on.
    pub on: Option<Target>,
    /// It goes off as its user dies, with nobody left to answer for it.
    pub dying: bool,
}

/// The most seconds between the looks of what's bound to its fight at
/// whether that goes on.
const LOOK_SECONDS: f32 = 2.0;

impl World {
    /// Whether `player` may summon with `operation` now: nothing it put
    /// down is still there, for one held to one at a time, and the side
    /// owns nothing with its unique flag.
    pub(crate) fn may_summon(
        &self,
        player: u32,
        operation: &Id,
        summon: &Summon,
    ) -> Result<(), Refused> {
        let waiting = summon.one_at_a_time
            && (self.summoned.iter())
                .any(|s| s.player == player && &s.operation == operation && !self.left(s.piece));
        let unique = summon
            .unique
            .as_ref()
            .is_some_and(|flag| self.owns_flagged(player, flag));
        match waiting || unique {
            true => Err(Refused::Summoned),
            false => Ok(()),
        }
    }

    /// Whether `player` owns anything on the map whose kind has `flag`.
    fn owns_flagged(&self, player: u32, flag: &Id) -> bool {
        let flagged = |template: &Id| {
            let kind = self.rules.kinds.get(template);
            kind.is_some_and(|k| k.flags.contains(flag))
        };
        let organization = |r: usize| {
            let o = &self.organizations[r];
            o.owner == player && flagged(&o.template)
        };
        let building = |b: &crate::Building| b.owner == player && !b.gone() && flagged(&b.template);
        self.remaining_organizations().any(organization) || self.buildings.iter().any(building)
    }

    /// Whether a summon can be aimed at `at`: anywhere, or for one held
    /// to the main land, on a tile of it.
    pub(crate) fn summons_to(&self, summon: &Summon, at: [f32; 2]) -> bool {
        let side = self.pathing.side;
        let tile = Tile::at(at).index(side);
        let main_land = self.main_land.get_or_init(|| self.find_main_land());
        !summon.main_land || tile.is_some_and(|t| main_land[t])
    }

    /// Which tiles, row by row, are of the map's main land: the body of
    /// land tiles, joined along their sides, with the most tiles, the first
    /// found of the largest.
    fn find_main_land(&self) -> Vec<bool> {
        let side = self.pathing.side;
        let tile = |i: usize| Tile {
            x: (i % side) as i32,
            y: (i / side) as i32,
        };
        let land: Vec<bool> = (0..side * side)
            .map(|i| self.lie(tile(i)) == Lie::Land)
            .collect();
        let mut body = vec![usize::MAX; side * side];
        let (mut main, mut most) = (None, 0);
        for start in 0..side * side {
            if !land[start] || body[start] != usize::MAX {
                continue;
            }
            body[start] = start;
            let (mut todo, mut count) = (vec![start], 0);
            while let Some(i) = todo.pop() {
                count += 1;
                let Tile { x, y } = tile(i);
                let sides = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
                for (x, y) in sides {
                    let next = Tile { x, y }.index(side).filter(|&n| land[n]);
                    if let Some(n) = next.filter(|&n| body[n] == usize::MAX) {
                        body[n] = start;
                        todo.push(n);
                    }
                }
            }
            if count > most {
                (main, most) = (Some(start), count);
            }
        }
        body.into_iter().map(|b| Some(b) == main).collect()
    }

    /// What a tile is, by its terrain and the map's own flags alone.
    fn lie(&self, tile: Tile) -> Lie {
        let land = self.pathing.crossable(tile, Domain::Land);
        let water = self.pathing.crossable(tile, Domain::Naval);
        match (land, water) {
            (true, false) => Lie::Land,
            (false, true) => Lie::Water,
            (false, false) => Lie::Impassable,
            (true, true) => {
                let terrain = self.tile_terrains.get(self.tile_terrains.at(tile.centre()));
                match (terrain.mountain, terrain.water) {
                    (true, _) => Lie::Mountain,
                    (_, true) => Lie::Water,
                    _ => Lie::Land,
                }
            }
        }
    }

    /// Everything that blocks a summon: buildings, scenery and units.
    pub(crate) fn blocking(&self) -> Vec<Obstacle> {
        self.blocking_but(None)
    }

    /// As [`World::blocking`], but for the building at `except`.
    pub(crate) fn blocking_but(&self, except: Option<usize>) -> Vec<Obstacle> {
        let units = self.unit_spots(|_| true);
        let buildings = (self.buildings.iter().enumerate())
            .filter(|&(i, b)| !b.gone() && Some(i) != except)
            .filter_map(|(_, b)| b.obstacle.clone());
        buildings
            .chain(self.scenery.iter().cloned())
            .chain(units)
            .collect()
    }

    /// The first of `spots` with room to stand for something of `shape`
    /// facing `facing`: on the map, on land, and clear of `blocking`.
    pub(crate) fn first_clear(
        &self,
        spots: impl Iterator<Item = [f32; 2]>,
        facing: [f32; 2],
        shape: Option<Shape>,
        blocking: &[Obstacle],
    ) -> Option<[f32; 2]> {
        self.first_clear_on(spots, facing, shape, Domain::Land, blocking)
    }

    /// As [`World::first_clear`], on the ground of `domain`.
    pub(crate) fn first_clear_on(
        &self,
        mut spots: impl Iterator<Item = [f32; 2]>,
        facing: [f32; 2],
        shape: Option<Shape>,
        domain: Domain,
        blocking: &[Obstacle],
    ) -> Option<[f32; 2]> {
        spots.find(|&p| (self.pathing).room_for(&spot(p, facing, shape), domain, blocking))
    }

    /// Where a summon aimed at `at` would come down: the clear spot nearest
    /// it for a lone unit or something that can't move, or for a regiment
    /// its leader's, or `at` itself for one flown in; none where it can't
    /// be aimed or there's no room.
    pub(crate) fn summon_spot(&self, summon: &Summon, at: [f32; 2]) -> Option<[f32; 2]> {
        if !self.summons_to(summon, at) {
            return None;
        }
        let Some(organization) = self.rules.raisable.get(&summon.template) else {
            return self.drop_spot(&summon.template, at);
        };
        match (
            organization.lone(),
            self.rules.airlifts.contains_key(&summon.template),
        ) {
            (true, _) => self.lone_spot(organization, at, FACING),
            (false, true) => Some(at),
            (false, false) => self.leader_spot(organization, at, FACING, &self.blocking()),
        }
    }

    /// Where something of `template` that can't move goes, summoned at
    /// `at`: right there for one that needs no room
    /// ([objects#non-blocking-room]), else the clear spot nearest it
    /// ([special-ops#nearest-clear-spot]).
    ///
    /// [objects#non-blocking-room]: ../../../docs/spec/objects.toml
    /// [special-ops#nearest-clear-spot]: ../../../docs/spec/special-ops.toml
    pub(crate) fn drop_spot(&self, template: &Id, at: [f32; 2]) -> Option<[f32; 2]> {
        let dropped = self.rules.drops.get(template)?;
        let ethereal = (self.rules.bodies.get(template)).is_some_and(|b| b.ethereal);
        let Some(footprint) = dropped.obstacle.as_ref().filter(|_| !ethereal) else {
            return self.on_map(at).then_some(at);
        };
        let shape = Some(footprint.shape);
        let spots = rings(at, FACING, 1.0, RINGS);
        self.first_clear(spots, FACING, shape, &self.blocking())
    }

    /// The clear spot nearest `at` for the lone unit of `organization`,
    /// facing `facing`.
    fn lone_spot(
        &self,
        organization: &tgmap::Organization,
        at: [f32; 2],
        facing: [f32; 2],
    ) -> Option<[f32; 2]> {
        let shape = organization.members.first()?.shape;
        self.first_clear(
            rings(at, facing, 1.0, RINGS),
            facing,
            shape,
            &self.blocking(),
        )
    }

    /// The clear spot nearest `at` for `organization`'s leader, facing
    /// `facing`.
    fn leader_spot(
        &self,
        organization: &tgmap::Organization,
        at: [f32; 2],
        facing: [f32; 2],
        blocking: &[Obstacle],
    ) -> Option<[f32; 2]> {
        let leader = organization.primary.unwrap_or(0);
        let shape = organization.members.get(leader)?.shape;
        self.first_clear(
            rings(at, facing, ring_step(shape), REGIMENT_RINGS),
            facing,
            shape,
            blocking,
        )
    }

    /// Puts down what `operation` summons for `player` at the clear spot
    /// nearest `at`, telling the side if there's none. Given on `on`, what
    /// can move sets off to attack.
    pub(crate) fn summon(
        &mut self,
        player: u32,
        operation: &Id,
        summon: &Summon,
        at: [f32; 2],
        on: Option<Piece>,
    ) -> Result<(), Refused> {
        if !self.summons_to(summon, at) {
            return Err(Refused::Misplaced);
        }
        let template = &summon.template;
        let Some(mut organization) = self.rules.raisable.get(template).cloned() else {
            return self.summon_building(player, operation, summon, at);
        };
        organization.owner = player;
        organization.place(at, FACING);
        let (lone, flown) = (
            organization.lone(),
            self.rules.airlifts.contains_key(template),
        );
        // A regiment looks for room member by member, as it comes down if
        // it's flown in.
        let to = match lone {
            true => self.lone_spot(&organization, at, FACING),
            false => Some(at),
        };
        let r = match (to, flown) {
            (None, _) => None,
            // What's flown in never holds the operation back.
            (Some(to), true) => {
                match self.fly_in(player, Cargo::Organization(Box::new(organization)), to) {
                    true => return Ok(()),
                    false => None,
                }
            }
            (Some(to), false) if lone => {
                organization.place(to, FACING);
                Some(self.add_new_organization(organization))
            }
            (Some(_), false) => self.summon_regiment(organization, at, FACING),
        };
        match r {
            Some(r) => {
                self.brought(player, operation, summon, Piece::Organization(r), None);
                if let Some(on) = on {
                    let struck = match on {
                        Piece::Organization(o) => self.organizations[o].struck,
                        Piece::Building(b) => self.buildings[b].struck,
                    };
                    self.set_on(r, on, struck);
                }
            }
            None => self.notices.push(Notice::SummonFailed {
                player,
                template: template.clone(),
            }),
        }
        Ok(())
    }

    /// Readies `piece`, which `player`'s `operation` has just put down as
    /// `summon` has it, `by`'s if it's an ability, and keeps a note of it.
    fn brought(
        &mut self,
        player: u32,
        operation: &Id,
        summon: &Summon,
        piece: Piece,
        by: Option<Target>,
    ) {
        match piece {
            Piece::Organization(r) => {
                self.organizations[r].uncommanded = !summon.controllable;
                self.score_raised(r);
            }
            Piece::Building(b) => self.buildings[b].uncommanded = !summon.controllable,
        }
        if let Some(p) = &summon.property {
            let kind = self.rules.enchantment_types.get(p).cloned();
            self.bestow(piece.into(), player, p, f32::INFINITY, kind.as_ref());
        }
        self.summoned.push(Summoned {
            player,
            operation: operation.clone(),
            piece,
            by,
            at: self.time,
        });
    }

    /// Whether anything the unit at `u` summoned with its `weapon` is
    /// still there, for one held to one summon at a time
    /// ([combat#spell-summon-again]).
    ///
    /// [combat#spell-summon-again]: ../../../docs/spec/combat.toml
    pub(crate) fn summons_stand(&self, u: usize, weapon: &Weapon) -> bool {
        let Some(ability) = &weapon.id else {
            return false;
        };
        (weapon.summons.iter()).any(|s| s.summon.one_at_a_time)
            && (self.summoned.iter()).any(|s| {
                s.by == Some(Target::Unit(u))
                    && &s.operation == ability
                    && self.remains_there(s.piece)
            })
    }

    /// Whether `piece` still exists, as a building does till its remains
    /// are taken off the map.
    fn remains_there(&self, piece: Piece) -> bool {
        match piece {
            Piece::Organization(_) => !self.left(piece),
            Piece::Building(b) => self.building_on_map(b),
        }
    }

    /// What `s` summons using `weapon` on `aimed`, if anything: on the
    /// ground, only what asks for nothing in particular
    /// ([combat#ground-target-effects]).
    ///
    /// [combat#ground-target-effects]: ../../../docs/spec/combat.toml
    pub(crate) fn cast_of(&self, s: Target, weapon: &Weapon, aimed: ShotAt) -> Option<Cast> {
        let goes_off = |x: &&tgdata::Summoning| {
            x.on_user
                || match aimed {
                    ShotAt::Thing(t) => self.reaches(self.user(s), &x.targets, t),
                    ShotAt::Ground(_) => x.targets.required.is_empty(),
                }
        };
        let summons: Vec<Summon> = (weapon.summons.iter().filter(goes_off))
            .map(|x| x.summon.clone())
            .collect();
        (!summons.is_empty()).then(|| Cast {
            by: s,
            ability: weapon.id.clone().unwrap_or_else(|| Id::from("")),
            summons,
            on: aimed.thing(),
            dying: false,
        })
    }

    /// Puts down what `cast` summons, one after another, each straight
    /// ahead of its user or as near there as it finds room, and sets it on
    /// what the ability was used on ([combat#spell-summon-place]).
    ///
    /// [combat#spell-summon-place]: ../../../docs/spec/combat.toml
    pub(crate) fn conjure(&mut self, cast: Cast) {
        let Cast {
            by,
            ability,
            summons,
            on,
            dying,
        } = cast;
        let (player, facing) = (self.owner(by), self.facing(by));
        let radius = self
            .any_fighter(by)
            .map_or(0.0, |f| bounding_radius(f.soft));
        let at = ahead(self.position(by), facing, radius);
        let answers = (!dying).then_some(by);
        // What's gone holds nothing back.
        let there: Vec<bool> = (self.summoned.iter())
            .map(|s| self.remains_there(s.piece))
            .collect();
        let mut there = there.into_iter();
        self.summoned.retain(|_| there.next() == Some(true));
        for summon in summons {
            let template = &summon.template;
            let piece = match self.rules.raisable.get(template).cloned() {
                Some(mut organization) => {
                    organization.owner = player;
                    let r = match organization.lone() {
                        true => self.lone_spot(&organization, at, facing).map(|to| {
                            organization.place(to, facing);
                            self.add_new_organization(organization)
                        }),
                        false => self.summon_regiment(organization, at, facing),
                    };
                    r.map(Piece::Organization)
                }
                None => (self.conjure_building(player, template, at, facing)).map(Piece::Building),
            };
            let Some(piece) = piece else {
                self.notices.push(Notice::SummonFailed {
                    player,
                    template: template.clone(),
                });
                continue;
            };
            self.brought(player, &ability, &summon, piece, answers);
            if let (Some(t), Piece::Organization(r)) = (on, piece) {
                let struck = match t {
                    Target::Unit(u) => self.units[u].struck,
                    Target::Building(b) => self.buildings[b].struck,
                };
                self.set_on(r, self.piece(t), struck);
            }
        }
    }

    /// Puts a building of `template` up for `player` at the spot nearest
    /// `at` with room round it, looked for as though it faced `facing`,
    /// finished, if it can also stay there
    /// ([combat#spell-summon-building]).
    ///
    /// [combat#spell-summon-building]: ../../../docs/spec/combat.toml
    fn conjure_building(
        &mut self,
        player: u32,
        template: &Id,
        at: [f32; 2],
        facing: [f32; 2],
    ) -> Option<usize> {
        let mut building = self.rules.drops.get(template)?.clone();
        let padding = self.rules.building_padding;
        let shape = (building.obstacle.as_ref()).map(|o| o.shape.padded(padding));
        let spots = rings(at, facing, 1.0, RINGS);
        let to = self.first_clear(spots, facing, shape, &self.blocking())?;
        let to = self.stood_at(template, to);
        if !self.room_for_lair(player, &building, to, FACING) {
            return None;
        }
        building.owner = player;
        Some(self.put_down(building, to))
    }

    /// The units a summons put down, or the building.
    pub fn brought_by(&self, summoned: &Summoned) -> Vec<Target> {
        match summoned.piece {
            Piece::Organization(r) => {
                let units = self.organizations[r].units.iter();
                units.map(|&u| Target::Unit(u)).collect()
            }
            Piece::Building(b) => vec![Target::Building(b)],
        }
    }

    /// Has each unit bound to its fight look now and then at whether that
    /// goes on, for it and for what summoned it, and die if not
    /// ([combat#summoned-ends-with-fight]).
    ///
    /// [combat#summoned-ends-with-fight]: ../../../docs/spec/combat.toml
    pub(crate) fn end_summons(&mut self) {
        if self.rules.bound_to_fights.is_empty() {
            return;
        }
        for u in 0..self.units.len() {
            if self.units[u].alive()
                && crate::staggered(self.time, self.step(), u, LOOK_SECONDS)
                && self
                    .rules
                    .bound_to_fights
                    .iter()
                    .any(|p| self.unit_holds(u, p))
                && !(self.in_fight(u, true) && self.summoner_fights(u))
            {
                self.kill(u);
            }
        }
    }

    /// Whether the unit at `u` is fighting, or its organization is: an
    /// attack order it's still carrying out counts if `ordered`.
    fn in_fight(&self, u: usize, ordered: bool) -> bool {
        let unit = &self.units[u];
        let r = unit.organization;
        let o = &self.organizations[r];
        let attacking = matches!(o.order, Order::Pursue(_)) && !o.task.onto_enemy;
        unit.target.is_some()
            || !o.engaged.is_empty()
            || o.chasing()
            || self.besieging(r).is_some()
            || ordered && attacking
    }

    /// Whether what summoned the unit at `u`, if that's known, is still
    /// fighting: one that's died counts till its remains are gone
    /// ([combat#dead-summoner]).
    ///
    /// [combat#dead-summoner]: ../../../docs/spec/combat.toml
    fn summoner_fights(&self, u: usize) -> bool {
        let piece = Piece::Organization(self.units[u].organization);
        let by = (self.summoned.iter())
            .find(|s| s.piece == piece)
            .and_then(|s| s.by);
        match by {
            None => true,
            Some(Target::Unit(c)) if self.units[c].alive() => self.in_fight(c, false),
            Some(Target::Building(b)) if !self.buildings[b].gone() => {
                self.buildings[b].target.is_some()
            }
            Some(t) => self.target_on_map(t),
        }
    }

    /// Orders the organization at `r`, just summoned by an ability used on
    /// `on`, to attack it if it's an enemy, else what last `struck` it, if
    /// that's still there ([special-ops#summon-first-target]).
    ///
    /// [special-ops#summon-first-target]: ../../../docs/spec/special-ops.toml
    fn set_on(&mut self, r: usize, on: Piece, struck: Option<crate::Struck>) {
        if self.hostile(r, on) {
            return self.order_pursue(r, on, None);
        }
        let from = struck.and_then(|s| s.from);
        let Some(from) = from.filter(|&t| self.fighter(t).is_some()) else {
            return;
        };
        let unit = match from {
            Target::Unit(u) => Some(u),
            Target::Building(_) => None,
        };
        self.order_pursue(r, self.piece(from), unit);
    }

    /// As [`World::summon`], for something that can't move, such as a crate.
    fn summon_building(
        &mut self,
        player: u32,
        operation: &Id,
        summon: &Summon,
        at: [f32; 2],
    ) -> Result<(), Refused> {
        let template = &summon.template;
        let made = self.rules.drops.get(template).cloned();
        let mut building = made.ok_or(Refused::Unable)?;
        // With no room, all it took is spent and nothing comes.
        let Some(to) = self.drop_spot(template, at) else {
            self.notices.push(Notice::SummonFailed {
                player,
                template: template.clone(),
            });
            return Ok(());
        };
        building.owner = player;
        if self.rules.airlifts.contains_key(template) {
            building.id = self.take_ids(1);
            self.fly_in(player, Cargo::Building(Box::new(building)), to);
            return Ok(());
        }
        let b = self.put_down(building, to);
        self.brought(player, operation, summon, Piece::Building(b), None);
        Ok(())
    }

    /// Puts `building` down at `to`, clearing what grows there, and returns
    /// its index.
    fn put_down(&mut self, mut building: tgmap::Building, to: [f32; 2]) -> usize {
        building.id = self.take_ids(1);
        self.set_down(&mut building, to, FACING);
        if let Some(o) = &building.obstacle {
            self.clear_under(o);
        }
        let b = self.buildings.len();
        self.add_buildings(&[building]);
        // Its zone waits for its own beat.
        self.buildings[b].supply.judged = true;
        b
    }

    /// Puts a regiment down facing `facing` with its leader at the clear
    /// spot nearest `at`, then each other member where it finds room,
    /// returning its index; none if its leader finds none.
    pub(crate) fn summon_regiment(
        &mut self,
        mut organization: tgmap::Organization,
        at: [f32; 2],
        facing: [f32; 2],
    ) -> Option<usize> {
        organization.place(at, facing);
        let leader = organization.primary.unwrap_or(0);
        let shape = organization.members[leader].shape;
        let mut blocking = self.blocking();
        let found = self.leader_spot(&organization, at, facing, &blocking)?;
        blocking.push(spot(found, facing, shape));
        let [x, y] = organization.members[leader].position;
        for m in &mut organization.members {
            m.position = [m.position[0] + found[0] - x, m.position[1] + found[1] - y];
        }
        let r = self.add_new_organization(organization);
        let units = self.organizations[r].units.clone();
        let others = || (units.iter().copied().enumerate()).filter(|&(p, _)| p != leader);
        // Each finds room clear of those already there.
        for (_, u) in others() {
            self.units[u].awaited = true;
        }
        let recruited = self.recruiter(r).is_some();
        for (p, u) in others() {
            if recruited {
                self.arrive(r, p);
                continue;
            }
            let (place, shape) = (self.units[u].position, self.units[u].shape);
            let found = self.first_clear(
                rings(place, facing, ring_step(shape), REGIMENT_RINGS),
                facing,
                shape,
                &blocking,
            );
            // One with nowhere to stand is refilled as if lost.
            if let Some(p) = found {
                if shape.is_some() {
                    blocking.push(spot(p, facing, shape));
                }
                let unit = &mut self.units[u];
                unit.awaited = false;
                unit.stand_at(p, facing);
            }
        }
        Some(r)
    }
}

/// What a tile is, for finding the map's main land.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Lie {
    Land,
    Water,
    Mountain,
    Impassable,
}

/// How far apart the rings round a member of `shape` are tried: its
/// blocking radius, and at least a quarter tile.
pub(crate) fn ring_step(shape: Option<Shape>) -> f32 {
    shape.map_or(0.0, bounding_radius).max(CELL_SIZE / 4.0)
}

/// The spots tried for something aimed at `at`, nearest first: there,
/// then `rings` rings round it `step` apart, each starting the way
/// `facing` points.
pub(crate) fn rings(
    at: [f32; 2],
    facing: [f32; 2],
    step: f32,
    rings: u32,
) -> impl Iterator<Item = [f32; 2]> {
    std::iter::once(at).chain(rings_round(at, facing, step, rings))
}

/// `rings` rings of [`RING`] points round `at`, nearest first and `step`
/// apart, each starting straight out the way `facing` points and turning
/// an eighth at a time clockwise seen from above.
pub(crate) fn rings_round(
    at: [f32; 2],
    facing: [f32; 2],
    step: f32,
    rings: u32,
) -> impl Iterator<Item = [f32; 2]> {
    let start = crate::bearing(facing);
    (1..=rings).flat_map(move |ring| {
        (0..RING).map(move |i| {
            let angle = start - TAU * i as f32 / RING as f32;
            let r = ring as f32 * step;
            crate::at_angle(at, angle, r)
        })
    })
}

crate::hash::digest!(Summoned {
    player,
    operation,
    piece,
    by,
    at
});

#[cfg(test)]
mod tests {
    use tgdata::{Operation, Shape};
    use tgmap::{Domain, Pathing};

    use super::*;
    use crate::testing::{
        airlift, at_war, battle, building, building_of, kind, member, organization, rifle, soldier,
        struck, truck, with_buildings,
    };
    use crate::{Command, Order, SpecialOp, TICK};

    const AT: [f32; 2] = [30.0, 30.0];

    /// Player 1, with 1000 experience, whose one operation summons a
    /// truck for 100 and is ready again at once.
    fn summoning(one_at_a_time: bool, unique: Option<&str>) -> World {
        let pathing = Pathing::uniform(32, Domain::Land);
        let mut w = World::from_organizations(crate::Sides::default(), pathing, &[]);
        w.rules.raisable.insert(Id::from("truck"), truck());
        let summon = Summon {
            template: Id::from("truck"),
            main_land: false,
            one_at_a_time,
            unique: unique.map(Id::from),
            controllable: true,
            property: None,
        };
        (w.rules.operations).insert(Id::from("reorganization"), Operation::Summon(summon));
        let ops = vec![SpecialOp::new(Id::from("reorganization"), 100.0, 0.0)];
        w.lead(1, 1000.0, None, ops);
        w
    }

    fn summon(at: [f32; 2]) -> Command {
        Command::Operate {
            operation: 0,
            at,
            on: None,
        }
    }

    #[test]
    fn summons_appear_for_their_user_at_the_nearest_clear_spot() {
        let mut w = with_buildings(summoning(false, None), &[building(9, 2, AT)]);
        w.apply(1, summon(AT)).unwrap();
        let r = w.organizations.len() - 1;
        assert_eq!(w.organizations[r].owner, 1);
        // The house is 6 across, and each ring starts the way summons face.
        assert_eq!(w.leader_position(r), [AT[0], AT[1] - 4.0]);
        assert_eq!(w.experience(1), Some(900.0));
        let summoned = Summoned {
            player: 1,
            operation: Id::from("reorganization"),
            piece: Piece::Organization(r),
            by: None,
            at: w.time,
        };
        assert_eq!(w.summoned, [summoned]);
    }

    /// Player 1's caster at 10,10 facing player 2's soldier 10 off, whose
    /// one spell raises a pair of the summoned, who bite.
    fn conjurer() -> World {
        let man = |id, at, weapons| {
            let mut m = member(id, at, 2.0);
            m.shape = Some(tgdata::Shape::Circle { radius: 0.5 });
            m.fighter = Some(soldier(weapons));
            m
        };
        let raise = Weapon {
            id: Some("raise".into()),
            hits: Vec::new(),
            summons: vec![tgdata::Summoning {
                targets: Default::default(),
                on_user: false,
                summon: Summon {
                    template: "bones".into(),
                    main_land: false,
                    one_at_a_time: true,
                    unique: None,
                    controllable: false,
                    property: Some("summoned".into()),
                },
            }],
            recharge: 1.0,
            ..rifle(16.0, 0.0)
        };
        let ours = organization(1, "company", 1, man(2, [10.0, 10.0], vec![raise]));
        let mut foe = man(4, [10.0, 20.0], Vec::new());
        foe.fighter.as_mut().unwrap().health = 10000.0;
        foe.speed = 0.0;
        let mut foe = organization(3, "company", 2, foe);
        foe.formations[0].aggressive = false;
        let mut both = [ours, foe];
        for o in &mut both {
            (o.operational_range, o.control_range) = (Some(34.0), Some(18.0));
        }
        both[0].formations[0].aggressive = true;
        let pathing = tgmap::Pathing::uniform(40, tgmap::Domain::Land);
        let mut w = World::from_organizations(at_war(), pathing, &both);
        w.rules.engage_reaction = 0.0;
        w.units[0].facing = [0.0, 1.0];
        let bite = || vec![rifle(2.0, 1.0)];
        let mut bones = organization(0, "bones", 0, man(0, [0.0, 0.0], bite()));
        bones.members.push(man(0, [2.0, 0.0], bite()));
        bones.formations[0].offsets = vec![[0.0, 0.0], [2.0, 0.0]];
        (bones.operational_range, bones.control_range) = (Some(34.0), Some(18.0));
        bones.formations[0].aggressive = true;
        w.rules.raisable.insert("bones".into(), bones);
        w.rules.bound_to_fights.insert("summoned".into());
        w
    }

    /// Plays `w` till something's been summoned.
    fn conjured(w: &mut World) -> usize {
        for _ in 0..64 {
            w.tick();
            if let Some(s) = w.summoned.last() {
                let Piece::Organization(r) = s.piece else {
                    panic!("{s:?}");
                };
                return r;
            }
        }
        panic!("nothing's summoned");
    }

    #[test]
    fn a_spell_summons_a_company_by_its_caster_and_sets_it_on_its_target() {
        let mut w = conjurer();
        let r = conjured(&mut w);
        assert_eq!(w.summoned[0].by, Some(Target::Unit(0)));
        let o = &w.organizations[r];
        assert_eq!((o.owner, o.uncommanded, o.units.len()), (1, true, 2));
        assert_eq!(o.properties[0].property, Id::from("summoned"));
        assert_eq!(o.order, crate::Order::Pursue(Piece::Organization(1)));
        // In front of the caster, where there's room, facing his way.
        let [_, y] = w.leader_position(r);
        assert!(y > 10.0 && y < 13.0, "{y}");
        assert_eq!(w.units[w.organizations[r].units[0]].facing, [0.0, 1.0]);
    }

    #[test]
    fn a_caster_waits_to_summon_again_till_its_last_summons_are_gone() {
        let mut w = conjurer();
        let r = conjured(&mut w);
        let spell = w.weapons(Target::Unit(0))[0].clone();
        for _ in 0..(5.0 / TICK) as usize {
            w.tick();
        }
        assert_eq!(w.summoned.len(), 1);
        assert!(w.summons_stand(0, &spell));
        // It's another's doing that others' stand.
        assert!(!w.summons_stand(1, &spell));
        w.destroy(r);
        assert!(!w.summons_stand(0, &spell));
        assert_ne!(conjured_since(&mut w, r), r);
    }

    #[test]
    fn a_spell_raises_a_building_clear_of_its_caster_and_finished() {
        let mut w = conjurer();
        let mut rift = building_of("rift", 0, 0, [0.0, 0.0]);
        let shape = Shape::Rect {
            width: 4.0,
            height: 4.0,
        };
        rift.obstacle = Some(Obstacle::new([0.0, 0.0], FACING, shape));
        w.rules.building_padding = 2.0;
        w.rules.drops.insert("rift".into(), rift);
        w.units[0].fighter_mut().weapons[0].summons[0]
            .summon
            .template = "rift".into();
        for _ in 0..64 {
            w.tick();
        }
        // The square of 8 round it just clears the caster's radius of 0.5.
        let [rift] = &w.buildings[..] else {
            panic!("{}", w.buildings.len());
        };
        assert_eq!((rift.owner, rift.constructing), (1, false));
        assert_eq!(rift.facing, FACING);
        let [x, y] = rift.position;
        assert!(x == 10.0 && (14.5..16.0).contains(&y), "{x} {y}");
        // Only the one while it stands, or its remains do.
        assert_eq!(w.summoned.len(), 1);
        let spell = w.weapons(Target::Unit(0))[0].clone();
        assert!(w.summons_stand(0, &spell));
    }

    fn conjured_since(w: &mut World, r: usize) -> usize {
        for _ in 0..64 {
            w.tick();
            if let Some(s) = w
                .summoned
                .iter()
                .find(|s| s.piece != Piece::Organization(r))
            {
                let Piece::Organization(r) = s.piece else {
                    panic!("{s:?}");
                };
                return r;
            }
        }
        panic!("nothing more's summoned");
    }

    #[test]
    fn the_summoned_die_once_the_fight_is_over() {
        let mut w = conjurer();
        let r = conjured(&mut w);
        for _ in 0..(6.0 / TICK) as usize {
            w.tick();
        }
        assert!(!w.destroyed(r));
        w.destroy(1);
        for _ in 0..(5.0 / TICK) as usize {
            w.tick();
        }
        assert!(w.destroyed(r));
    }

    #[test]
    fn the_summoned_die_once_their_caster_is_gone_though_they_fight() {
        let mut w = conjurer();
        let r = conjured(&mut w);
        w.kill(0);
        w.units[0].left = Some(crate::Left::Disbanded(w.time));
        for _ in 0..(3.0 / TICK) as usize {
            w.tick();
        }
        assert!(w.destroyed(r));
        // What nobody's down as summoning needs only its own fight.
        let mut w = conjurer();
        let r = conjured(&mut w);
        w.summoned.clear();
        w.kill(0);
        w.units[0].left = Some(crate::Left::Disbanded(w.time));
        for _ in 0..(3.0 / TICK) as usize {
            w.tick();
        }
        assert!(!w.destroyed(r));
    }

    #[test]
    fn what_a_dying_unit_summons_has_nobody_to_answer_for_it() {
        let mut w = conjurer();
        let mut last = w.units[0].fighter_mut().weapons.remove(0);
        last.summons[0].on_user = true;
        last.area = 0.1;
        w.units[0].fired_ago.clear();
        w.units[0].fighter_mut().on_death = Some(last);
        w.kill(0);
        w.set_off_death(Target::Unit(0));
        let r = conjured(&mut w);
        assert_eq!((w.summoned[0].by, w.organizations[r].owner), (None, 1));
    }

    /// `w` with its operation summoning three tanks a row, 3 apart, led by
    /// the first.
    fn summons_tanks(w: &mut World) {
        let mut tanks = truck();
        tanks.template = Id::from("tanks");
        tanks.unpacks = None;
        tanks.primary = Some(0);
        tanks.control_range = Some(30.0);
        let tank = |i: u32| tgmap::Member {
            shape: Some(Shape::Circle { radius: 1.0 }),
            ..crate::testing::member(i, [0.0, 0.0], 3.0)
        };
        tanks.members = (1..=3).map(tank).collect();
        tanks.formations[0].offsets = vec![[0.0, 0.0], [3.0, 0.0], [6.0, 0.0]];
        w.rules.raisable.insert(Id::from("tanks"), tanks);
        if let Some(Operation::Summon(s)) = w.rules.operations.get_mut(&Id::from("reorganization"))
        {
            s.template = Id::from("tanks");
        }
    }

    #[test]
    fn a_regiments_members_come_out_of_a_building_near_that_recruits_them() {
        let mut factory = building_of("factory", 9, 1, [AT[0], AT[1] + 20.0]);
        factory.deploy = Some(tgdata::DeployPoints {
            creation: [0.0, 4.0],
            deployment: [0.0, 8.0],
        });
        let mut w = with_buildings(summoning(false, None), &[factory.clone()]);
        summons_tanks(&mut w);
        (w.rules.recruit_lists).insert(Id::from("factory"), vec![Id::from("tanks")]);
        w.apply(1, summon(AT)).unwrap();
        let r = w.organizations.len() - 1;
        let units = w.organizations[r].units.clone();
        assert_eq!(w.units[units[0]].position, AT);
        let out = crate::deploy_point(factory.position, factory.facing, [0.0, 4.0]);
        for &u in &units[1..] {
            assert!(w.units[u].alive());
            assert_eq!(w.units[u].position, out);
        }
    }

    #[test]
    fn a_regiments_leader_finds_room_then_each_other_member() {
        let mut w = with_buildings(summoning(false, None), &[building(9, 2, AT)]);
        summons_tanks(&mut w);
        let Some(Operation::Summon(s)) = w.rules.operations.get(&Id::from("reorganization")) else {
            unreachable!()
        };
        let expected = w.summon_spot(s, AT);
        w.apply(1, summon(AT)).unwrap();
        let r = w.organizations.len() - 1;
        let units = w.organizations[r].units.clone();
        assert!(units.iter().all(|&u| w.units[u].alive()));
        // The leader, round from the house in its rings 1 apart.
        let leader = w.units[units[0]].position;
        assert_eq!(leader[0], AT[0]);
        assert!(leader[1] <= AT[1] - 4.0);
        // Where a computer player looking for a spot would have expected.
        assert_eq!(expected, Some(leader));
        // The others clear of the house and of one another.
        let house = w.buildings[0].obstacle.as_ref().unwrap();
        for (i, &u) in units.iter().enumerate() {
            let me = spot(w.units[u].position, FACING, w.units[u].shape);
            assert!(!house.overlaps(&me));
            for &v in &units[i + 1..] {
                assert!(crate::distance(w.units[u].position, w.units[v].position) >= 2.0);
            }
        }
    }

    /// Player 1, at war with player 2, with an operation that summons
    /// riflemen on anything, and a rifleman of each side's by a building
    /// of each's.
    fn decoying() -> World {
        let rifles = || soldier(vec![rifle(12.0, 1.0)]);
        let mut w = battle(&[1, 2], vec![rifles(), rifles()], at_war());
        let id = Id::from("decoys");
        let mut decoys = truck();
        decoys.template = Id::from("decoys");
        decoys.unpacks = None;
        decoys.members[0].fighter = Some(rifles());
        w.rules.raisable.insert(id.clone(), decoys);
        (w.rules.operations).insert(id.clone(), crate::testing::summoning("decoys"));
        let anything = tgdata::Targets {
            required: vec![Id::from("body")],
            excluded: vec![Id::from("invulnerable")],
        };
        w.rules.operation_targets.insert(id.clone(), anything);
        w.lead(1, 1000.0, None, vec![SpecialOp::new(id, 100.0, 0.0)]);
        with_buildings(w, &[building(20, 1, AT), building(21, 2, [60.0, 60.0])])
    }

    /// Has player 1 summon on `on`, returning the order what comes has
    /// and the one unit it's after.
    fn first_order(w: &mut World, on: Option<Piece>) -> (Order, Option<usize>) {
        let at = [45.0, 45.0];
        let operation = 0;
        w.apply(1, Command::Operate { operation, at, on }).unwrap();
        let o = w.organizations.last().unwrap();
        (o.order, o.task.quarry)
    }

    #[test]
    fn a_summon_attacks_the_enemy_its_operation_was_given_on() {
        // `special-ops#summon-first-target`
        let mut w = decoying();
        let theirs = Piece::Building(1);
        // Even if something's damaged it.
        w.buildings[1].struck = Some(struck(1, Some(Target::Unit(0)), w.time));
        let after = (Order::Pursue(theirs), None);
        assert_eq!(first_order(&mut w, Some(theirs)), after);
    }

    #[test]
    fn a_summon_given_on_anything_else_attacks_what_last_damaged_it() {
        // `special-ops#summon-first-target`
        let mut w = decoying();
        let ours = Some(Piece::Building(0));
        let (idle, _) = first_order(&mut w, None);
        assert!(!matches!(idle, Order::Pursue(_)));
        assert_eq!(first_order(&mut w, ours), (idle, None));
        w.buildings[0].struck = Some(struck(2, Some(Target::Unit(1)), w.time));
        let after = (Order::Pursue(Piece::Organization(1)), Some(1));
        assert_eq!(first_order(&mut w, ours), after);
        // Aimed at the ground beside it, it's given no order.
        assert_eq!(first_order(&mut w, None), (idle, None));
        // Nor is it once what did it is gone, or for a strike's damage.
        w.units[1].die(w.time);
        assert_eq!(first_order(&mut w, ours), (idle, None));
        w.buildings[0].struck = Some(struck(2, None, w.time));
        assert_eq!(first_order(&mut w, ours), (idle, None));
    }

    #[test]
    fn a_summon_given_on_what_can_no_longer_be_targeted_is_called_off() {
        // `special-ops#clicked-thing-refused`
        let mut w = decoying();
        w.buildings[1].fighter.targetable = false;
        for on in [Piece::Building(1), Piece::Building(9)] {
            let spent = w.experience(1);
            let operate = Command::Operate {
                operation: 0,
                at: AT,
                on: Some(on),
            };
            assert_eq!(w.apply(1, operate), Err(Refused::Unable));
            assert_eq!(w.experience(1), spent);
            assert!(w.summoned.is_empty());
        }
    }

    #[test]
    fn a_summoned_regiment_is_commanded_only_if_its_controllable() {
        // `special-ops#controllable`
        for controllable in [false, true] {
            let mut w = with_buildings(summoning(false, None), &[]);
            summons_tanks(&mut w);
            let Some(Operation::Summon(s)) =
                w.rules.operations.get_mut(&Id::from("reorganization"))
            else {
                unreachable!()
            };
            s.controllable = controllable;
            w.apply(1, summon(AT)).unwrap();
            let r = w.organizations.len() - 1;
            assert_eq!(w.commands(1, r), controllable);
            // A trigger's orders reach it either way.
            w.triggers.ordering = true;
            assert!(w.commands(1, r));
        }
    }

    #[test]
    fn a_summoned_lone_unit_is_commanded_only_if_its_controllable() {
        // `special-ops#controllable`
        for controllable in [false, true] {
            let mut w = summoning(false, None);
            let operation = Id::from("reorganization");
            let Some(Operation::Summon(s)) = w.rules.operations.get_mut(&operation) else {
                unreachable!()
            };
            s.controllable = controllable;
            w.apply(1, summon(AT)).unwrap();
            let r = w.organizations.len() - 1;
            assert!(w.lone(r));
            assert_eq!(w.commands(1, r), controllable);
        }
    }

    #[test]
    fn the_main_land_is_the_largest_body_of_land() {
        let mut w = summoning(false, None);
        // Water down x = 10 cuts off a smaller strip to the west.
        for y in 0..32 {
            w.pathing.set(Tile { x: 10, y }, Domain::Naval);
        }
        if let Some(Operation::Summon(s)) = w.rules.operations.get_mut(&Id::from("reorganization"))
        {
            s.main_land = true;
        }
        let refused = [[10.0, 30.0], [21.0, 30.0], [-5.0, 30.0]];
        for at in refused {
            assert_eq!(w.apply(1, summon(at)), Err(Refused::Misplaced), "{at:?}");
        }
        assert_eq!(w.experience(1), Some(1000.0));
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.summoned.len(), 1);
    }

    #[test]
    fn one_at_a_time_waits_for_what_it_summoned_to_go() {
        let mut w = summoning(true, None);
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.check(1, &summon(AT)), Err(Refused::Summoned));
        // Not even in other hands.
        let r = w.organizations.len() - 1;
        w.organizations[r].owner = 2;
        assert_eq!(w.check(1, &summon(AT)), Err(Refused::Summoned));
        let u = w.organizations[r].units[0];
        w.units[u].die(w.time);
        assert_eq!(w.check(1, &summon(AT)), Ok(()));
    }

    #[test]
    fn a_unique_summon_waits_while_its_side_owns_the_like() {
        let mut w = summoning(false, Some("provides_corps"));
        let corps = tgdata::Kind {
            flags: vec![Id::from("provides_corps")],
            ..kind(&[])
        };
        w.rules.kinds.insert(Id::from("truck"), corps.clone());
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.check(1, &summon(AT)), Err(Refused::Summoned));
        // One taken from it frees it.
        let r = w.organizations.len() - 1;
        w.organizations[r].owner = 2;
        assert_eq!(w.check(1, &summon(AT)), Ok(()));
        // As does what the side owns of its own.
        let hq = building_of("corps_hq", 9, 1, [10.0, 10.0]);
        w.rules.kinds.insert(Id::from("corps_hq"), corps);
        w.add_buildings(&[hq]);
        assert_eq!(w.check(1, &summon(AT)), Err(Refused::Summoned));
    }

    #[test]
    fn a_summon_with_nowhere_to_go_is_spent_and_told() {
        let mut big = building(9, 2, AT);
        let wide = Shape::Rect {
            width: 30.0,
            height: 30.0,
        };
        let obstacle = big.obstacle.as_mut().unwrap();
        (obstacle.shape, obstacle.soft) = (wide, wide);
        let mut w = with_buildings(summoning(false, None), &[big]);
        let before = w.organizations.len();
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.organizations.len(), before);
        assert_eq!(w.experience(1), Some(900.0));
        let failed = Notice::SummonFailed {
            player: 1,
            template: Id::from("truck"),
        };
        assert_eq!(w.take_notices(), [failed]);
    }

    /// Has what's summoned flown in by a plane.
    fn flown(w: &mut World, template: &str) {
        w.rules.airlifts.insert(Id::from(template), airlift());
    }

    #[test]
    fn regiments_with_a_transport_are_flown_straight_to_where_theyre_aimed() {
        let mut w = with_buildings(summoning(true, None), &[building(9, 2, AT)]);
        let company = crate::testing::raised_company(&mut w, 0);
        w.rules.raisable.insert(Id::from("company"), company);
        if let Some(Operation::Summon(s)) = w.rules.operations.get_mut(&Id::from("reorganization"))
        {
            s.template = Id::from("company");
        }
        flown(&mut w, "company");
        // The house there is no reason to look elsewhere.
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.experience(1), Some(900.0));
        let plane = &w.deliveries[0];
        assert_eq!((plane.owner, plane.target, plane.hq), (1, AT, None));
        assert!(w.organizations.is_empty() && w.take_notices().is_empty());
        // Nothing waits on it, though the operation is one at a time.
        assert!(w.summoned.is_empty());
        // It comes down on the house and walks round to beside it.
        for _ in 0..500 {
            w.tick();
        }
        let r = w.organizations.len() - 1;
        assert_eq!(w.organizations[r].owner, 1);
        assert!(!w.organizations[r].arriving);
        assert!(crate::distance(w.leader_position(r), AT) < 6.0);
        // In along x from the far edge, x = 0 being nearer.
        let to = [10.0, AT[1]];
        w.apply(1, summon(to)).unwrap();
        let plane = &w.deliveries[1];
        let size = w.pathing.size();
        assert_eq!(plane.position, [(size - CELL_SIZE).next_down(), to[1]]);
        assert_eq!(plane.facing, [-1.0, 0.0]);
    }

    #[test]
    fn single_things_with_a_transport_are_flown_to_the_nearest_clear_spot() {
        let mut w = with_buildings(summoning(false, None), &[building(9, 2, AT)]);
        flown(&mut w, "truck");
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.deliveries[0].target, [AT[0], AT[1] - 4.0]);
        assert!(w.organizations.is_empty());
        // With nowhere to go, no plane is sent.
        let mut w = summoning(false, None);
        w.pathing = Pathing::uniform(32, Domain::Naval);
        flown(&mut w, "truck");
        w.apply(1, summon(AT)).unwrap();
        assert!(w.deliveries.is_empty());
        assert_eq!(w.experience(1), Some(900.0));
        let failed = Notice::SummonFailed {
            player: 1,
            template: Id::from("truck"),
        };
        assert_eq!(w.take_notices(), [failed]);
    }

    /// A world whose player 1 has an operation summoning a crate, which
    /// blocks and can't move.
    fn crating(controllable: bool) -> World {
        let mut w = with_buildings(summoning(true, None), &[building(9, 2, AT)]);
        if let Some(Operation::Summon(s)) = w.rules.operations.get_mut(&Id::from("reorganization"))
        {
            s.template = Id::from("crate");
            s.controllable = controllable;
        }
        let mut made = building_of("crate", 0, 0, [0.0, 0.0]);
        made.fighter.destructible = true;
        made.fighter.targetable = true;
        w.rules.drops.insert(Id::from("crate"), made);
        w
    }

    #[test]
    fn a_crate_is_put_down_at_the_nearest_clear_spot_for_nobody_to_command() {
        // `special-ops#controllable`, `special-ops#nearest-clear-spot`
        for controllable in [false, true] {
            let mut w = crating(controllable);
            let Some(Operation::Summon(s)) = w.rules.operations.get(&Id::from("reorganization"))
            else {
                unreachable!()
            };
            let expected = w.summon_spot(s, AT);
            w.apply(1, summon(AT)).unwrap();
            let crated = &w.buildings[1];
            assert_eq!((crated.template.as_str(), crated.owner), ("crate", 1));
            assert_ne!(crated.position, AT);
            assert_eq!(expected, Some(crated.position));
            assert_eq!(crated.facing, FACING);
            assert_eq!(w.uncommanded(1), !controllable);
            // Held to one at a time, the operation waits for it to go.
            assert_eq!(w.check(1, &summon(AT)), Err(Refused::Summoned));
            w.remove(1, crate::State::Destroyed(w.time));
            assert_eq!(w.check(1, &summon(AT)), Ok(()));
        }
    }

    #[test]
    fn an_ethereal_thing_goes_exactly_where_its_aimed() {
        // `special-ops#ethereal-placement`
        let mut w = crating(false);
        let body = crate::Body {
            shape: Shape::Circle { radius: 0.5 },
            water: false,
            ethereal: true,
        };
        w.rules.bodies.insert(Id::from("crate"), body);
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.buildings[1].position, AT);
        // But not off the map.
        w.summoned.clear();
        w.apply(1, summon([-5.0, 30.0])).unwrap();
        assert_eq!(w.buildings.len(), 2);
        let failed = |n: &Notice| matches!(n, Notice::SummonFailed { .. });
        assert!(w.take_notices().iter().any(failed));
    }

    #[test]
    fn a_thing_that_blocks_nothing_needs_no_room() {
        // `objects#non-blocking-room`
        let mut w = crating(false);
        let crate_ = w.rules.drops.get_mut(&Id::from("crate")).unwrap();
        crate_.obstacle = None;
        w.apply(1, summon(AT)).unwrap();
        assert_eq!(w.buildings[1].position, AT);
    }

    #[test]
    fn a_crate_clears_the_scenery_it_stands_on() {
        // `objects#scenery-cleared`
        let mut w = crating(false);
        let tree = |at| spot(at, FACING, Some(Shape::Circle { radius: 0.5 }));
        let at = [40.0, 40.0];
        w.clearable = vec![(70, tree(at)), (71, tree([50.0, 50.0]))];
        w.apply(1, summon(at)).unwrap();
        assert_eq!(w.buildings[1].position, at);
        assert_eq!(w.cleared, [70]);
    }

    #[test]
    fn a_crate_flown_in_isnt_marked_and_holds_nothing_back() {
        // `special-ops#controllable`, `special-ops#waiting-on-summon`
        let mut w = crating(false);
        flown(&mut w, "crate");
        let at = [40.0, 40.0];
        w.clearable = vec![(70, spot(at, FACING, Some(Shape::Circle { radius: 0.5 })))];
        w.apply(1, summon(at)).unwrap();
        assert_eq!((w.buildings.len(), w.deliveries.len()), (1, 1));
        assert_eq!(w.check(1, &summon(AT)), Ok(()));
        crate::testing::run_until(&mut w, 60.0, |w| w.buildings.len() > 1);
        assert!(!w.buildings[1].uncommanded);
        // It clears the scenery it lands on, once it's down
        // (`objects#scenery-cleared`).
        assert!(w.cleared.is_empty());
        crate::testing::run_until(&mut w, 60.0, |w| w.buildings[1].descent.is_none());
        assert_eq!(w.cleared, [70]);
    }
}
