//! Organizations exploring: heading on, again and again, for the ground
//! their side knows least about around the point they were sent to.

use std::f32::consts::TAU;

use tgdata::FogSetting;
use tgmap::Tile;
use tgmap::pathing::CELL_SIZE;

use crate::{Refused, Seen, World, distance, dot, heading, within};

/// How far apart the rings of spots a place is moved to for an
/// organization's leader to stand on are ([computer-players#recover-spot]).
///
/// [computer-players#recover-spot]: ../../../docs/spec/computer-players.toml
const SPOT_STEP: f32 = 2.0;

/// How many of those rings one exploring or rampaging tries
/// ([movement#explore-first-destination]).
///
/// [movement#explore-first-destination]: ../../../docs/spec/movement.toml
pub(crate) const SPOT_RINGS: u32 = 1;

/// An organization's order to explore, kept until it's given another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Explore {
    /// The point it explores around.
    pub point: [f32; 2],
    /// Where it's headed now.
    pub heading: Option<[f32; 2]>,
    /// Whether it's fought since it was last sent, so is sent on again
    /// once done.
    fought: bool,
}

crate::digest!(Explore {
    point,
    heading,
    fought,
});

/// A place an exploring organization might head for next, and how well
/// its side knows it.
struct Candidate {
    at: [f32; 2],
    seen: Seen,
    value: f32,
}

impl World {
    /// Whether the organization at `organization` can be sent to explore:
    /// a regiment, not a lone unit, that [moves](Self::moves), while the
    /// match has fog.
    pub fn explores(&self, organization: usize) -> bool {
        self.fog.setting != FogSetting::None && !self.lone(organization) && self.moves(organization)
    }

    pub(crate) fn may_explore(&self, player: u32, organization: usize) -> Result<(), Refused> {
        self.may_command(player, organization)?;
        match self.explores(organization) {
            true => Ok(()),
            false => Err(Refused::Unable),
        }
    }

    /// Has an organization explore around `point`, heading first for there,
    /// moved to [where its leader could stand](Self::leader_stands); or, one
    /// that follows its group's leader, for where that's headed. In a
    /// fight, one put in a formation that isn't aggressive leaves it to go,
    /// and any other fights on first ([combat#move-out-of-fight]).
    ///
    /// [combat#move-out-of-fight]: ../../../docs/spec/combat.toml
    pub(crate) fn order_explore(&mut self, organization: usize, point: [f32; 2]) {
        let size = self.pathing.size();
        let point = point.map(|c| c.clamp(1.0, size.next_down()));
        let chooses = self.chooses(organization);
        let first = match chooses {
            true => self.leader_stands(organization, point, SPOT_RINGS),
            false => self.leaders_heading(organization),
        };
        let r = &self.organizations[organization];
        // Its own formation's, as anything in a fight is aggressive.
        if !r.formations[r.formation].aggressive {
            self.leave_fight(organization);
        }
        let r = &mut self.organizations[organization];
        r.take_order(crate::Order::Move);
        r.task.explore = Some(Explore {
            point,
            heading: first,
            fought: false,
        });
        // One still fighting goes, or chooses, once done.
        let free = r.engaged.is_empty();
        if chooses && first.is_none() && free {
            self.explore_on(organization);
            return;
        }
        if free {
            self.explore_to(organization, first);
        }
        if chooses {
            self.lead_on(organization, first);
        }
    }

    /// Has each exploring organization that's done with where it was
    /// headed choose where next: once it's no longer moving or has come
    /// near enough. One that's fought since it was sent heads on for where
    /// it was going. One that follows its group's leader chooses nothing.
    pub(crate) fn keep_exploring(&mut self) {
        let close = self.rules.explore_rules.close_enough;
        for r in 0..self.organizations.len() {
            let Some(explore) = self.organizations[r].task.explore else {
                continue;
            };
            if self.destroyed(r) || self.organizations[r].arriving {
                continue;
            }
            if !self.organizations[r].engaged.is_empty() {
                if let Some(e) = &mut self.organizations[r].task.explore {
                    e.fought = true;
                }
                continue;
            }
            if !self.chooses(r) {
                if explore.fought {
                    self.head_on(r, self.leaders_heading(r).or(explore.heading));
                }
                continue;
            }
            // To the spot it chose, not its place in its group round it.
            let near = explore
                .heading
                .is_some_and(|to| within(self.standing_point(r), to, close));
            match explore.heading {
                Some(to) if explore.fought && !near => self.head_on(r, Some(to)),
                _ if explore.fought || near || !self.on_its_way(r) => self.explore_on(r),
                _ => {}
            }
        }
    }

