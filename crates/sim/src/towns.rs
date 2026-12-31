//! What a settlement's structures and walls do together with its centre:
//! "When a centre goes" and gates in "Walls" in
//! `docs/spec/settlements.toml`.

use std::borrow::Cow;

use map::{Obstacle, Pathing};

use crate::{State, World};

impl World {
    /// The structures and wall pieces of the settlement at `settlement`
    /// that are still there, by index into [`World::buildings`].
    fn town_of(&self, settlement: usize) -> Vec<usize> {
        let ids: Vec<u32> = self.settlements[settlement].town().collect();
        (self.buildings.iter().enumerate())
            .filter(|(_, b)| !b.gone() && ids.contains(&b.id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether the building at `b` is a settlement's centre, or one of its
    /// structures or wall pieces.
    pub(crate) fn in_settlement(&self, b: usize) -> bool {
        self.home_settlement(b).is_some()
    }

    /// The settlement the building at `b` is of, as its centre, a structure
    /// or a wall piece, by index into [`World::settlements`].
    pub(crate) fn home_settlement(&self, b: usize) -> Option<usize> {
        let id = self.buildings[b].id;
        (self.settlements.iter()).position(|s| s.centre == id || s.town().any(|t| t == id))
    }

    /// The structures of the settlement at `settlement` on the map, sites
    /// included, by index into [`World::buildings`].
    pub(crate) fn structures_of(&self, settlement: usize) -> Vec<usize> {
        let ids = &self.settlements[settlement].structures;
        (self.buildings.iter().enumerate())
            .filter(|(_, b)| !b.gone() && ids.contains(&b.id))
            .map(|(i, _)| i)
            .collect()
    }

    /// The centre, structures and wall pieces of the settlement at
    /// `settlement` on the map, sites included, by index into
    /// [`World::buildings`].
    pub(crate) fn parts_of(&self, settlement: usize) -> impl Iterator<Item = usize> + '_ {
        let s = &self.settlements[settlement];
        (self.buildings.iter().enumerate())
            .filter(|(_, b)| !b.gone() && (s.centre == b.id || s.town().any(|t| t == b.id)))
            .map(|(b, _)| b)
    }

    /// The combat value of the settlement at `settlement` as it stands and
    /// in full: its centre's, structures' and wall pieces', stock included.
    pub(crate) fn settlement_value(&self, settlement: usize) -> (f32, f32) {
        self.parts_of(settlement)
            .map(crate::Target::Building)
            .map(|t| (self.current_target_value(t), self.full_target_value(t)))
            .fold((0.0, 0.0), |(now, full), (n, f)| (now + n, full + f))
    }

    /// The centre of the settlement at `settlement`, by index into
    /// [`World::buildings`], while it or its wreck is on the map.
    pub fn centre_there(&self, settlement: usize) -> Option<usize> {
        self.building_there(self.settlements[settlement].centre)
    }

    /// The finished piece at a wall place of the settlement at
    /// `settlement`, likewise. A wreck still holds its place
    /// ([settlements#placeholder-decal-shown]).
    ///
    /// [settlements#placeholder-decal-shown]: ../../../docs/spec/settlements.toml
    pub fn wall_piece(&self, settlement: usize, place: usize) -> Option<usize> {
        let id = *self.settlements[settlement].walls.get(place)?;
        self.building_there(id?)
            .filter(|&b| !self.buildings[b].constructing)
    }

    fn building_there(&self, id: u32) -> Option<usize> {
        let b = self.buildings.iter().position(|b| b.id == id)?;
        self.building_on_map(b).then_some(b)
    }

    /// Clears away what goes with the building at `b`, just taken off the
    /// map, if it was a settlement's centre: everything
    /// ([settlements#settlement-removed]), or if it died, its walls and
    /// what structures can be sold or cancelled ([settlements#centre-dies]).
    ///
    /// [settlements#settlement-removed]: ../../../docs/spec/settlements.toml
    /// [settlements#centre-dies]: ../../../docs/spec/settlements.toml
    pub(crate) fn clear_town(&mut self, b: usize) {
        let Some(s) = self.settlement_of(b) else {
            return;
        };
        match self.buildings[b].state {
            State::Destroyed(_) => {
                self.clear_structures(s);
                self.clear_walls(s);
            }
            State::Sold(_) => self.clear_all(s),
            _ => {}
        }
    }

    /// Takes off the map what's left of the settlements whose centres'
    /// wrecks have gone ([settlements#settlement-removed]).
    ///
    /// [settlements#settlement-removed]: ../../../docs/spec/settlements.toml
    pub(crate) fn clear_towns(&mut self) {
        for s in 0..self.settlements.len() {
            if self.centre_there(s).is_none() {
                self.clear_all(s);
            }
        }
    }

    fn clear_all(&mut self, s: usize) {
        for i in self.town_of(s) {
            self.remove(i, State::Sold(self.time));
        }
    }

    fn clear_walls(&mut self, s: usize) {
        let walls = self.settlements[s].walls.clone();
        for i in self.town_of(s) {
            if walls.contains(&Some(self.buildings[i].id)) {
                self.remove(i, State::Sold(self.time));
            }
        }
    }

    /// Cancels a settlement's sites and sells its finished structures, for
    /// the side that owns them ([settlements#structures-cleared]).
    ///
    /// [settlements#structures-cleared]: ../../../docs/spec/settlements.toml
    fn clear_structures(&mut self, s: usize) {
        let structures = self.settlements[s].structures.clone();
        for i in self.town_of(s) {
            let building = &self.buildings[i];
            if !structures.contains(&building.id) {
                continue;
            }
            if building.constructing {
                // Refused only for one that isn't its owner's site.
                _ = self.cancel_construction(building.owner, i);
            } else if self.sells(i) {
                self.drop_upgrade(i);
                self.sell(i);
            }
        }
    }

    /// Has the settlement centred on the building at `b`, if it's one's
    /// centre, go to `owner` with it: its walls, and its structures unless
    /// it's `captured`, when they're cleared first
    /// ([settlements#centre-captured]).
    ///
    /// [settlements#centre-captured]: ../../../docs/spec/settlements.toml
    pub(crate) fn hand_town_over(&mut self, b: usize, owner: u32, captured: bool) {
        let Some(s) = self.settlement_of(b) else {
            return;
        };
        if captured {
            self.clear_structures(s);
        }
        self.settlements[s].owner = owner;
        self.join_side(self.settlements[s].id);
        for i in self.town_of(s) {
            if captured {
                self.turn_out(i);
            }
            self.hand_over(i, owner);
        }
    }

    /// The gates that let `player`'s units through: its friends'
    /// ([settlements#gates-let-friends-through]).
    ///
    /// [settlements#gates-let-friends-through]: ../../../docs/spec/settlements.toml
    pub(crate) fn gates_open_to(&self, player: u32) -> impl Iterator<Item = (usize, &Obstacle)> {
        let gates = &self.rules.zones.gates;
        (self.buildings.iter().enumerate())
            .filter(|(_, b)| !gates.is_empty() && !b.gone() && gates.contains(&b.template))
            .filter(move |(_, b)| self.sides.friendly(player, b.owner))
            .filter_map(|(i, b)| Some((i, b.obstacle.as_ref()?)))
    }

    /// The ground as `player`'s units find their way over it, through the
    /// gates open to them.
    pub(crate) fn pathing_through_gates(&self, player: u32) -> Cow<'_, Pathing> {
        let gates: Vec<&Obstacle> = self.gates_open_to(player).map(|(_, o)| o).collect();
        match gates.is_empty() {
            true => Cow::Borrowed(&self.pathing),
            false => Cow::Owned(self.pathing.without(gates)),
        }
    }
}

#[cfg(test)]
mod tests {
    use data::{Id, Shape};
    use map::{Domain, Tile};

