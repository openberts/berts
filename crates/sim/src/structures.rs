//! A settlement putting up its own structures: "Building structures" in
//! `docs/spec/settlements.toml`. Its workers then raise them as
//! `denizens` has it.

use std::f32::consts::TAU;

use data::{Id, Shape};
use map::Obstacle;
use map::pathing::CELL_SIZE;

use crate::{Notice, Piece, Refused, Seen, World, distance, pick, pick_index};

/// How many random points a place is looked for from.
const TRIES: usize = 3;

impl World {
    /// Whether the building at `b` is the centre of a settlement that can
    /// put up structures now ([settlements#build-structure-offered]).
    ///
    /// [settlements#build-structure-offered]: ../../../docs/spec/settlements.toml
    pub fn builds_structures(&self, b: usize) -> bool {
        let Some(s) = self.settlement_of(b) else {
            return false;
        };
        let centre = &self.buildings[b];
        centre.standing() && centre.besieged.is_none() && self.has_places(s)
    }

    /// The structures the settlement at `s` has, by index into
    /// [`World::buildings`]: each until it leaves the map, wreck and all
    /// ([settlements#max-structures]).
    ///
    /// [settlements#max-structures]: ../../../docs/spec/settlements.toml
    fn places_taken(&self, s: usize) -> Vec<usize> {
        let ids = &self.settlements[s].structures;
        (0..self.buildings.len())
            .filter(|&i| ids.contains(&self.buildings[i].id) && self.building_on_map(i))
            .collect()
    }

    /// Whether the settlement at `s` has all the structures its level lets
    /// it, none of them still a site, so that its centre can be upgraded
    /// ([buildings#upgrade-offered]).
    ///
    /// [buildings#upgrade-offered]: ../../../docs/spec/buildings.toml
    pub(crate) fn built_up(&self, s: usize) -> bool {
        let taken = self.places_taken(s);
        self.most_structures(s).is_some_and(|most| {
            taken.len() >= most && !taken.iter().any(|&i| self.buildings[i].constructing)
        })
    }

    /// Whether the settlement at `s` has fewer structures than its level
    /// lets it.
    pub(crate) fn has_places(&self, s: usize) -> bool {
        (self.most_structures(s)).is_some_and(|most| self.places_taken(s).len() < most)
    }

    /// How many structures the settlement at `s` may have at its level.
    fn most_structures(&self, s: usize) -> Option<usize> {
        let plan = self.rules.zones.plans.get(&self.settlements[s].template)?;
        let centre = &self.buildings[self.centre_of(s)?];
        Some(plan.levels[plan.level_of(&centre.template)?].max_structures)
    }

    /// What fills each of the places for structures of the settlement whose
    /// centre is the building at `b`, by index into [`World::buildings`]:
    /// those of its structures that are `known`, in its menu's order, then
    /// none for each place left ([object-display#places-shown]). None if
    /// it's no settlement's standing centre.
    ///
    /// [object-display#places-shown]: ../../../docs/spec/object-display.toml
    pub fn structure_places(
        &self,
        b: usize,
        known: impl Fn(usize) -> bool,
    ) -> Option<Vec<Option<usize>>> {
        let s = self.settlement_of(b)?;
        let most = self.most_structures(s)?;
        let plan = self.rules.zones.plans.get(&self.settlements[s].template)?;
        let mut filled = self.places_taken(s);
        filled.retain(|&i| known(i));
        filled.sort_by_key(|&i| {
            let template = &self.buildings[i].template;
            let listed = (plan.structures.iter()).position(|s| s.forms.contains(template));
            listed.unwrap_or(plan.structures.len())
        });
        let mut places: Vec<_> = filled.into_iter().map(Some).collect();
        places.resize(places.len().max(most), None);
        Some(places)
    }