    /// Whether the organization at `r` chooses where it explores: on its
    /// own, or leading its group ([movement#group-explore]).
    ///
    /// [movement#group-explore]: ../../../docs/spec/movement.toml
    fn chooses(&self, r: usize) -> bool {
        self.explorers(r)
            .is_none_or(|group| group.explorer == Some(r))
    }

    /// The group of the organization at `r`, if it has one.
    fn explorers(&self, r: usize) -> Option<&crate::Group> {
        self.find_group(self.organizations[r].group?)
    }

    /// Where the leader of the organization at `r`'s group is headed, if
    /// it's exploring.
    fn leaders_heading(&self, r: usize) -> Option<[f32; 2]> {
        let leader = self.explorers(r)?.explorer?;
        self.organizations[leader].task.explore?.heading
    }

    /// Sends the organization at `r`, done fighting, on for `to`.
    fn head_on(&mut self, r: usize, to: Option<[f32; 2]>) {
        self.organizations[r].task.resume = None;
        if let Some(e) = &mut self.organizations[r].task.explore {
            e.fought = false;
        }
        self.explore_to(r, to);
    }

    /// Sends the exploring organization at `r` to `to`, or its place in
    /// its group round there; with nowhere, it stands.
    fn explore_to(&mut self, r: usize, to: Option<[f32; 2]>) {
        if let Some(e) = &mut self.organizations[r].task.explore {
            e.heading = to;
        }
        let Some(to) = to else {
            return self.stand_exploring(r);
        };
        let group = self.organizations[r].group;
        let place = group.and_then(|id| self.place_round(id, r, to));
        self.send_along(r, place.unwrap_or(to));
    }

    /// Has the organization at `r` choose where to explore next and head
    /// there, with any of its group that follow it.
    fn explore_on(&mut self, r: usize) {
        let Some(explore) = self.organizations[r].task.explore else {
            return;
        };
        let next = self.next_to_explore(r, explore);
        if let Some(to) = next {
            self.move_circle(r, to);
        }
        self.head_on(r, next);
        self.lead_on(r, next);
    }

    /// Has the rest of the group the organization at `r` leads head for
    /// `next` too, those exploring that aren't fighting
    /// ([movement#group-explore-stand-in]).
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    fn lead_on(&mut self, r: usize, next: Option<[f32; 2]>) {
        let followers: Vec<usize> = (self.explorers(r).into_iter())
            .flat_map(|group| group.organizations.iter().copied())
            .filter(|&o| {
                let o = (o != r).then(|| &self.organizations[o]);
                o.is_some_and(|o| o.task.explore.is_some() && o.engaged.is_empty())
            })
            .collect();
        for o in followers {
            self.head_on(o, next);
        }
    }

    /// Has the organization at `r` stand where it is, still exploring.
    fn stand_exploring(&mut self, r: usize) {
        let task = &mut self.organizations[r].task;
        (task.resume, task.pending) = (None, None);
        // Standing already, it's left be: it asks again every tick.
        if self.on_its_way(r) {
            self.stand_here(r);
        }
    }

    /// The best of the places the organization at `r` weighs: the less its
    /// side knows of one, the better, then the more it's worth.
    fn next_to_explore(&mut self, r: usize, explore: Explore) -> Option<[f32; 2]> {
        let rules = self.rules.explore_rules;
        let here = self.centre(r);
        let owner = self.organizations[r].owner;
        let mut places = Vec::new();
        for _ in 0..rules.around_itself {
            let way = self.chance() * TAU;
            let [near, far] = rules.radius;
            let reach = near + self.chance() * (far - near);
            let at = crate::at_angle(here, way, reach);
            places.push((at, rules.itself_value));
        }
        for _ in 0..rules.around_point {
            let way = self.chance() * TAU;
            if let Some(at) = self.fog_ahead(r, owner, explore.point, way) {
                places.push((at, rules.point_value));
            }
        }
        let mut best: Option<Candidate> = None;
        for (at, base) in places {
            if !self.on_the_map(at) {
                continue;
            }
            let Some(at) = self.leader_stands(r, at, SPOT_RINGS) else {
                continue;
            };
            let seen = self.seen_with(&[owner], at);
            let same_way = match explore.heading {
                Some(last) => {
                    let a = heading(here, at);
                    let b = heading(here, last);
                    a.zip(b).map_or(0.0, |(a, b)| dot(a, b))
                }
                None => 0.0,
            };
            let finishing = match seen == Seen::Unexplored && self.finishes(owner, at) {
                true => rules.finishing,
                false => 0.0,
            };
            let value = base
                + rules.per_distance * distance(at, explore.point)
                + rules.same_way * same_way
                + finishing
                + self.chance() * rules.fuzz;
            let better = best
                .as_ref()
                .is_none_or(|b| seen < b.seen || (seen == b.seen && value > b.value));
            if better {
                best = Some(Candidate { at, seen, value });
            }
        }
        best.map(|b| b.at)
    }

