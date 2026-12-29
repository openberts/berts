//! A settlement's walls going up piece by piece: "Walls" in
//! `docs/spec/settlements.toml`. Its workers' part in that is among their
//! other [work](World::keep_denizens).

use tgdata::{Id, SettlementPlan, WallPiece};
use tgmap::Domain;

use crate::delivery::spot;
use crate::{State, World};

/// The order a settlement goes round its wall's places in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Round {
    first: usize,
    backwards: bool,
}

crate::hash::digest!(Round { first, backwards });

impl World {
    /// Sees to each settlement's corners, and once a second has those that
    /// need no workers for their walls start what's missing and upgrade
    /// what's below their level
    /// ([settlements#walls-without-workers]).
    ///
    /// [settlements#walls-without-workers]: ../../../docs/spec/settlements.toml
    pub(crate) fn keep_walls(&mut self) {
        for s in 0..self.settlements.len() {
            let Some(b) = self
                .centre_of(s)
                .filter(|_| !self.settlements[s].walls.is_empty())
            else {
                continue;
            };
            let due = self.on_beat(s);
            let tended = (self.rules.regrowths).contains_key(&self.settlements[s].template);
            if due && tended && self.walled(s, b) && self.buildings[b].besieged.is_none() {
                for place in self.wall_round(s) {
                    match self.wall_there(s, place) {
                        Some(_) => _ = self.start_wall_upgrade(s, b, place),
                        None => _ = self.start_wall(s, b, place),
                    }
                }
            }
            self.keep_corners(s, b);
        }
    }

    fn plan_of(&self, s: usize) -> Option<&SettlementPlan> {
        self.rules.zones.plans.get(&self.settlements[s].template)
    }

    /// Whether the settlement at `s`, centred on the building at `b`, is of
    /// a level that has walls.
    pub(crate) fn walled(&self, s: usize, b: usize) -> bool {
        self.plan_of(s).is_some_and(|plan| {
            let level = plan.level_of(&self.buildings[b].template);
            level.is_some_and(|l| l > 0 || plan.walled_at_first)
        })
    }

    pub(crate) fn is_corner(&self, s: usize, place: usize) -> bool {
        (self.plan_of(s).and_then(|p| p.places.get(place)))
            .is_some_and(|p| p.piece == WallPiece::Corner)
    }

    /// The level the piece of `template` at a wall place of the settlement
    /// at `s` is of: the highest of those that share it.
    fn wall_level(&self, s: usize, place: usize, template: &Id) -> Option<usize> {
        let plan = self.plan_of(s)?;
        let kind = plan.places.get(place)?.piece as usize;
        (plan.levels.iter()).rposition(|l| l.pieces[kind].as_ref() == Some(template))
    }

    /// What the piece at a wall place of a settlement at `level` is made of.
    fn piece_at_level(&self, s: usize, place: usize, level: usize) -> Option<&Id> {
        let plan = self.plan_of(s)?;
        let kind = plan.places.get(place)?.piece as usize;
        plan.levels.get(level)?.pieces[kind].as_ref()
    }

    /// Starts upgrading the standing piece at a wall place of the
    /// settlement at `s`, centred on the building at `b`, if it's of a
    /// lower level's: free, and straight to the settlement's own. Returns
    /// whether it did ([settlements#when-walls-stand]).
    ///
    /// [settlements#when-walls-stand]: ../../../docs/spec/settlements.toml
    pub(crate) fn start_wall_upgrade(&mut self, s: usize, b: usize, place: usize) -> bool {
        let level = (self.plan_of(s)).and_then(|p| p.level_of(&self.buildings[b].template));
        let Some((level, piece)) = level.zip(self.wall_there(s, place)) else {
            return false;
        };
        let wall = &self.buildings[piece];
        if wall.gone() || wall.going_up() {
            return false;
        }
        let into = self.piece_at_level(s, place, level).cloned();
        let below = (self.wall_level(s, place, &wall.template)).is_some_and(|l| l < level);
        let Some(into) = into.filter(|into| below && *into != wall.template) else {
            return false;
        };
        self.start_upgrade(piece, into, 0.0);
        true
    }

    /// The piece at a wall place of the settlement at `s`, a site or a
    /// wreck included, by index into [`World::buildings`].
    pub(crate) fn wall_there(&self, s: usize, place: usize) -> Option<usize> {
        let id = (*self.settlements[s].walls.get(place)?)?;
        let b = self.buildings.iter().position(|b| b.id == id)?;
        self.building_on_map(b).then_some(b)
    }