    use crate::bumping::{Others, Surroundings};
    use crate::testing::*;
    use crate::{State, World};

    /// Player 1's town: a centre 50 at 40,40, a mill 51 that sells for 20,
    /// a shrine 52 that can't be sold, a mill 53 still being built, a wall
    /// 54 and a gate 55, and a mill 56 that's no part of it.
    fn town() -> World {
        let of = |t, id, x, y| building_of(t, id, 1, [x, y]);
        let buildings = [
            of("village", 50, 40.0, 40.0),
            of("mill", 51, 50.0, 40.0),
            of("shrine", 52, 50.0, 50.0),
            of("mill", 53, 40.0, 50.0),
            of("wall", 54, 30.0, 40.0),
            of("gate", 55, 30.0, 30.0),
            of("mill", 56, 60.0, 60.0),
        ];
        let mut w = with_buildings(open_ground(), &buildings);
        w.buildings[3].constructing = true;
        w.settlements.push(map::Settlement {
            id: 60,
            template: "settlement".into(),
            owner: 1,
            centre: 50,
            structures: vec![51, 52, 53],
            walls: vec![Some(54), None, Some(55)],
            layout: None,
        });
        let cost = data::Economy {
            cost: amounts(&[("money", 40.0)]),
            ..Default::default()
        };
        w.rules.economies.insert(Id::from("mill"), cost);
        w.rules.economy.resources = aa_resources();
        w.rules.economy.sell_factor = 0.5;
        w.rules.sellable.insert("mill".into());
        w.rules.zones.gates.insert("gate".into());
        w.rules.remains.insert("village".into(), [3.0, 3.0]);
        w
    }