    /// The domains the organization at `r`'s members move in.
    fn domains(&self, r: usize) -> Vec<tgmap::Domain> {
        (self.survivors(r)).map(|u| self.units[u].domain).collect()
    }

    /// A place on from `point` along `way`, past the first ground `owner`
    /// has never seen that the organization at `r` could get to, as far
    /// on as that goes up to its rules' tiles into the fog; none if that
    /// way only reaches the map's edge.
    fn fog_ahead(&self, r: usize, owner: u32, point: [f32; 2], way: f32) -> Option<[f32; 2]> {
        let step = [libm::cosf(way) * CELL_SIZE, libm::sinf(way) * CELL_SIZE];
        let leader = &self.units[self.leading(r)];
        let (here, domain) = (leader.position, leader.domain);
        let along = |n: u32| [point[0] + step[0] * n as f32, point[1] + step[1] * n as f32];
        let unseen = |at| self.seen_with(&[owner], at) == Seen::Unexplored;
        let reachable = |at| self.pathing.joined(domain, here, at);
        let fits = |at| unseen(at) && reachable(at);
        let mut n = 0;
        let found = loop {
            let at = along(n);
            if !self.on_the_map(at) {
                return None;
            }
            if fits(at) {
                break n;
            }
            n += 1;
        };
        let into = self.rules.explore_rules.into_fog;
        let last = (found..=found + into)
            .take_while(|&n| self.on_the_map(along(n)) && fits(along(n)))
            .last()?;
        Some(along(last))
    }

    /// Whether `at` is in a region whose neighbours on its island
    /// `owner` has seen every tile of, as it has when there are none.
    fn finishes(&self, owner: u32, at: [f32; 2]) -> bool {
        let regions = &self.regions;
        let Some(region) = regions.at(at) else {
            return false;
        };
        let island = regions.regions[region].island;
        let neighbours: Vec<usize> = (regions.regions[region].neighbours.iter())
            .map(|&(n, _)| n)
            .filter(|&n| regions.regions[n].island == island)
            .collect();
        (regions.tiles_in(&neighbours))
            .all(|t| self.seen_with(&[owner], t.centre()) != Seen::Unexplored)
    }

    pub(crate) fn on_the_map(&self, at: [f32; 2]) -> bool {
        let size = self.pathing.size();
        at.iter().all(|c| (0.0..size).contains(c))
    }

    /// The first spot, of `at` and `rings` rings round it, where the
    /// organization at `r`'s leader alone could stand, on the same stretch
    /// of ground as it and clear of buildings and scenery: units don't
    /// count ([computer-players#recover-spot]).
    ///
    /// [computer-players#recover-spot]: ../../../docs/spec/computer-players.toml
    pub(crate) fn leader_stands(&self, r: usize, at: [f32; 2], rings: u32) -> Option<[f32; 2]> {
        let leader = &self.units[self.leading(r)];
        let (from, facing, domain) = (leader.position, leader.facing, leader.domain);
        crate::summons::rings(at, facing, SPOT_STEP, rings).find(|&spot| {
            let shape = crate::delivery::spot(spot, facing, leader.shape);
            self.pathing.joined(domain, from, spot)
                && self.pathing.room_for(&shape, domain, self.obstacles())
        })
    }

    /// The nearest spot to `at`, within `reach` of it, where some member
    /// of the organization at `r` could stand: on a tile its kind of
    /// ground and clear.
    pub(crate) fn standing_spot(&self, r: usize, at: [f32; 2], reach: f32) -> Option<[f32; 2]> {
        let centre = Tile::at(at);
        let n = (reach / CELL_SIZE).ceil() as i32 + 1;
        let domains = self.domains(r);
        // Kept a little inside the tile, off the edge it shares with one
        // it may not be.
        let inset = CELL_SIZE * 0.01;
        let nearest = |t: Tile| {
            let [cx, cy] = t.centre();
            let half = CELL_SIZE / 2.0 - inset;
            [
                at[0].clamp(cx - half, cx + half),
                at[1].clamp(cy - half, cy + half),
            ]
        };
        (-n..=n)
            .flat_map(|dy| (-n..=n).map(move |dx| centre.offset(dx, dy)))
            .filter(|&t| domains.iter().any(|&d| self.pathing.passable(t, d)))
            .map(|t| match t == centre {
                true => at,
                false => nearest(t),
            })
            .filter(|&spot| within(spot, at, reach))
            .min_by(|&a, &b| distance(a, at).total_cmp(&distance(b, at)))
    }
}

#[cfg(test)]
mod tests {
    use tgdata::{FogSetting, Id};
    use tgmap::{Domain, Pathing, Tile};