    /// The structures the settlement at `s` builds, in its menu's order,
    /// and whether it can have each now
    /// ([settlements#build-structure-entries]).
    ///
    /// [settlements#build-structure-entries]: ../../../docs/spec/settlements.toml
    pub fn structures_offered(&self, s: usize) -> Vec<(Id, bool)> {
        let Some(settlement) = self.settlements.get(s) else {
            return Vec::new();
        };
        let has = self.places_taken(s);
        let plan = self.rules.zones.plans.get(&settlement.template);
        (plan.iter())
            .flat_map(|p| &p.structures)
            .map(|structure| {
                let template = &structure.template;
                let taken =
                    (has.iter()).any(|&i| structure.forms.contains(&self.buildings[i].template));
                let made = self.rules.buildable.contains_key(template);
                let offered = made && !taken && !self.barred(settlement.owner, template);
                (template.clone(), offered)
            })
            .collect()
    }

    pub(crate) fn may_build_structure(
        &self,
        player: u32,
        s: usize,
        template: &Id,
    ) -> Result<(), Refused> {
        let centre = (self.settlements.get(s))
            .filter(|s| s.owner == player)
            .and_then(|_| self.centre_of(s))
            .ok_or(Refused::NotYours)?;
        let offered = |(t, offered): &(Id, bool)| *offered && t == template;
        match self.builds_structures(centre) && self.structures_offered(s).iter().any(offered) {
            true => Ok(()),
            false => Err(Refused::Unable),
        }
    }

    /// Whether `player` can see that a structure of `template` has room at
    /// `at` in the settlement at `s` ([settlements#structure-aiming]).
    ///
    /// [settlements#structure-aiming]: ../../../docs/spec/settlements.toml
    pub fn room_for_structure(&self, player: u32, s: usize, template: &Id, at: [f32; 2]) -> bool {
        let Some(facing) = self.centre_of(s).map(|c| self.buildings[c].facing) else {
            return false;
        };
        (self.footprint(template, at, facing)).is_some_and(|ground| {
            self.ground_seen(player, &ground) == Seen::Visible
                && self.within_walls_of(s, ground.position)
        }) && self.room_to_build(player, template, at, facing)
    }

    /// Puts up the site of a structure of `template` at `at` in the
    /// settlement at `s`, or tells `player` why it can't
    /// ([settlements#structure-order]).
    ///
    /// [settlements#structure-order]: ../../../docs/spec/settlements.toml
    pub(crate) fn build_structure(
        &mut self,
        player: u32,
        s: usize,
        template: Id,
        at: Option<[f32; 2]>,
    ) {
        let Some(building) = self.centre_of(s) else {
            return;
        };
        let builder = Piece::Building(building);
        // One that can't be paid for has no place looked for.
        if at.is_none() && self.site_cost(&template) > self.stockpile(player) {
            self.notices.push(Notice::CannotAfford {
                player,
                builder,
                template,
            });
            return;
        }
        let Some(at) = at.or_else(|| self.pick_place(player, s, &template)) else {
            self.notices.push(Notice::NoPlace {
                player,
                building,
                template,
            });
            return;
        };
        let facing = self.buildings[building].facing;
        let Some(mut ground) = self.footprint(&template, at, facing) else {
            return;
        };
        // These go by the point ordered, not the half tile it stands at.
        ground.position = at;
        if self.enemies_nearby(player, &ground) {
            self.notices.push(Notice::EnemiesNearby { player, builder });
        } else if !self.within_walls_of(s, ground.position) {
            self.notices.push(Notice::OutsideWalls {
                player,
                building,
                template,
            });
        } else if let Some(site) = self.raise_site(player, builder, template, at, facing) {
            let id = self.buildings[site].id;
            self.settlements[s].structures.push(id);
        }
    }

    /// Where the game places a structure of `template` for the settlement
    /// at `s`: the next good place of its layout, or else one found from a
    /// random point ([settlements#auto-placed-structures]).
    ///
    /// [settlements#auto-placed-structures]: ../../../docs/spec/settlements.toml
    fn pick_place(&mut self, player: u32, s: usize, template: &Id) -> Option<[f32; 2]> {
        let mut layout = self.settlements[s].layout.clone();
        let mut rng = self.rng;
        let mut chance = || crate::next_chance(&mut rng);
        let at = self.find_place(player, s, template, &mut layout, &mut chance);
        self.rng = rng;
        self.settlements[s].layout = layout;
        at
    }