    /// The ids of the buildings still there.
    fn left(w: &World) -> Vec<u32> {
        (w.buildings.iter())
            .filter(|b| !b.gone())
            .map(|b| b.id)
            .collect()
    }

    #[test]
    fn a_fallen_centre_takes_its_walls_and_what_sells_with_it() {
        let mut w = town();
        w.remove(0, State::Destroyed(w.time));
        assert_eq!(left(&w), [52, 56]);
        let sold: Vec<_> = (w.notices.iter())
            .filter_map(|n| match n {
                crate::Notice::Sold { building, paid, .. } => Some((*building, *paid)),
                _ => None,
            })
            .collect();
        assert_eq!(sold, [(1, 20.0)]);
        // The rest goes once its wreck does.
        w.clear_towns();
        assert_eq!(left(&w), [52, 56]);
        w.time = w.remains_gone_at(0).unwrap();
        w.clear_towns();
        assert_eq!(left(&w), [56]);
    }

    #[test]
    fn a_wall_place_is_held_by_a_finished_piece_and_then_its_wreck() {
        let mut w = town();
        w.rules.remains.insert("wall".into(), [1.0, 4.0]);
        assert_eq!(
            [0, 1, 2, 3].map(|p| w.wall_piece(0, p)),
            [Some(4), None, Some(5), None]
        );
        w.buildings[5].constructing = true;
        assert_eq!(w.wall_piece(0, 2), None);
        w.remove(4, State::Destroyed(w.time));
        w.time += 4.9;
        assert_eq!(w.wall_piece(0, 0), Some(4));
        w.time += 0.2;
        assert_eq!(w.wall_piece(0, 0), None);
    }

    #[test]
    fn a_centre_taken_off_the_map_takes_everything_unsold() {
        let mut w = town();
        w.remove(0, State::Sold(w.time));
        assert_eq!(left(&w), [56]);
        assert!(!(w.notices.iter()).any(|n| matches!(n, crate::Notice::Sold { .. })));
    }

    #[test]
    fn a_captured_centre_brings_its_walls_and_what_cant_be_sold() {
        let mut w = town();
        w.change_hands(0, 2);
        assert_eq!(left(&w), [50, 52, 54, 55, 56]);
        let owners: Vec<u32> = (w.buildings.iter())
            .filter(|b| !b.gone())
            .map(|b| b.owner)
            .collect();
        assert_eq!(owners, [2, 2, 2, 2, 1]);
        assert_eq!(w.settlements[0].owner, 2);
    }

    #[test]
    fn a_gate_lets_only_its_owners_friends_through() {
        let mut w = town();
        for owner in [1, 2] {
            let mut m = member(owner, [30.0, 20.0], 4.0);
            m.shape = Some(Shape::Circle { radius: 0.5 });
            w.add_new_organization(organization(owner, "squad", owner, m));
        }
        let around = Surroundings::new(&w);
        let drives = |u, y| w.drives_clear(&around, u, ([30.0, 20.0], [30.0, y]), Others::None);
        assert!(drives(0, 33.0));
        assert!(!drives(1, 33.0));
        // A wall lets no one through.
        assert!(!drives(0, 40.0));
        let open = |player| {
            let gate = Tile::at([30.0, 30.0]);
            (w.pathing_through_gates(player)).passable(gate, Domain::Land)
        };
        assert!(open(1));
        assert!(!open(2));
    }
}