    use crate::testing::*;
    use crate::{Command, Refused, Seen, World};

    /// The two-soldier squad of player 7 at 10,10 on an 80 across map
    /// that sees 6 around it, under `fog`.
    fn explorer(fog: FogSetting) -> World {
        let mut w = world(Pathing::uniform(40, Domain::Land));
        let sight = tgdata::Sight {
            range: 6.0,
            remote: 0.0,
        };
        w.rules.sights.insert(Id::from("squad"), sight);
        w.set_fog(fog);
        w
    }

    fn explore(w: &mut World, organization: usize, to: [f32; 2]) -> Result<(), Refused> {
        w.apply(7, Command::Explore { organization, to })
    }

    #[test]
    fn regiments_that_move_explore_while_the_match_has_fog() {
        let mut w = explorer(FogSetting::None);
        assert!(!w.explores(0));
        assert_eq!(explore(&mut w, 0, [30.0, 30.0]), Err(Refused::Unable));
        w.set_fog(FogSetting::Full);
        assert!(w.explores(0));
        assert_eq!(explore(&mut w, 0, [30.0, 30.0]), Ok(()));
        assert_eq!(w.activity(0), "mind_exploring");
        // Nor a lone unit.
        let mut lone = vehicle(0.0, 0.0, None);
        lone.units[0].template = "tank".into();
        lone.set_fog(FogSetting::Full);
        assert!(!lone.explores(0));
    }

    #[test]
    fn a_regiment_led_by_a_packed_truck_explores_too() {
        let mut w = explorer(FogSetting::Full);
        let mut hq = truck();
        hq.template = "regiment_hq".into();
        hq.owner = 7;
        hq.renumber(50);
        hq.place([20.0, 20.0], [0.0, 1.0]);
        let r = w.add_organization(&hq);
        assert!(!w.lone(r));
        assert!(w.explores(r));
        assert_eq!(explore(&mut w, r, [30.0, 30.0]), Ok(()));
    }

    #[test]
    fn it_heads_for_the_point_then_on_into_ground_never_seen_and_never_stops() {
        let mut w = explorer(FogSetting::Full);
        explore(&mut w, 0, [30.0, 30.0]).unwrap();
        assert_eq!(
            w.organizations[0].task.explore.unwrap().heading,
            Some([30.0, 30.0])
        );
        run(&mut w, 15.0);
        let heading = w.organizations[0].task.explore.unwrap().heading;
        assert!(heading.is_some_and(|h| h != [30.0, 30.0]), "{heading:?}");
        let explored = |w: &World| {
            (w.view(7).iter())
                .filter(|&&s| s != Seen::Unexplored)
                .count()
        };
        let before = explored(&w);
        run(&mut w, 60.0);
        assert!(explored(&w) > before);
        assert!(w.organizations[0].task.explore.is_some());
        assert_eq!(w.activity(0), "mind_exploring");
    }

    #[test]
    fn it_prefers_ground_never_seen() {
        let mut w = explorer(FogSetting::Full);
        explore(&mut w, 0, [30.0, 30.0]).unwrap();
        run(&mut w, 15.0);
        for _ in 0..20 {
            let e = w.organizations[0].task.explore.unwrap();
            let next = w.next_to_explore(0, e).unwrap();
            assert_eq!(w.seen_with(&[7], next), Seen::Unexplored);
        }
    }

    #[test]
    fn where_no_member_could_stand_it_chooses_at_once() {
        let mut w = explorer(FogSetting::Full);
        let point = [30.0, 30.0];
        let tile = Tile::at(point);
        for dy in -2..=2 {
            for dx in -2..=2 {
                w.pathing.set(tile.offset(dx, dy), Domain::Naval);
            }
        }
        explore(&mut w, 0, point).unwrap();
        let heading = w.organizations[0].task.explore.unwrap().heading;
        assert!(heading.is_some_and(|h| h != point), "{heading:?}");
    }

    /// Water over every tile from `x` on.
    fn sea_from(w: &mut World, x: f32) {
        let side = w.pathing.side as i32;
        for ty in 0..side {
            for tx in Tile::at([x, 0.0]).x..side {
                w.pathing.set(Tile::new(tx, ty), Domain::Naval);
            }
        }
    }

    #[test]
    fn it_heads_first_for_a_spot_by_the_point_its_leader_could_stand_on() {
        let mut w = explorer(FogSetting::Full);
        sea_from(&mut w, 30.0);
        explore(&mut w, 0, [31.0, 31.0]).unwrap();
        let [x, y] = w.organizations[0].task.explore.unwrap().heading.unwrap();
        assert!(
            x < 30.0 && crate::within([x, y], [31.0, 31.0], 2.01),
            "{x},{y}"
        );
    }