    /// The wall places of the settlement at `s`, in the order it sees to
    /// them: from a place and a way round it picks once, at random
    /// ([settlements#wall-order]).
    ///
    /// [settlements#wall-order]: ../../../docs/spec/settlements.toml
    pub(crate) fn wall_round(&mut self, s: usize) -> Vec<usize> {
        let (id, count) = (self.settlements[s].id, self.settlements[s].walls.len());
        let round = match self.wall_rounds.get(&id) {
            Some(&round) => round,
            None => {
                let first = (self.chance() * count as f32) as usize;
                let backwards = self.chance() < 0.5;
                *(self.wall_rounds.entry(id)).or_insert(Round { first, backwards })
            }
        };
        let step = |i: usize| match round.backwards {
            true => count - i,
            false => i,
        };
        (0..count)
            .map(|i| (round.first + step(i)) % count)
            .collect()
    }

    /// Puts up the site of the piece missing at a wall place of the
    /// settlement at `s`, centred on the building at `b`, returning its
    /// index; none where something's in its way.
    pub(crate) fn start_wall(&mut self, s: usize, b: usize, place: usize) -> Option<usize> {
        let piece = self.put_up_wall(s, b, place)?;
        let site = &mut self.buildings[piece];
        (site.constructing, site.health) = (true, 1.0);
        Some(piece)
    }

    /// Stands a whole piece of the settlement's level at a wall place, as
    /// [`start_wall`](Self::start_wall) does a site.
    fn put_up_wall(&mut self, s: usize, b: usize, place: usize) -> Option<usize> {
        let plan = self.plan_of(s)?;
        let spec = *plan.places.get(place)?;
        let level = plan.level_of(&self.buildings[b].template)?;
        let template = plan.levels[level].pieces[spec.piece as usize].as_ref()?;
        let mut piece = self.rules.wall_buildings.get(template)?.clone();
        let centre = self.buildings[b].position;
        let at = [centre[0] + spec.at[0], centre[1] + spec.at[1]];
        let owner = self.settlements[s].owner;
        // Its neighbours stand right up against it.
        let walls = &self.settlements[s].walls;
        let others = (self.buildings.iter())
            .filter(|o| !o.gone() && !walls.contains(&Some(o.id)))
            .filter_map(|o| o.obstacle.as_ref())
            .chain(&self.scenery);
        let enemies = self.unit_spots(|u| self.in_way_of(owner, u));
        let ground = spot(at, spec.facing, Some(spec.shape));
        if !(self.pathing).room_for(&ground, Domain::Land, others.chain(&enemies)) {
            return None;
        }
        (piece.id, piece.owner) = (self.take_ids(1), owner);
        self.set_down(&mut piece, at, spec.facing);
        if let Some(o) = &piece.obstacle {
            self.clear_under(o);
        }
        let i = self.buildings.len();
        self.push_buildings(std::slice::from_ref(&piece), true);
        self.settlements[s].walls[place] = Some(piece.id);
        Some(i)
    }

    /// Has each corner of the settlement at `s`, centred on the building at
    /// `b`, come, go or be upgraded as a piece beside it is put up, is
    /// upgraded or leaves the map
    /// ([settlements#wall-corners]).
    ///
    /// [settlements#wall-corners]: ../../../docs/spec/settlements.toml
    fn keep_corners(&mut self, s: usize, b: usize) {
        let count = self.settlements[s].walls.len();
        let now: Vec<Option<usize>> = (0..count).map(|p| self.wall_there(s, p)).collect();
        let ids = (now.iter())
            .map(|p| p.map(|i| (self.buildings[i].id, self.buildings[i].template.clone())))
            .collect::<Vec<_>>();
        let id = self.settlements[s].id;
        let before = self.walls_seen.insert(id, ids.clone());
        // At first it's all as the map had it.
        let Some(before) = before.filter(|b| *b != ids) else {
            return;
        };
        for place in (0..count)
            .filter(|&p| self.is_corner(s, p))
            .collect::<Vec<_>>()
        {
            let beside = [(place + count - 1) % count, (place + 1) % count];
            if beside.iter().all(|&p| before[p] == ids[p]) {
                continue;
            }
            let alone = beside.iter().all(|&p| now[p].is_none());
            match now[place] {
                Some(corner) if alone && !self.buildings[corner].gone() => {
                    self.remove(corner, State::Sold(self.time));
                }
                None if !alone && self.walled(s, b) => {
                    self.put_up_wall(s, b, place);
                }
                Some(corner) if !alone => self.raise_corner(s, b, place, corner),
                _ => {}
            }
        }
    }

