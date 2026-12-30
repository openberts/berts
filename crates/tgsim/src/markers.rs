//! What buildings have to stand on, such as settlement markers, and the
//! ground settlements' zones keep clear: "Settlement zones" and "Markers
//! under buildings" in `docs/spec/settlements.toml`.

use std::collections::BTreeMap;

use tgdata::Id;
use tgmap::{Claim, Newcomer, Obstacle, Tile, Zones, same_spot};

use crate::geometry::bounding_radius;
use crate::{Target, World};
use tgmap::pathing::CELL_SIZE;

impl World {
    /// The free marker a building of `template` standing at `at` would
    /// stand on, by index into [`World::props`], or `None` if there isn't
    /// one; `Some(None)` for a building that needs none.
    pub(crate) fn marker_at(&self, template: &Id, at: [f32; 2]) -> Option<Option<usize>> {
        let Some(needed) = self.rules.zones.required.get(template) else {
            return Some(None);
        };
        self.free_markers(needed)
            .find(|&p| same_spot(self.props[p].position, at))
            .map(Some)
    }

    /// The markers of `template` nothing stands on, by index into
    /// [`World::props`].
    pub(crate) fn free_markers(&self, template: &Id) -> impl Iterator<Item = usize> + '_ {
        let template = template.clone();
        (self.props.iter().enumerate())
            .filter(move |(_, p)| p.template == template && p.standing())
            .filter(|(_, p)| p.marker.as_ref().is_some_and(|m| m.under.is_none()))
            .map(|(i, _)| i)
    }

    /// The markers settlements are built on, by index into
    /// [`World::props`], whether or not anything stands on them.
    pub(crate) fn settlement_markers(&self) -> impl Iterator<Item = usize> + '_ {
        let settles = &self.rules.zones.reserving;
        (self.props.iter().enumerate())
            .filter(|(_, p)| p.marker.is_some() && p.standing() && settles.contains(&p.template))
            .map(|(i, _)| i)
    }

    /// Whether any settlement site is free, and whether any is held only by
    /// a camp: by something other than a settlement's centre.
    pub(crate) fn sites_left(&self) -> (bool, bool) {
        let (mut free, mut camped) = (false, false);
        for p in self.settlement_markers() {
            match self.props[p].marker.as_ref().and_then(|m| m.under) {
                None => free = true,
                Some(id) => camped |= !self.centre_built(id),
            }
        }
        (free, camped)
    }

    /// Whether the building at `b` holds a settlement site without being a
    /// settlement's centre.
    pub(crate) fn camped(&self, b: usize) -> bool {
        let id = self.buildings[b].id;
        let under = |p: usize| self.props[p].marker.as_ref().and_then(|m| m.under);
        !self.centre_built(id) && self.settlement_markers().any(|p| under(p) == Some(id))
    }

    /// Whether the building of id `id` is a settlement's centre, finished
    /// or not.
    fn centre_built(&self, id: u32) -> bool {
        let building = self.buildings.iter().find(|b| b.id == id);
        building.is_some_and(|b| self.rules.zones.centres.contains_key(&b.template))
    }

    /// Has each side explore the settlement markers `seers` come by, each its
    /// id, its side and where it is: those it nears, or takes another step
    /// beside ([fog#settlement-markers-explored]).
    ///
    /// [fog#settlement-markers-explored]: ../../../docs/spec/fog.toml
    pub(crate) fn show_markers(&mut self, seers: &[(u32, u32, [f32; 2])]) {
        let markers: Vec<usize> = self.settlement_markers().collect();
        let near = self.rules.zones.radius + 2.0 * CELL_SIZE;
        let mut by = BTreeMap::new();
        for &(id, owner, at) in seers {
            let tile = Tile::at(at);
            for &p in &markers {
                let marker = self.props[p].position;
                if crate::distance(at, marker) > near {
                    continue;
                }
                by.insert(id, tile);
                let Some(before) = &self.by_markers else {
                    continue;
                };
                let allies = self.sharing_sight(owner);
                if before.get(&id) == Some(&tile)
                    || self.prop_seen_with(&allies, p) != crate::Seen::Unexplored
                {
                    continue;
                }
                let own = self
                    .marker_ground(p)
                    .map_or(0.0, |o| bounding_radius(o.shape));
                let radius = own + self.rules.marker_reveal_padding;
                self.fog.explore(owner, marker, radius);
            }
        }
        self.by_markers = Some(by);
    }

    /// The free marker a preview of `building` pointed to at `at` snaps to:
    /// of those it overlaps, the nearest.
    pub(crate) fn marker_near(&self, building: &tgmap::Building, at: [f32; 2]) -> Option<[f32; 2]> {
        let needed = self.rules.zones.required.get(&building.template)?;
        let mut ground = building.obstacle.clone()?;
        ground.position = at;
        let apart = |p: usize| crate::squared_distance(self.props[p].position, at);
        self.free_markers(needed)
            .filter(|&p| {
                let marker = self.props[p].marker.as_ref();
                let taken = marker.and_then(|m| m.obstacle.as_ref());
                taken.is_some_and(|o| o.overlaps(&ground))
            })
            .min_by(|&a, &b| apart(a).total_cmp(&apart(b)))
            .map(|p| self.props[p].position)
    }

    /// The ground the free marker at `p` keeps others off.
    pub(crate) fn marker_ground(&self, p: usize) -> Option<&Obstacle> {
        self.props[p].marker.as_ref()?.obstacle.as_ref()
    }

    /// Whether the zones let `player` put up a building of `template`, or
    /// anything else that stays put, on `ground`
    /// ([settlements#zone-spacing-tested]).
    ///
    /// [settlements#zone-spacing-tested]: ../../../docs/spec/settlements.toml
    pub(crate) fn zones_admit(&self, player: u32, template: &Id, ground: &Obstacle) -> bool {
        let rules = &self.rules.zones;
        if rules.radius <= 0.0 {
            return true;
        }
        let zones = Zones {
            rules,
            claims: self.zone_claims(),
        };
        let site = self.rules.buildable.get(template);
        let new = Newcomer {
            template,
            owner: Some(player),
            ground,
            blocks: site.is_none_or(|b| b.obstacle.is_some()),
            stored: false,
        };
        // A building still going up can't be captured, so doesn't count
        // unless nothing can hurt it.
        let lasting = (self.buildings.iter())
            .filter(|b| !b.gone() && !(b.constructing && b.fighter.capturable))
            .filter(|b| tgmap::keeps_settlements_off(rules, &b.template))
            .filter_map(|b| b.obstacle.as_ref());
        // All that's left to be scenery in a match can't be hurt.
        zones.admit(&self.pathing, lasting.chain(&self.scenery), &new)
    }

    /// Every zone claimed now ([settlements#zone-claimed]).
    ///
    /// [settlements#zone-claimed]: ../../../docs/spec/settlements.toml
    fn zone_claims(&self) -> Vec<Claim> {
        let rules = &self.rules.zones;
        let building = |id: u32| self.buildings.iter().position(|b| b.id == id);
        let settlements = self.settlements.iter().filter_map(|s| {
            let centre = building(s.centre).filter(|&b| self.building_on_map(b))?;
            Some(Claim {
                template: s.template.clone(),
                owner: Some(s.owner),
                position: self.buildings[centre].position,
            })
        });
        let markers = (self.props.iter())
            .filter(|p| p.standing() && rules.reserving.contains(&p.template))
            .filter(|p| {
                // Under a centre, its settlement claims the ground instead.
                let under = p.marker.as_ref().and_then(|m| m.under);
                under.is_none_or(|id| {
                    building(id)
                        .is_some_and(|b| !rules.centres.contains_key(&self.buildings[b].template))
                })
            })
            .map(|p| Claim {
                template: p.template.clone(),
                owner: None,
                position: p.position,
            });
        (settlements.chain(markers))
            .chain(self.claims.iter().cloned())
            .collect()
    }

    /// Puts the building of id `id` on the marker at `p`, which no longer
    /// blocks ([settlements#marker-in-use]).
    ///
    /// [settlements#marker-in-use]: ../../../docs/spec/settlements.toml
    pub(crate) fn stand_on(&mut self, p: usize, id: u32) {
        self.lift_marker(p);
        if let Some(marker) = &mut self.props[p].marker {
            marker.under = Some(id);
        }
    }

    /// Gives back the ground the marker at `p` keeps others off, if it's
    /// free.
    pub(crate) fn lift_marker(&mut self, p: usize) {
        let marker = self.props[p].marker.as_ref();
        let ground = marker.filter(|m| m.under.is_none());
        let Some(o) = ground.and_then(|m| m.obstacle.clone()) else {
            return;
        };
        if let Some(i) = self.scenery.iter().position(|s| *s == o) {
            self.scenery.remove(i);
            self.pathing.unblock(&o);
        }
    }

    /// Frees the markers whose buildings have left the map
    /// ([settlements#marker-freed]).
    ///
    /// [settlements#marker-freed]: ../../../docs/spec/settlements.toml
    pub(crate) fn clear_markers(&mut self) {
        for p in 0..self.props.len() {
            if !self.props[p].standing() {
                continue;
            }
            let Some(under) = self.props[p].marker.as_ref().and_then(|m| m.under) else {
                continue;
            };
            let building = self.buildings.iter().position(|b| b.id == under);
            if building.is_none_or(|b| self.building_on_map(b)) {
                continue;
            }
            let marker = self.props[p].marker.as_mut().expect("it's a marker");
            marker.under = None;
            if let Some(o) = marker.obstacle.clone() {
                self.pathing.block(&o);
                self.put_over_units(&o);
                self.scenery.push(o);
            }
        }
    }

    /// The marker the building at `b` stands on, by index into
    /// [`World::props`].
    pub(crate) fn marker_of(&self, b: usize) -> Option<usize> {
        let id = self.buildings[b].id;
        (self.props.iter())
            .position(|p| p.standing() && p.marker.as_ref().is_some_and(|m| m.under == Some(id)))
    }

    /// Founds the settlement of the centre at `b`, now it's finished, and
    /// has the company that `by`, who finished it, is one of go in to stay
    /// ([construction#settlement-founded]).
    ///
    /// [construction#settlement-founded]: ../../../docs/spec/construction.toml
    pub(crate) fn found_settlement(&mut self, b: usize, by: Option<Target>) {
        let building = &self.buildings[b];
        let Some(template) = self.rules.zones.centres.get(&building.template).cloned() else {
            return;
        };
        let (owner, centre) = (building.owner, building.id);
        let id = self.take_ids(1);
        let rules = &self.rules.zones;
        let settlement = tgmap::Settlement::new(id, template, owner, centre, rules);
        self.settlements.push(settlement);
        self.give_layout(self.settlements.len() - 1);
        if let Some(Target::Unit(u)) = by {
            self.settle_in(self.units[u].organization, b);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tgdata::{Id, Shape, Walls, ZoneRules};
    use tgmap::{Marker, Obstacle, Tile};

    use super::CELL_SIZE;
    use crate::construction::tests::engineers;
    use crate::testing::*;
    use crate::{Command, Notice, Prop, Seen, State, World};

    pub(crate) const AT: [f32; 2] = [20.0, 30.0];

    fn square(at: [f32; 2]) -> Obstacle {
        let shape = Shape::Rect {
            width: 6.0,
            height: 6.0,
        };
        Obstacle::new(at, [0.0, -1.0], shape)
    }

    /// Puts a free marker of id `id` at `at`.
    fn mark(w: &mut World, id: u32, at: [f32; 2]) {
        let o = square(at);
        w.pathing.block(&o);
        w.scenery.push(o.clone());
        w.props.push(Prop {
            id,
            template: "marker".into(),
            owner: None,
            position: at,
            facing: [0.0, -1.0],
            died: None,
            gone: false,
            marker: Some(Marker {
                obstacle: Some(o),
                under: None,
            }),
        });
    }

    /// [`engineers`] who build bunkers, the centres of towns with zones 10
    /// across, only on markers, with one of those at [`AT`].
    pub(crate) fn settlers() -> World {
        let mut w = engineers();
        let bunker = Id::from("bunker");
        let walls = Walls {
            sides: 4,
            radius: 9.0,
        };
        w.rules.zones = ZoneRules {
            radius: 10.0,
            walls: [(Id::from("town"), walls)].into(),
            centres: [(bunker.clone(), Id::from("town"))].into(),
            reserving: [Id::from("marker")].into(),
            required: [(bunker.clone(), Id::from("marker"))].into(),
            lasting: [Id::from("marker"), Id::from("lair")].into(),
            ..ZoneRules::default()
        };
        let site = w.rules.buildable.get_mut(&bunker).unwrap();
        site.obstacle = Some(square([0.0, 0.0]));
        mark(&mut w, 70, AT);
        w
    }

    fn fits(w: &World, at: [f32; 2]) -> bool {
        w.room_to_build(1, &Id::from("bunker"), at, [0.0, -1.0])
    }

    /// Has the engineers put their site up at `at`.
    fn start(w: &mut World, at: [f32; 2]) {
        let order = Command::Build {
            organization: 0,
            template: Id::from("bunker"),
            at,
            facing: [0.0, -1.0],
        };
        w.apply(1, order).unwrap();
        run_until(w, 40.0, |w| w.organizations[0].task.build.is_none());
    }

    #[test]
    fn a_centre_goes_only_on_a_free_marker_which_its_preview_snaps_to() {
        let mut w = settlers();
        assert!(fits(&w, AT));
        assert!(!fits(&w, [AT[0] + 1.0, AT[1]]));
        let bunker = w.rules.buildable[&Id::from("bunker")].clone();
        assert_eq!(w.place_preview(&bunker, [AT[0] + 4.0, AT[1] - 3.0]), AT);
        let away = [AT[0] + 9.0, AT[1]];
        assert_eq!(w.place_preview(&bunker, away), away);
        w.stand_on(0, 99);
        assert!(!fits(&w, AT));
        assert_eq!(w.place_preview(&bunker, AT), AT);
    }

    #[test]
    fn a_centres_marker_is_in_use_until_its_wreck_is_gone() {
        let mut w = settlers();
        start(&mut w, AT);
        assert!(w.buildings[0].constructing && w.props[0].covered());
        assert!(w.scenery.is_empty() && w.settlements.is_empty());
        // A site claims nothing yet.
        assert!(w.zone_claims().is_empty());
        run_until(&mut w, 60.0, |w| !w.buildings[0].constructing);
        assert_eq!(w.settlements[0].centre, w.buildings[0].id);
        assert_eq!(w.settlements[0].owner, 1);
        assert_eq!(w.zone_claims()[0].template, Id::from("town"));
        let bunker = w.buildings[0].template.clone();
        w.rules.remains.insert(bunker, [3.0, 3.0]);
        w.fall(0, None);
        run(&mut w, 5.0);
        assert!(matches!(w.buildings[0].state, State::Destroyed(_)));
        assert!(w.props[0].covered());
        run(&mut w, 2.0);
        assert!(!w.props[0].covered());
        assert_eq!(w.scenery, [square(AT)]);
        assert_eq!(w.zone_claims()[0].template, Id::from("marker"));
        let tile = Tile::at(AT);
        assert!(!w.pathing.passable(tile, tgmap::Domain::Land));
    }

    #[test]
    fn a_centre_that_heals_by_itself_is_founded_with_nobody_working_on_it() {
        // `construction#construct-and-repair`, `construction#settlement-founded`:
        // at the rate of its site, not of the finished building.
        let mut w = settlers();
        let bunker = Id::from("bunker");
        w.rules.regrowths.insert(bunker.clone(), 15.0);
        w.rules.site_regrowths.insert(bunker, 5.0);
        for unit in &mut w.units {
            unit.fighter.as_mut().unwrap().repairs.clear();
        }
        start(&mut w, AT);
        assert!(w.buildings[0].constructing && w.settlements.is_empty());
        let (from, most) = (w.buildings[0].health, w.building_max_health(0));
        run(&mut w, 4.0);
        assert_eq!(w.buildings[0].health, from + 20.0);
        // Not while it's under siege.
        w.buildings[0].besieged = Some(w.time + 10.0);
        run(&mut w, 4.0);
        assert_eq!(w.buildings[0].health, from + 20.0);
        w.buildings[0].besieged = None;
        run_until(&mut w, most, |w| !w.buildings[0].constructing);
        assert_eq!(w.settlements.len(), 1);
        // The settlers stay out, free to found another.
        assert!(w.organizations[0].housed.is_none() && !w.destroyed(0));
    }

    #[test]
    fn the_company_that_finishes_a_centre_goes_inside_for_good() {
        // `construction#settlement-founded`
        let mut w = settlers();
        start(&mut w, AT);
        run_until(&mut w, 200.0, |w| !w.buildings[0].constructing);
        assert_eq!(w.settlements.len(), 1);
        assert!(w.organizations[0].housed.is_some() && !w.destroyed(0));
        assert!(!w.commands(1, 0));
        run_until(&mut w, 60.0, |w| w.destroyed(0));
        assert!(w.destroyed(0) && !w.buildings[0].gone());
        // Those who took no part stay out.
        assert!(!w.destroyed(1));
    }

    #[test]
    fn settlers_go_into_a_centre_that_changes_side_and_stay_their_own_sides() {
        // `construction#settlers-on-the-way`
        for captured in [true, false] {
            let mut w = settlers();
            start(&mut w, AT);
            run_until(&mut w, 200.0, |w| !w.buildings[0].constructing);
            if captured {
                w.turn_out(0);
            } else {
                w.go_over(0, 2);
            }
            w.buildings[0].owner = 2;
            assert_eq!(w.organizations[0].owner, 1);
            run_until(&mut w, 60.0, |w| w.destroyed(0));
            assert!(w.destroyed(0) && w.organizations[0].owner == 1);
        }
    }

    #[test]
    fn settlers_saved_on_their_way_in_go_on_in_once_loaded() {
        // `construction#settlers-on-the-way`
        let mut w = settlers();
        start(&mut w, AT);
        run_until(&mut w, 200.0, |w| !w.buildings[0].constructing);
        let saved = (w.organizations[0].id, w.settling_in(0).unwrap());
        assert_eq!(w.settling_in(1), None);
        // As it loads, before its home is put back.
        w.organizations[0].housed = None;
        w.order_stop(0);
        w.resume_settling(&std::collections::HashMap::from([saved]));
        run_until(&mut w, 60.0, |w| w.destroyed(0));
        assert!(w.destroyed(0));
    }

    #[test]
    fn a_cancelled_site_frees_its_marker_at_once() {
        let mut w = settlers();
        start(&mut w, AT);
        w.cancel_construction(1, 0).unwrap();
        assert!(!w.props[0].covered() && fits(&w, AT));
    }

    #[test]
    fn a_marker_taken_away_takes_its_building_and_the_other_way_round() {
        for id in [70, 0] {
            let mut w = settlers();
            start(&mut w, AT);
            let id = match id {
                0 => w.buildings[0].id,
                id => id,
            };
            let thing = w.by_id(id).unwrap();
            assert!(w.remove_thing(thing));
            assert!(w.props[0].gone && w.buildings[0].gone());
            assert!(!w.building_on_map(0) && w.scenery.is_empty());
        }
    }

    #[test]
    fn a_centre_is_refused_too_near_another_zone_or_what_lasts() {
        let mut w = settlers();
        // Another marker's zone is no matter, but the marker itself is.
        mark(&mut w, 71, [AT[0], AT[1] + 14.0]);
        assert!(fits(&w, AT));
        mark(&mut w, 72, [AT[0], AT[1] + 12.0]);
        assert!(!fits(&w, AT));
        let mut w = settlers();
        w.claims.push(tgmap::Claim {
            template: "town".into(),
            owner: Some(1),
            position: [AT[0] + 19.0, AT[1]],
        });
        assert!(!fits(&w, AT));
        start(&mut w, AT);
        assert!(w.buildings.is_empty() && !w.props[0].covered());
        assert!(
            w.notices
                .iter()
                .any(|n| matches!(n, Notice::NotBuilt { .. }))
        );
        w.claims[0].position[0] += 1.0;
        assert!(fits(&w, AT));
        let mut lair = building_of("lair", 80, 2, [AT[0] + 11.0, AT[1]]);
        lair.obstacle = Some(square(lair.position));
        w.add_buildings(&[lair]);
        assert!(!fits(&w, AT));
        w.remove(0, State::Sold(w.time));
        assert!(fits(&w, AT));
    }

    #[test]
    fn a_centre_isnt_started_where_enemies_are_near() {
        // `construction#enemies-nearby`
        let mut w = settlers();
        w.units[1].position = [AT[0] + 25.0, AT[1]];
        let template = w.units[1].template.clone();
        w.rules.guard_zones.insert(template, 24.0);
        start(&mut w, AT);
        assert!(w.buildings.is_empty());
        let near = |n: &Notice| matches!(n, Notice::EnemiesNearby { player: 1, .. });
        assert!(w.notices.iter().any(near));
    }

    #[test]
    fn a_marker_triggers_make_takes_a_centre() {
        let mut w = settlers();
        let kind = tgmap::PropTemplate {
            ownable: false,
            health: None,
            shape: square(AT).shape,
            blocks: true,
        };
        w.rules.props.insert("marker".into(), kind);
        assert!(w.make_named(&Id::from("marker"), 1, [60.0, 60.0], ""));
        let at = w.props[1].position;
        assert_eq!(w.scenery.len(), 2);
        assert!(w.marker_at(&Id::from("bunker"), at) == Some(Some(1)));
        w.stand_on(1, 99);
        assert_eq!(w.scenery.len(), 1);
    }

    #[test]
    fn triggers_make_nothing_that_needs_a_marker() {
        let mut w = settlers();
        let bunker = Id::from("bunker");
        let made = w.rules.buildable[&bunker].clone();
        w.rules.made_buildings.insert(bunker.clone(), made);
        assert!(!w.make_named(&bunker, 1, AT, ""));
        assert!(!w.make_named(&bunker, 1, [40.0, 40.0], ""));
        w.rules.zones = ZoneRules::default();
        assert!(w.make_named(&bunker, 1, [40.0, 40.0], ""));
    }

    #[test]
    fn a_marker_is_explored_by_a_side_that_comes_near_it() {
        // `fog#settlement-markers-explored`
        let mut w = settlers();
        let sight = tgdata::Sight {
            range: 1.0,
            remote: 0.0,
        };
        let template = w.organizations[0].template.clone();
        w.rules.sights.insert(template, sight);
        let near = 10.0 + 2.0 * CELL_SIZE;
        let put = |w: &mut World, off: f32| shift(w, 0, [AT[0] - off, AT[1]]);
        // One already there as the match begins has to move first.
        put(&mut w, near - 0.5);
        w.set_fog(tgdata::FogSetting::Full);
        let mark = |w: &World| (w.seen(1, AT), w.seen(2, AT));
        w.tick();
        assert_eq!(mark(&w), (Seen::Unexplored, Seen::Unexplored));
        let mut stepped = w.clone();
        put(&mut stepped, near - CELL_SIZE);
        stepped.tick();
        assert_eq!(mark(&stepped), (Seen::Explored, Seen::Unexplored));
        put(&mut w, near + 3.0);
        w.tick();
        assert_eq!(mark(&w), (Seen::Unexplored, Seen::Unexplored));
        put(&mut w, near - 0.5);
        w.tick();
        assert_eq!(mark(&w), (Seen::Explored, Seen::Unexplored));
        assert_eq!(w.seen(1, [AT[0], AT[1] + 5.0]), Seen::Explored);
    }
}