    #[test]
    fn places_it_weighs_near_water_are_moved_onto_ground() {
        let mut w = explorer(FogSetting::Full);
        sea_from(&mut w, 31.0);
        explore(&mut w, 0, [20.0, 20.0]).unwrap();
        for _ in 0..50 {
            let e = w.organizations[0].task.explore.unwrap();
            let Some(next) = w.next_to_explore(0, e) else {
                continue;
            };
            assert!(w.pathing.passable(Tile::at(next), Domain::Land), "{next:?}");
        }
    }

    #[test]
    fn after_a_fight_it_heads_on_for_where_it_was_going() {
        let mut w = explorer(FogSetting::Full);
        explore(&mut w, 0, [60.0, 60.0]).unwrap();
        run(&mut w, 1.0);
        let e = w.organizations[0].task.explore.as_mut().unwrap();
        e.fought = true;
        w.keep_exploring();
        let e = w.organizations[0].task.explore.unwrap();
        assert_eq!(e.heading, Some([60.0, 60.0]));
        assert!(!e.fought && w.underway(0));
        // Done fighting within reach of it, it chooses anew.
        let here = w.centre(0);
        let e = w.organizations[0].task.explore.as_mut().unwrap();
        e.fought = true;
        e.heading = Some(here);
        w.keep_exploring();
        let heading = w.organizations[0].task.explore.unwrap().heading;
        assert_ne!(heading, Some(here));
    }

    #[test]
    fn standing_with_nowhere_to_go_isnt_resting() {
        let mut w = explorer(FogSetting::Full);
        assert!(w.resting(0));
        w.organizations[0].task.explore = Some(super::Explore {
            point: [10.0, 10.0],
            heading: None,
            fought: false,
        });
        assert!(!w.resting(0));
        assert_eq!(w.state(0), None);
    }

    #[test]
    fn another_order_ends_it() {
        let mut w = explorer(FogSetting::Full);
        explore(&mut w, 0, [30.0, 30.0]).unwrap();
        let stop = Command::Stop { organization: 0 };
        w.apply(7, stop).unwrap();
        assert_eq!(w.organizations[0].task.explore, None);
        assert_ne!(w.activity(0), "mind_exploring");
    }

    /// `explorer`, with a second squad of player 7's at 20,10.
    fn explorers() -> World {
        let mut w = explorer(FogSetting::Full);
        let second = organization(11, "squad", 7, member(12, [20.0, 10.0], 3.0));
        w.add_organization(&second);
        w
    }

    #[test]
    fn a_group_goes_where_its_leader_chooses() {
        let mut w = explorers();
        let orders = [(0, [30.0, 30.0]), (1, [40.0, 30.0])]
            .map(|(organization, to)| Command::Explore { organization, to })
            .to_vec();
        w.apply(7, group(orders)).unwrap();
        run(&mut w, 20.0);
        let heading = |r: usize| w.organizations[r].task.explore.unwrap().heading;
        assert!(heading(0).is_some());
        assert_eq!(heading(1), heading(0));
    }

    fn explore_together(w: &mut World, points: [[f32; 2]; 2]) {
        let orders = [(0, points[0]), (1, points[1])]
            .map(|(organization, to)| Command::Explore { organization, to })
            .to_vec();
        w.apply(7, group(orders)).unwrap();
    }

    #[test]
    fn a_group_heads_at_once_for_where_its_leader_does() {
        let mut w = explorers();
        sea_from(&mut w, 50.0);
        // The leader can't stand near its point, so chooses at once; the
        // other's point is in the sea too.
        explore_together(&mut w, [[60.0, 30.0], [70.0, 30.0]]);
        let heading = |r: usize| w.organizations[r].task.explore.unwrap().heading;
        assert!(heading(0).is_some());
        assert_eq!(heading(1), heading(0));
        assert!(w.underway(1));
    }

    #[test]
    fn a_group_sent_to_explore_anew_follows_a_leader_not_ordered_first() {
        let mut w = explorers();
        w.organizations[1].foremost = Some("scout".into());
        w.rules.group_priorities.insert("scout".into(), 1);
        let heading = |w: &World, r: usize| w.organizations[r].task.explore.unwrap().heading;
        explore_together(&mut w, [[30.0, 30.0], [30.0, 30.0]]);
        assert!(heading(&w, 1).is_some());
        assert_eq!(heading(&w, 0), heading(&w, 1));
        let before = heading(&w, 1);
        explore_together(&mut w, [[40.0, 30.0], [40.0, 30.0]]);
        assert_ne!(heading(&w, 1), before);
        assert_eq!(heading(&w, 0), heading(&w, 1));
    }