    /// The place [`World::pick_place`] picks, going by `layout` and moving
    /// it on, and drawing from `chance`.
    pub(crate) fn find_place(
        &self,
        player: u32,
        s: usize,
        template: &Id,
        layout: &mut Option<map::Layout>,
        chance: &mut dyn FnMut() -> f32,
    ) -> Option<[f32; 2]> {
        let centre = self.centre_of(s)?;
        let [x, y] = self.buildings[centre].position;
        let enemies = self.unit_spots(|u| self.in_way_of(player, u));
        if let Some(map::Layout { id, next }) = layout {
            let plan = self.rules.zones.plans.get(&self.settlements[s].template);
            let listed = plan.and_then(|p| p.layouts.iter().find(|l| l.id == *id));
            let places = listed.map_or(&[][..], |l| &l.places);
            for i in 0..places.len() {
                let tried = (*next + i) % places.len();
                let [dx, dy] = places[tried];
                let at = [x + dx, y + dy];
                if self.good_place(player, s, template, at, &enemies) {
                    *next = (tried + 1) % places.len();
                    return Some(at);
                }
            }
        }
        self.search_place(player, s, template, &enemies, chance)
    }

    /// Whether a structure of `template` could go up at `at` in the
    /// settlement at `s` now ([settlements#auto-placed-room]).
    ///
    /// [settlements#auto-placed-room]: ../../../docs/spec/settlements.toml
    fn good_place(
        &self,
        player: u32,
        s: usize,
        template: &Id,
        at: [f32; 2],
        enemies: &[Obstacle],
    ) -> bool {
        let Some(centre) = self.centre_of(s) else {
            return false;
        };
        let facing = self.buildings[centre].facing;
        (self.footprint(template, at, facing))
            .is_some_and(|ground| self.within_walls_of(s, ground.position))
            && (self.clear_site(player, template, at, facing, enemies)).is_some()
    }