    /// Upgrades the piece `corner` at a corner of the settlement at `s`,
    /// centred on the building at `b`, at once, if it's of a lower level
    /// than the settlement and those beside it, to the lower of theirs.
    fn raise_corner(&mut self, s: usize, b: usize, place: usize, corner: usize) {
        let count = self.settlements[s].walls.len();
        let level_at = |place: usize| {
            let piece = &self.buildings[self.wall_there(s, place)?];
            self.wall_level(s, place, &piece.template)
        };
        let beside = [(place + count - 1) % count, (place + 1) % count];
        let lower = beside.into_iter().filter_map(level_at).min();
        let own = (self.plan_of(s)).and_then(|p| p.level_of(&self.buildings[b].template));
        let to = lower.zip(own).map(|(lower, own)| lower.min(own));
        let piece = &self.buildings[corner];
        if piece.gone() || piece.constructing || level_at(place) >= to {
            return;
        }
        let into = to.and_then(|to| self.piece_at_level(s, place, to)).cloned();
        if let Some(into) = into {
            self.buildings[corner].upgrading = None;
            self.become_upgraded(corner, &into);
        }
    }

    /// Starts every missing piece of the settlement at `s`, corners and all,
    /// if its wall goes up as one and any but a corner is missing. Returns
    /// whether it started any ([settlements#connected-wall]).
    ///
    /// [settlements#connected-wall]: ../../../docs/spec/settlements.toml
    pub(crate) fn start_ring(&mut self, s: usize, b: usize) -> bool {
        let missing: Vec<usize> = (0..self.settlements[s].walls.len())
            .filter(|&p| self.wall_there(s, p).is_none())
            .collect();
        let connected = self.plan_of(s).is_some_and(|p| p.connected);
        if !connected || missing.iter().all(|&p| self.is_corner(s, p)) {
            return false;
        }
        let mut started = false;
        for place in missing {
            started |= self.start_wall(s, b, place).is_some();
        }
        started
    }

    /// A piece of the settlement at `s`, not a corner, that `fits`, picked
    /// at random.
    pub(crate) fn any_piece(
        &mut self,
        s: usize,
        fits: impl Fn(&World, usize) -> bool,
    ) -> Option<usize> {
        let pieces: Vec<usize> = (0..self.settlements[s].walls.len())
            .filter(|&p| !self.is_corner(s, p))
            .filter_map(|p| self.wall_there(s, p))
            .filter(|&i| fits(self, i))
            .collect();
        let pick = (self.chance() * pieces.len() as f32) as usize;
        pieces.get(pick).copied()
    }

    /// The other pieces standing of the wall the one at `b` is part of, if
    /// they share one health ([settlements#connected-wall]).
    ///
    /// [settlements#connected-wall]: ../../../docs/spec/settlements.toml
    pub(crate) fn ring_of(&self, b: usize) -> Vec<usize> {
        if !(self.rules.zones.wall_pieces).contains(&self.buildings[b].template) {
            return Vec::new();
        }
        let id = self.buildings[b].id;
        let settlement =
            (0..self.settlements.len()).find(|&s| self.settlements[s].walls.contains(&Some(id)));
        let connected = settlement.filter(|&s| self.plan_of(s).is_some_and(|p| p.connected));
        let Some(s) = connected else {
            return Vec::new();
        };
        let walls = &self.settlements[s].walls;
        (self.buildings.iter().enumerate())
            .filter(|&(i, o)| i != b && !o.gone() && walls.contains(&Some(o.id)))
            .map(|(i, _)| i)
            .collect()
    }

    /// Gives the rest of its [ring](Self::ring_of) the health the wall piece
    /// at `b` has come to, which brings them down with it at none.
    pub(crate) fn share_ring_health(&mut self, b: usize) {
        let health = self.buildings[b].health;
        for o in self.ring_of(b) {
            self.buildings[o].health = health.min(self.building_max_health(o));
        }
    }
}