    #[test]
    fn with_nowhere_for_its_leader_to_go_a_group_stands() {
        let mut w = explorers();
        explore_together(&mut w, [[30.0, 30.0], [40.0, 30.0]]);
        run(&mut w, 2.0);
        w.rules.explore_rules.around_itself = 0;
        w.rules.explore_rules.around_point = 0;
        let here = w.centre(0);
        w.organizations[0].task.explore.as_mut().unwrap().heading = Some(here);
        w.keep_exploring();
        assert_eq!(w.organizations[1].task.explore.unwrap().heading, None);
        run(&mut w, 2.0);
        let at = w.centre(1);
        run(&mut w, 3.0);
        assert!(crate::distance(w.centre(1), at) < 0.5);
        assert!(w.organizations[1].task.explore.is_some());
    }

    #[test]
    fn a_group_heads_for_its_point_not_where_one_of_it_was_exploring() {
        let mut w = explorers();
        explore(&mut w, 1, [60.0, 60.0]).unwrap();
        explore_together(&mut w, [[30.0, 30.0], [30.0, 30.0]]);
        let heading = |r: usize| w.organizations[r].task.explore.unwrap().heading;
        assert_eq!([heading(0), heading(1)], [Some([30.0, 30.0]); 2]);
    }

    #[test]
    fn one_of_a_group_sent_to_explore_alone_neither_leads_nor_follows_it() {
        for alone in [0, 1] {
            let mut w = explorers();
            explore_together(&mut w, [[30.0, 30.0], [30.0, 30.0]]);
            explore(&mut w, alone, [60.0, 60.0]).unwrap();
            let heading = |r: usize| w.organizations[r].task.explore.unwrap().heading;
            assert_eq!(heading(alone), Some([60.0, 60.0]));
            assert_eq!(heading(1 - alone), Some([30.0, 30.0]));
        }
    }

    /// Has nothing to weigh, so nowhere to go.
    fn nowhere(w: &mut World) {
        w.rules.explore_rules.around_itself = 0;
        w.rules.explore_rules.around_point = 0;
    }

    #[test]
    fn a_group_whose_leader_has_nowhere_to_go_explores_on() {
        let mut w = explorers();
        nowhere(&mut w);
        explore_together(&mut w, [[12.0, 12.0], [22.0, 12.0]]);
        run(&mut w, 20.0);
        assert!((0..2).all(|r| w.organizations[r].task.explore.is_some()));
        assert!((0..2).all(|r| !w.on_its_way(r)));
    }

    #[test]
    fn a_group_reforming_after_a_fight_explores_on() {
        let mut w = explorers();
        explore_together(&mut w, [[60.0, 60.0], [60.0, 60.0]]);
        for o in &mut w.organizations {
            o.mind = crate::Mind::Reforming { until: 3.0 };
        }
        run(&mut w, 5.0);
        assert!((0..2).all(|r| w.organizations[r].task.explore.is_some()));
    }

    /// `explorers`, with a lone truck, 2, of player 7's that comes first.
    fn with_a_truck() -> World {
        let mut w = explorers();
        let mut lone = truck();
        lone.owner = 7;
        lone.renumber(50);
        lone.place([15.0, 14.0], [0.0, 1.0]);
        let r = w.add_organization(&lone);
        assert!(w.lone(r) && !w.explores(r));
        w.organizations[r].foremost = Some("truck".into());
        w.rules.group_priorities.insert("truck".into(), 1);
        w
    }

    fn all_explore(w: &mut World, to: [f32; 2]) {
        let orders = (0..w.organizations.len())
            .map(|organization| Command::Explore { organization, to })
            .collect();
        w.apply(7, group(orders)).unwrap();
    }

    fn explorer_of(w: &World) -> Option<usize> {
        w.explorers(0).unwrap().explorer
    }

    /// [movement#group-explore-stand-in].
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    #[test]
    fn one_that_cant_explore_goes_to_its_place_round_the_point_and_stays() {
        let mut w = with_a_truck();
        all_explore(&mut w, [30.0, 30.0]);
        assert_eq!(w.explorers(0).unwrap().organizations[0], 2);
        assert_eq!(explorer_of(&w), Some(0));
        let sent = w.sent_to(2);
        assert!(crate::within(sent, [30.0, 30.0], 18.0));
        run(&mut w, 30.0);
        assert_ne!(
            w.organizations[0].task.explore.unwrap().heading,
            Some([30.0, 30.0])
        );
        assert!(w.organizations[2].task.explore.is_none());
        assert!(crate::distance(w.sent_to(2), sent) < 1.0);
    }