    /// A good place found outward from a random point
    /// ([settlements#auto-placed-search]).
    ///
    /// [settlements#auto-placed-search]: ../../../docs/spec/settlements.toml
    fn search_place(
        &self,
        player: u32,
        s: usize,
        template: &Id,
        enemies: &[Obstacle],
        chance: &mut dyn FnMut() -> f32,
    ) -> Option<[f32; 2]> {
        let centre = &self.buildings[self.centre_of(s)?];
        let (middle, facing) = (centre.position, centre.facing);
        let padding = self.rules.building_padding;
        let half_width = |ground: Option<&Obstacle>| match ground.map(|o| o.shape.padded(padding)) {
            Some(Shape::Rect { width, height }) => width.min(height) / 2.0,
            Some(Shape::Circle { radius }) => radius,
            Some(Shape::Point) | None => 0.0,
        };
        let structure = self.footprint(template, middle, facing)?;
        let step = (half_width(Some(&structure)) / 2.0).max(CELL_SIZE / 2.0);
        let spacing = self.rules.zones.spacing;
        let least = spacing * (2.0 * step + half_width(centre.obstacle.as_ref()));
        let walls = self.rules.zones.walls.get(&self.settlements[s].template)?;
        let steps = (walls.radius / step).ceil() as usize;
        let along = |from: [f32; 2], way: f32, far: f32| {
            [
                from[0] + far * libm::cosf(way),
                from[1] + far * libm::sinf(way),
            ]
        };
        for try_ in 0..TRIES {
            let way = chance() * TAU;
            let k = pick_index(chance(), steps)?;
            let from = along(middle, way, k as f32 * step);
            let start = chance() * TAU;
            let rings = (1..k + steps).flat_map(|n| (0..6 * n).map(move |i| (n, i)));
            let round = rings.map(|(n, i)| {
                let turned = TAU * i as f32 / (6 * n) as f32;
                along(from, start - turned, n as f32 * step)
            });
            let found = std::iter::once(from).chain(round).find(|&at| {
                (try_ + 1 == TRIES || distance(at, middle) >= least)
                    && self.good_place(player, s, template, at, enemies)
            });
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Gives the settlement at `s` a layout to place its structures by, and
    /// where in it to start, unless it has one
    /// ([settlements#auto-placed-structures]).
    ///
    /// [settlements#auto-placed-structures]: ../../../docs/spec/settlements.toml
    pub(crate) fn give_layout(&mut self, s: usize) {
        let settlement = &self.settlements[s];
        let Some(plan) = self.rules.zones.plans.get(&settlement.template) else {
            return;
        };
        let has = settlement.layout.as_ref();
        if plan.layouts.is_empty() || has.is_some_and(|h| plan.layouts.iter().any(|l| l.id == h.id))
        {
            return;
        }
        let layouts = plan.layouts.clone();
        let Some(layout) = pick(&layouts, self.chance()) else {
            return;
        };
        let next = pick_index(self.chance(), layout.places.len()).unwrap_or(0);
        let id = layout.id.clone();
        self.settlements[s].layout = Some(map::Layout { id, next });
    }

    /// Whether `at` is inside the line of the walls of the settlement at
    /// `s`, built or not.
    fn within_walls_of(&self, s: usize, at: [f32; 2]) -> bool {
        let walls = self.rules.zones.walls.get(&self.settlements[s].template);
        let centre = self.centre_of(s).map(|c| self.buildings[c].position);
        (walls.zip(centre)).is_some_and(|(walls, centre)| walls.enclose(centre, at))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use data::{Id, SettlementStructure, Walls};

    use crate::construction::tests::engineers;
    use crate::denizens::tests::{HALL, town};
    use crate::testing::*;
    use crate::{Command, Notice, Piece, Refused, World};

    /// The town, with room for one more structure besides its mill, whose
    /// side has 500 and can build a second mill, a smithy that upgrades
    /// into a forge, or a shrine.
    pub(crate) fn building_town() -> World {
        let mut w = town();
        let workshop = engineers().rules.buildable[&Id::from("bunker")].clone();
        let structure = |id: &str, forms: &[&str]| SettlementStructure {
            template: id.into(),
            forms: forms.iter().map(|&f| f.into()).collect(),
        };
        let cost = engineers().rules.economies[&Id::from("bunker")].clone();
        for id in ["mill", "smithy", "shrine"] {
            let mut made = workshop.clone();
            made.template = id.into();
            made.fighter.flags.push("constructable".into());
            w.rules.buildable.insert(id.into(), made);
            w.rules.economies.insert(id.into(), cost.clone());
            w.rules.zones.structures.insert(id.into());
        }
        let zones = &mut w.rules.zones;
        zones.radius = 24.0;
        let walls = Walls {
            sides: 4,
            radius: 30.0,
        };
        zones.walls.insert("settlement".into(), walls);
        let plan = zones.plans.get_mut(&"settlement".into()).unwrap();
        plan.structures = vec![
            structure("mill", &["mill"]),
            structure("smithy", &["smithy", "forge"]),
            structure("shrine", &["shrine"]),
        ];
        for level in &mut plan.levels {
            level.max_structures = 2;
        }
        w.set_stockpile(1, 500.0);
        w
    }

    fn build(template: &str, at: [f32; 2]) -> Command {
        Command::BuildStructure {
            settlement: 0,
            template: template.into(),
            at: Some(at),
        }
    }

    fn offered(w: &World) -> Vec<bool> {
        w.structures_offered(0)
            .into_iter()
            .map(|(_, o)| o)
            .collect()
    }

    #[test]
    fn a_settlement_offers_what_it_hasnt_got_until_its_full() {
        // `settlements#build-structure-offered`,
        // `settlements#build-structure-entries`, `settlements#max-structures`
        let mut w = building_town();
        assert!(w.builds_structures(HALL));
        assert_eq!(offered(&w), [false, true, true]);
        w.buildings[1].template = "forge".into();
        assert_eq!(offered(&w), [true, false, true]);
        w.buildings[HALL].besieged = Some(w.time);
        assert!(!w.builds_structures(HALL));
        w.buildings[HALL].besieged = None;
        w.apply(1, build("shrine", [40.0, 50.0])).unwrap();
        assert!(!w.builds_structures(HALL));
        assert_eq!(
            w.check(1, &build("mill", [30.0, 40.0])),
            Err(Refused::Unable)
        );
        // A site called off gives back its place, and all it cost.
        w.apply(1, Command::CancelConstruction { building: 2 })
            .unwrap();
        assert!(w.builds_structures(HALL));
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn a_settlements_places_fill_in_its_menus_order() {
        // `object-display#places-shown`
        let mut w = building_town();
        let places = |w: &World| w.structure_places(HALL, |_| true).unwrap();
        assert_eq!(places(&w), [Some(1), None]);
        // A site has its place at once, ahead of one listed after it.
        w.buildings[1].template = "forge".into();
        w.apply(1, build("mill", [40.0, 50.0])).unwrap();
        assert!(w.buildings[2].constructing);
        assert_eq!(places(&w), [Some(2), Some(1)]);
        // One that isn't known of leaves its place empty.
        let known = w.structure_places(HALL, |i| i != 2);
        assert_eq!(known.unwrap(), [Some(1), None]);
        // More than its level allows all show.
        let plan = w.rules.zones.plans.get_mut(&"settlement".into()).unwrap();
        for level in &mut plan.levels {
            level.max_structures = 1;
        }
        assert_eq!(places(&w), [Some(2), Some(1)]);
        assert_eq!(w.structure_places(1, |_| true), None);
    }

    #[test]
    fn a_structure_goes_up_at_once_and_the_settlements_workers_raise_it() {
        // `settlements#structure-order`, `settlements#structure-raising`
        let mut w = building_town();
        assert_eq!(
            w.check(2, &build("smithy", [40.0, 50.0])),
            Err(Refused::NotYours)
        );
        w.apply(1, build("smithy", [40.0, 50.0])).unwrap();
        let site = w.buildings.last().unwrap();
        assert!(site.constructing && site.owner == 1);
        assert_eq!(site.facing, w.buildings[HALL].facing);
        assert_eq!(w.settlements[0].structures.last(), Some(&site.id));
        assert_eq!(w.stockpile(1), 400.0);
        run_until(&mut w, 120.0, |w| !w.buildings[2].constructing);
    }

    #[test]
    fn a_structure_thats_refused_its_place_is_told_why_and_costs_nothing() {
        // `settlements#structure-order`
        let told = |w: &World, at| {
            let mut w = w.clone();
            let had = w.stockpile(1);
            w.notices.clear();
            w.apply(1, build("smithy", at)).unwrap();
            assert_eq!((w.buildings.len(), w.stockpile(1)), (2, had));
            w.notices.last().cloned().unwrap()
        };
        let (player, builder, template) = (1, Piece::Building(HALL), Id::from("smithy"));
        let mut w = building_town();
        let not_built = Notice::NotBuilt {
            player,
            builder,
            template: template.clone(),
        };
        assert_eq!(told(&w, [40.0, 42.0]), not_built);
        let outside = Notice::OutsideWalls {
            player,
            building: HALL,
            template: template.clone(),
        };
        assert_eq!(told(&w, [40.0, 70.0]), outside);
        w.set_stockpile(1, 50.0);
        let poor = Notice::CannotAfford {
            player,
            builder,
            template,
        };
        assert_eq!(told(&w, [40.0, 50.0]), poor);
        // Nor is the money looked at with enemies near.
        crate::militia::tests::enemy(&mut w, 30.0);
        let near = w.units[0].template.clone();
        w.rules.guard_zones.insert(near, 60.0);
        let enemies = Notice::EnemiesNearby { player, builder };
        assert_eq!(told(&w, [40.0, 50.0]), enemies);
    }

    #[test]
    fn a_structure_is_aimed_only_where_its_settlement_can_have_it() {
        // `settlements#structure-aiming`
        let w = building_town();
        let fits = |at| w.room_for_structure(1, 0, &"smithy".into(), at);
        assert!(fits([40.0, 50.0]));
        assert!(!fits([40.0, 42.0]) && !fits([40.0, 70.0]));
    }

    /// The town, whose mill's gone and whose layout is `places` from it.
    fn laid_out(places: &[[f32; 2]], next: usize) -> World {
        let mut w = building_town();
        w.rules.zones.spacing = 1.2;
        let plan = (w.rules.zones.plans).get_mut(&"settlement".into()).unwrap();
        plan.layouts = vec![data::StructureLayout {
            id: "ring".into(),
            places: places.to_vec(),
        }];
        for level in &mut plan.levels {
            level.max_structures = 9;
        }
        let id = "ring".into();
        w.settlements[0].layout = Some(map::Layout { id, next });
        w
    }

    fn placed(w: &mut World, template: &str) -> Option<[f32; 2]> {
        let order = Command::BuildStructure {
            settlement: 0,
            template: template.into(),
            at: None,
        };
        let had = w.buildings.len();
        w.apply(1, order).unwrap();
        (w.buildings.get(had)).map(|b| b.position)
    }

    fn next(w: &World) -> usize {
        w.settlements[0].layout.as_ref().unwrap().next
    }

    #[test]
    fn structures_take_their_layouts_places_in_turn() {
        // `settlements#auto-placed-structures`: the middle one is under the
        // centre, so is passed over.
        let mut w = laid_out(&[[0.0, 11.0], [0.0, 0.0], [0.0, -11.0]], 1);
        let below = placed(&mut w, "smithy").unwrap();
        assert!(crate::within(below, [40.0, 29.0], 1.0));
        assert_eq!(next(&w), 0);
        let above = placed(&mut w, "shrine").unwrap();
        assert!(crate::within(above, [40.0, 51.0], 1.0));
        assert_eq!(next(&w), 1);
        // One that can't be paid for leaves the next as it was.
        let mut w = laid_out(&[[0.0, 11.0], [0.0, -11.0]], 0);
        w.set_stockpile(1, 0.0);
        assert_eq!((placed(&mut w, "smithy"), next(&w)), (None, 0));
        let poor = |n: &Notice| matches!(n, Notice::CannotAfford { .. });
        assert!(w.notices.iter().any(poor));
    }

    #[test]
    fn with_no_place_in_its_layout_a_structure_goes_somewhere_clear_of_the_centre() {
        // `settlements#auto-placed-search`: 1.2 times twice the step of 2.5
        // and the centre's half-width of 5.
        for rng in 1..20 {
            let mut w = laid_out(&[[0.0, 0.0]], 0);
            w.rng = rng;
            let at = placed(&mut w, "smithy").unwrap();
            assert!(crate::distance(at, [40.0, 40.0]) >= 11.0, "{at:?}");
            assert!(w.within_walls_of(0, at));
            assert_eq!(next(&w), 0);
        }
    }

    #[test]
    fn a_structure_with_nowhere_to_go_is_told_so() {
        // `settlements#structure-place-choice`
        let mut w = laid_out(&[[0.0, 0.0]], 0);
        w.rules
            .zones
            .walls
            .get_mut(&"settlement".into())
            .unwrap()
            .radius = 4.0;
        assert_eq!(placed(&mut w, "smithy"), None);
        let none = Notice::NoPlace {
            player: 1,
            building: HALL,
            template: "smithy".into(),
        };
        assert!(w.notices.contains(&none));
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn a_settlement_is_given_a_layout_once() {
        // `settlements#auto-placed-structures`
        let mut w = laid_out(&[[0.0, 11.0], [0.0, -11.0]], 1);
        w.give_layout(0);
        assert_eq!(next(&w), 1);
        w.settlements[0].layout = None;
        w.give_layout(0);
        assert_eq!(
            w.settlements[0].layout.as_ref().unwrap().id.as_str(),
            "ring"
        );
    }
}