    /// [movement#group-explore-stand-in].
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    #[test]
    fn one_that_cant_explore_plans_again_for_its_place_in_the_circle_as_it_is_now() {
        let point = [50.0, 50.0];
        let again = |circle: Option<[f32; 2]>| {
            let mut w = with_a_truck();
            all_explore(&mut w, point);
            let id = w.organizations[2].group.unwrap();
            let slot = |w: &World| w.groups[0].organizations.iter().position(|&o| o == 2);
            let i = slot(&w).unwrap();
            w.groups[0].places[i] = [8.0, 0.0];
            let to = w.place_round(id, 2, point).unwrap();
            let facing = w.organizations[2].facing;
            w.send_now(2, to, facing);
            w.organizations[2].turn_to = None;
            run(&mut w, 1.0);
            assert_eq!(w.sent_to(2), to);
            let u = w.organizations[2].units[0];
            w.groups[0].circle = circle;
            // On its way, it holds to where it was sent until it plans.
            w.tick();
            assert_eq!(w.sent_to(2), to);
            w.units[u].drop_path();
            w.tick();
            assert!(w.units[u].moving());
            assert_eq!(w.units[u].course.goal, Some(w.sent_to(2)));
            (to, w.sent_to(2), w.zone_radius(&w.groups[0].organizations))
        };
        let (to, now, reach) = again(None);
        assert_eq!(now, to);
        // Its place still inside, it keeps it.
        assert_eq!(again(Some(point)).1, to);
        // Off the far side of the point, it comes in only as far as it must.
        let away = crate::heading(to, point).unwrap();
        let by = reach - 3.0;
        let circle = [point[0] + away[0] * by, point[1] + away[1] * by];
        let now = again(Some(circle)).1;
        assert!(crate::within(now, circle, reach), "{now:?}");
        assert!(crate::distance(now, to) > 1.0 && crate::distance(now, point) > 0.5);
        // With none of the way inside, it goes right to the point's tile.
        let far = [point[0] + away[0] * 70.0, point[1] + away[1] * 70.0];
        assert_eq!(again(Some(far)).1, Tile::at(point).centre());
    }

    /// [movement#group-explore-stand-in].
    ///
    /// [movement#group-explore-stand-in]: ../../../docs/spec/movement.toml
    #[test]
    fn after_a_fight_only_one_still_on_its_way_heads_for_the_circle_as_it_is_now() {
        let point = [30.0, 30.0];
        let after_a_fight = |seconds: f32| {
            let mut w = with_a_truck();
            w.organizations[0].taking_part = false;
            all_explore(&mut w, point);
            run_until(&mut w, 1.0, |w| {
                w.units[w.organizations[2].units[0]].moving()
            });
            if seconds > 0.0 {
                run_until(&mut w, seconds, |w| !w.underway(2));
            }
            w.groups[0].circle = Some([75.0, 75.0]);
            let before = w.sent_to(2);
            w.hold(2, crate::Piece::Organization(0));
            w.disengage(2);
            (before, w.sent_to(2))
        };
        let (before, after) = after_a_fight(60.0);
        assert!(crate::within(before, after, 0.5), "{before:?} {after:?}");
        assert_eq!(after_a_fight(0.0).1, Tile::at(point).centre());
    }

    /// [movement#group-explore].
    ///
    /// [movement#group-explore]: ../../../docs/spec/movement.toml
    #[test]
    fn a_group_that_loses_its_leader_starts_over_behind_the_next() {
        let mut w = explorers();
        all_explore(&mut w, [30.0, 30.0]);
        run(&mut w, 0.5);
        let e = w.organizations[1].task.explore.as_mut().unwrap();
        e.heading = Some([60.0, 60.0]);
        // Not taking part, it still leads until it leaves.
        w.organizations[0].taking_part = false;
        assert!(w.chooses(0) && !w.chooses(1));
        w.leave_group(0);
        assert!(!w.chooses(1));
        run(&mut w, 1.1);
        assert!(w.chooses(1));
        let heading = w.organizations[1].task.explore.unwrap().heading;
        assert_eq!(heading, Some([30.0, 30.0]));
    }

    #[test]
    fn a_groups_regiments_head_for_their_places_round_where_its_leader_chose() {
        let mut w = explorers();
        all_explore(&mut w, [30.0, 30.0]);
        let id = w.organizations[0].group.unwrap();
        for r in 0..2 {
            let place = w.place_round(id, r, [30.0, 30.0]).unwrap();
            assert_eq!(w.sent_to(r), place);
        }
        assert_ne!(w.sent_to(0), w.sent_to(1));
    }

    /// [movement#group-explore-fight].
    ///
    /// [movement#group-explore-fight]: ../../../docs/spec/movement.toml
    #[test]
    fn one_guarding_in_a_groups_fight_doesnt_follow_its_leader() {
        let mut w = explorers();
        all_explore(&mut w, [30.0, 30.0]);
        let piece = crate::Piece::Organization(0);
        let guard = Command::GuardPiece {
            organization: 1,
            piece,
        };
        w.give_order(7, guard, true).unwrap();
        w.lead_on(0, Some([60.0, 60.0]));
        assert!(w.organizations[1].task.guard.is_some());
        assert!(!crate::within(w.sent_to(1), [60.0, 60.0], 18.0));
    }

    #[test]
    fn with_nowhere_to_go_a_regiment_on_the_move_stops() {
        let mut w = explorer(FogSetting::Full);
        move_to(&mut w, 7, 0, [60.0, 10.0]);
        run(&mut w, 2.0);
        assert!(w.on_its_way(0));
        nowhere(&mut w);
        sea_from(&mut w, 65.0);
        explore(&mut w, 0, [75.0, 75.0]).unwrap();
        assert_eq!(w.organizations[0].task.explore.unwrap().heading, None);
        run(&mut w, 2.0);
        let at = w.centre(0);
        assert!(!w.on_its_way(0) && at[0] < 40.0, "{at:?}");
        run(&mut w, 3.0);
        assert!(crate::distance(w.centre(0), at) < 0.5);
        assert!(w.organizations[0].task.explore.is_some());
    }

    /// [combat#move-out-of-fight].
    ///
    /// [combat#move-out-of-fight]: ../../../docs/spec/combat.toml
    #[test]
    fn only_a_formation_that_isnt_aggressive_leaves_a_fight_to_explore() {
        for aggressive in [false, true] {
            let mut w = explorers();
            w.organizations[1].owner = 1;
            let o = &mut w.organizations[0];
            let formation = o.formation;
            o.formations[formation].aggressive = aggressive;
            o.engaged.push(crate::Piece::Organization(1));
            explore(&mut w, 0, [30.0, 30.0]).unwrap();
            let o = &w.organizations[0];
            assert_eq!(o.engaged.is_empty(), !aggressive);
            assert_eq!(o.task.pending.is_some(), !aggressive);
            assert_eq!(o.task.explore.unwrap().heading, Some([30.0, 30.0]));
        }
    }

    /// [movement#explore-first-destination].
    ///
    /// [movement#explore-first-destination]: ../../../docs/spec/movement.toml
    #[test]
    fn a_spot_its_leader_doesnt_fit_or_cant_reach_isnt_one_to_stand_on() {
        let mut w = explorer(FogSetting::Full);
        sea_from(&mut w, 30.0);
        let sized = |w: &mut World, radius| {
            for u in &mut w.units {
                u.shape = Some(tgdata::Shape::Circle { radius });
            }
        };
        let spot = |w: &World, at| w.leader_stands(0, at, super::SPOT_RINGS);
        let shore = [29.0, 41.0];
        sized(&mut w, 0.5);
        assert_eq!(spot(&w, shore), Some(shore));
        sized(&mut w, 1.5);
        let [x, y] = spot(&w, shore).unwrap();
        assert!(x < 28.5 && crate::within([x, y], shore, 2.01), "{x},{y}");
        // An island with room for it.
        for ty in 18..24 {
            for tx in 20..26 {
                w.pathing.set(Tile::new(tx, ty), Domain::Land);
            }
        }
        assert_eq!(spot(&w, [46.0, 42.0]), None);
    }

    #[test]
    fn the_look_into_unseen_ground_stops_at_the_shore() {
        let mut w = explorer(FogSetting::Full);
        sea_from(&mut w, 40.0);
        let [x, y] = w.fog_ahead(0, 7, [31.0, 31.0], 0.0).unwrap();
        assert!((38.0..40.0).contains(&x) && y == 31.0, "{x},{y}");
    }

    #[test]
    fn the_finishing_bonus_goes_where_every_neighbouring_region_is_explored() {
        let mut w = explorer(FogSetting::Full);
        let side = w.pathing.size();
        let at = |x: f32, next: usize| tgmap::Region {
            centre: [x, side / 2.0],
            neighbours: vec![(next, side / 2.0)],
            island: None,
        };
        let regions = vec![at(side / 4.0, 1), at(side * 3.0 / 4.0, 0)];
        w.regions = std::sync::Arc::new(tgmap::Regions::laid_out(&w.pathing, regions));
        let left = [10.0, 40.0];
        assert!(!w.finishes(7, left));
        // Seeing all of the right half, but not its own, finishes the left.
        for y in (0..80).step_by(4) {
            for x in (40..80).step_by(4) {
                w.fog.see(7, [x as f32 + 2.0, y as f32 + 2.0], 3.0);
            }
        }
        assert!(w.finishes(7, left));
        assert_eq!(w.seen_with(&[7], left), Seen::Unexplored);
    }
}
