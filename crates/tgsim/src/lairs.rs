//! Lairs: "Lairs" in `docs/spec/settlements.toml`.

use std::collections::HashMap;
use std::f32::consts::TAU;
use std::iter::once;

use tgdata::{Id, Lair};
use tgmap::pathing::Domain;

use crate::delivery::spot;
use crate::geometry::{at_angle, bounding_radius, heading};
use crate::{Notice, World};

/// What a lair has been up to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Den {
    /// The ids of the lairs it's founded, those gone since included.
    pub children: Vec<u32>,
    /// Whether it leaves what it's founded to itself, and only raids
    /// ([saved-state#lair-unguarded]).
    ///
    /// [saved-state#lair-unguarded]: ../../../docs/spec/saved-state.toml
    pub unguarded: bool,
    /// The game time of its next event, while it's waiting for one.
    pub due: Option<f32>,
}

crate::digest!(Den {
    children,
    unguarded,
    due
});

impl World {
    /// What the lair whose id is `id` has been up to.
    pub fn den(&self, id: u32) -> Den {
        self.dens.get(&id).cloned().unwrap_or_default()
    }

    /// Gives lairs back what they'd been up to when the map was saved, by
    /// id.
    pub(crate) fn resume_lairs(&mut self, saved: &HashMap<u32, tgmap::Lair>) {
        for building in &self.buildings {
            if let Some(lair) = saved.get(&building.id) {
                let den = Den {
                    children: lair.children.clone(),
                    unguarded: lair.unguarded != 0,
                    due: Some(lair.next_event).filter(|&at| at >= 0.0),
                };
                self.dens.insert(building.id, den);
            }
        }
    }

    /// Has each lair at its full strength wait for its next event, and see
    /// to it when it's due ([settlements#lair-events]).
    ///
    /// [settlements#lair-events]: ../../../docs/spec/settlements.toml
    pub(crate) fn keep_lairs(&mut self) {
        for b in 0..self.buildings.len() {
            let building = &self.buildings[b];
            let lair = self.rules.lairs.get(&building.template);
            let Some(lair) = lair.filter(|l| l.event_time > 0.0) else {
                continue;
            };
            if building.gone() || building.constructing {
                continue;
            }
            let whole = building.airbase.hangar.iter().all(|p| p.ready());
            let (now, next) = (self.time, self.time + lair.event_time);
            let due = &mut self.dens.entry(building.id).or_default().due;
            match *due {
                _ if !whole => *due = None,
                None => *due = Some(next),
                Some(at) if now >= at => {
                    *due = Some(next);
                    let lair = lair.clone();
                    self.have_event(b, &lair);
                }
                Some(_) => {}
            }
        }
    }

    /// Has the lair at `b` do whatever comes of an event, if anything does
    /// ([settlements#lair-events]).
    ///
    /// [settlements#lair-events]: ../../../docs/spec/settlements.toml
    fn have_event(&mut self, b: usize, lair: &Lair) {
        if self.chance() >= lair.event_chance {
            return;
        }
        let den = self.den(self.buildings[b].id);
        if den.unguarded || self.chance() < lair.marauder_chance {
            self.send_marauders(b);
            return;
        }
        let Some(child) = &lair.spawns else {
            return;
        };
        let room = (den.children.len() as u32) < lair.spawn_max;
        if !room || !self.found_lair(b, child, lair.spawn_distance) {
            self.send_marauders(b);
        }
    }

    /// Lets the first company of raiders the lair at `b` can make up go for
    /// good, their places in it left empty ([settlements#lair-marauders]).
    ///
    /// [settlements#lair-marauders]: ../../../docs/spec/settlements.toml
    fn send_marauders(&mut self, b: usize) {
        let building = &self.buildings[b];
        let companies = (self.rules.airfields.get(&building.template))
            .map(|a| a.companies.clone())
            .unwrap_or_default();
        let towards = match self.nearest_intruder_of(b) {
            Some(enemy) => self.middle(enemy),
            None => building.position,
        };
        let made_up = (companies.iter().filter(|c| c.offensive))
            .find_map(|c| self.make_up(b, &c.template, self.may_come_out_short(b, c)));
        let Some((company, made)) = made_up else {
            return;
        };
        let Some(r) = self.let_out(b, company, &made, towards) else {
            return;
        };
        self.tell_dispatched(b);
        let units = &self.organizations[r].units;
        for berth in &mut self.buildings[b].airbase.hangar {
            if berth.outside.is_some_and(|u| units.contains(&u)) {
                (berth.outside, berth.health) = (None, 0.0);
            }
        }
    }

    /// Founds a lair of `template` as a site about as far from the one at
    /// `b` as `distance` allows, returning whether there was room for it
    /// ([settlements#lair-children]).
    ///
    /// [settlements#lair-children]: ../../../docs/spec/settlements.toml
    fn found_lair(&mut self, b: usize, template: &Id, distance: [f32; 2]) -> bool {
        let Some(mut child) = self.rules.lair_buildings.get(template).cloned() else {
            return false;
        };
        let parent = &self.buildings[b];
        let (id, owner, from, facing) = (parent.id, parent.owner, parent.position, parent.facing);
        let [least, most] = distance;
        let far = least + (most - least) * self.chance();
        let mut along = facing;
        let mut at = None;
        for _ in 0..self.rules.lair_tries {
            let point = at_angle(from, self.chance() * TAU, far);
            let Some((spot, ringed)) = self.clear_for_lair(&child, point, along) else {
                continue;
            };
            if self.room_for_lair(owner, &child, spot, facing) {
                at = Some(spot);
                break;
            }
            // Where the next look round starts, after one refused.
            if ringed {
                along = heading(point, spot).unwrap_or(along);
            }
        }
        let Some(at) = at else {
            return false;
        };
        (child.id, child.owner) = (self.take_ids(1), owner);
        self.set_down(&mut child, at, facing);
        if let Some(o) = &child.obstacle {
            self.clear_under(o);
        }
        let i = self.buildings.len();
        self.push_buildings(std::slice::from_ref(&child), true);
        let site = &mut self.buildings[i];
        (site.constructing, site.health) = (true, 1.0);
        self.dens.entry(id).or_default().children.push(child.id);
        true
    }

    /// The first spot at or round `at` clear for `child` to stand on, looked
    /// for starting the way `along`, and whether it's on one of the rings
    /// round it ([settlements#lair-child-spot]).
    ///
    /// [settlements#lair-child-spot]: ../../../docs/spec/settlements.toml
    fn clear_for_lair(
        &self,
        child: &tgmap::Building,
        at: [f32; 2],
        along: [f32; 2],
    ) -> Option<([f32; 2], bool)> {
        let shape = child.obstacle.as_ref().map(|o| o.shape);
        let radius = shape.map_or(0.0, bounding_radius);
        let blocking = self.blocking();
        (self
            .recruit_spots(at, along, 2.0 * radius, radius)
            .into_iter()
            .enumerate())
        .map(|(i, (p, _))| (self.stood_at(&child.template, p), i > 0))
        .find(|&(p, _)| {
            let stands = once(p);
            self.first_clear(stands, child.facing, shape, &blocking)
                .is_some()
        })
    }

    /// Whether `child` may be put up at `at` for `owner`, with the gap round
    /// it and out of settlements as any building must be
    /// ([settlements#lair-child-room]).
    ///
    /// [settlements#lair-child-room]: ../../../docs/spec/settlements.toml
    pub(crate) fn room_for_lair(
        &self,
        owner: u32,
        child: &tgmap::Building,
        at: [f32; 2],
        facing: [f32; 2],
    ) -> bool {
        let shape = child.obstacle.as_ref().map(|o| o.shape);
        let ground = spot(at, facing, shape);
        let mut room = ground.clone();
        if let Some(shape) = shape {
            room.shape = shape.padded(self.rules.building_padding);
            room.soft = room.shape;
        }
        let enemies = self.unit_spots(|u| self.in_way_of(owner, u));
        self.clear(&room)
            && self.pathing.room_for(&room, Domain::Land, &enemies)
            && self.zones_admit(owner, &child.template, &ground)
    }

    /// The ids of the lairs the building whose id is `id` has founded and
    /// its workers are to raise ([settlements#lair-workers]).
    ///
    /// [settlements#lair-workers]: ../../../docs/spec/settlements.toml
    pub(crate) fn children_going_up(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        (self.dens.get(&id).filter(|d| !d.unguarded).into_iter())
            .flat_map(|d| d.children.iter().copied())
            .filter(|&child| {
                (self.building_by_id(child)).is_some_and(|b| self.buildings[b].constructing)
            })
    }

    /// Pays `player`, credited with killing the building at `b`, what it
    /// holds if it's a lair ([settlements#lair-reward]).
    ///
    /// [settlements#lair-reward]: ../../../docs/spec/settlements.toml
    pub(crate) fn pay_for_lair(&mut self, b: usize, player: u32) {
        let Some(lair) = self.rules.lairs.get(&self.buildings[b].template) else {
            return;
        };
        let [least, most] = lair.reward;
        if most <= 0.0 || !self.sees_building(player, b) {
            return;
        }
        let amount = least + (most - least) * self.chance();
        self.set_stockpile(player, self.stockpile(player) + amount);
        self.notices.push(Notice::LairReward {
            player,
            building: b,
            amount,
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::denizens::tests::{HALL, MILL};
    use crate::militia::tests::garrison;
    use crate::testing::*;
    use crate::{Notice, World, distance};

    /// Player 1's soldier, and a lair of player 2's holding 45 to 65.
    fn lair() -> World {
        let mut den = building(20, 2, [10.0, 20.0]);
        (den.template, den.health) = ("lair".into(), 0.2);
        let mut w = siege(&[den]);
        let lair = tgdata::Lair {
            reward: [45.0, 65.0],
            ..Default::default()
        };
        w.rules.lairs.insert("lair".into(), lair);
        w.rules.economy.stockpile_max = 1000.0;
        w.set_stockpile(1, 100.0);
        w
    }

    fn rewards(w: &World) -> Vec<(u32, f32)> {
        (w.notices.iter())
            .filter_map(|n| match *n {
                Notice::LairReward { player, amount, .. } => Some((player, amount)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn killing_a_lair_pays_its_killer_once() {
        let mut w = lair();
        run_until(&mut w, 60.0, |w| w.buildings[0].gone());
        let paid = rewards(&w);
        assert_eq!(paid.len(), 1);
        let (player, amount) = paid[0];
        assert_eq!(player, 1);
        assert!((45.0..=65.0).contains(&amount), "{amount}");
        assert_eq!(w.stockpile(1), 100.0 + amount);
    }

    #[test]
    fn a_lair_nobodys_credited_with_pays_no_one() {
        let mut w = lair();
        w.fall(0, None);
        assert!(w.buildings[0].gone());
        assert_eq!(rewards(&w), []);
    }

    /// A camp with the hall's guards and pikes, and no workers in, that has an
    /// event every ten seconds, raiding `raids` of the time.
    fn camp(raids: f32) -> World {
        let mut w = garrison(0);
        w.settlements.clear();
        w.rules.zones = Default::default();
        w.rules
            .airfields
            .get_mut(&"hall".into())
            .unwrap()
            .companies
            .push(tgdata::DenizenCompany {
                template: "workers".into(),
                works: true,
                offensive: false,
                defensive: false,
            });
        let lair = tgdata::Lair {
            spawns: Some("hall".into()),
            spawn_max: 1,
            spawn_distance: [14.0, 16.0],
            event_time: 10.0,
            event_chance: 1.0,
            marauder_chance: raids,
            reward: [0.0; 2],
        };
        w.rules.lairs.insert("hall".into(), lair);
        let mut child = building(1, 0, [0.0; 2]);
        child.template = "hall".into();
        child.fighter.flags.push("constructable".into());
        w.rules.lair_buildings.insert("hall".into(), child);
        w
    }

    fn companies(w: &World) -> Vec<usize> {
        (0..w.organizations.len())
            .filter(|&r| !w.destroyed(r))
            .collect()
    }

    #[test]
    fn a_lair_waits_for_its_event_only_while_everyones_in_and_well() {
        // `settlements#lair-events`
        let mut w = camp(1.0);
        w.rules.resupply_rates.clear();
        run(&mut w, 5.0);
        w.buildings[HALL].airbase.hangar[3].health = 0.5;
        run(&mut w, 20.0);
        assert_eq!(companies(&w), []);
        assert_eq!(w.den(w.buildings[HALL].id).due, None);
        w.buildings[HALL].airbase.hangar[3].health = 1.0;
        run(&mut w, 9.0);
        assert_eq!(companies(&w), []);
        run(&mut w, 2.0);
        assert_eq!(companies(&w).len(), 1);
    }

    #[test]
    fn marauders_leave_for_good_and_their_places_fill_again() {
        // `settlements#lair-marauders`
        let mut w = camp(1.0);
        run_until(&mut w, 11.0, |w| !companies(w).is_empty());
        let r = companies(&w)[0];
        assert_eq!(w.organizations[r].template, "guards");
        assert!(w.organizations[r].housed.is_none());
        let berths = &w.buildings[HALL].airbase.hangar;
        assert!(berths.iter().all(|p| p.home()));
        assert_eq!(berths.iter().filter(|p| p.health < 1.0).count(), 2);
        run_until(&mut w, 60.0, |w| {
            w.buildings[HALL].airbase.hangar.iter().all(|p| p.ready())
        });
        assert!(!w.destroyed(r));
    }

    #[test]
    fn a_lair_founds_as_many_as_its_let_then_raids() {
        // `settlements#lair-children`
        let mut w = camp(0.0);
        run_until(&mut w, 11.0, |w| w.buildings.len() == 3);
        let (parent, child) = (&w.buildings[HALL], &w.buildings[2]);
        assert!(child.constructing && child.owner == parent.owner);
        let apart = distance(parent.position, child.position);
        // As far off as it was picked, give or take the rings round there.
        assert!((5.0..=25.0).contains(&apart), "{apart}");
        assert_eq!(w.den(parent.id).children, [child.id]);
        w.remove(2, crate::State::Sold(w.time));
        run_until(&mut w, 30.0, |w| !companies(w).is_empty());
        assert_eq!(w.buildings.len(), 3);
    }

    #[test]
    fn a_lair_with_nowhere_for_another_raids_instead() {
        let mut w = camp(0.0);
        w.rules.lair_buildings.clear();
        run(&mut w, 11.0);
        assert_eq!((w.buildings.len(), companies(&w).len()), (2, 1));
    }

    #[test]
    fn a_lairs_workers_raise_what_it_founds_unless_its_unguarded() {
        // `settlements#lair-workers`, `saved-state#lair-unguarded`
        let mut w = camp(0.0);
        let stock = &mut w.rules.airfields.get_mut(&"hall".into()).unwrap().stock;
        stock[2] = "worker".into();
        stock[3] = "worker".into();
        for place in [2, 3] {
            w.buildings[HALL].airbase.hangar[place].template = "worker".into();
        }
        let id = w.buildings[HALL].id;
        run_until(&mut w, 11.0, |w| w.buildings.len() == 3);
        let mut left = w.clone();
        left.dens.get_mut(&id).unwrap().unguarded = true;
        run(&mut left, 5.0);
        assert_eq!(companies(&left), []);
        run_until(&mut w, 5.0, |w| !companies(w).is_empty());
        assert_eq!(w.organizations[companies(&w)[0]].template, "workers");
        run_until(&mut w, 120.0, |w| !w.buildings[2].constructing);
        // It's a lair itself now, at full strength from the start.
        assert!(w.buildings[2].airbase.hangar.iter().all(|p| p.ready()));
        run(&mut w, 0.2);
        assert!(w.den(w.buildings[2].id).due.is_some());
    }

    #[test]
    fn a_lairs_child_stands_clear_with_a_gap_round_it() {
        // `settlements#lair-child-spot`, `settlements#lair-child-room`
        let mut w = camp(0.0);
        w.rules.building_padding = 2.0;
        let mut child = w.rules.lair_buildings[&"hall".into()].clone();
        let square = tgdata::Shape::Rect {
            width: 4.0,
            height: 4.0,
        };
        let o = child.obstacle.as_mut().unwrap();
        (o.shape, o.soft) = (square, square);
        let south = [0.0, -1.0];
        let open = [20.0, 20.0];
        assert_eq!(w.clear_for_lair(&child, open, south), Some((open, false)));
        assert!(w.room_for_lair(1, &child, open, south));
        // On top of the camp it looks round, twice its radius off.
        let beside = [w.buildings[MILL].position[0] - 4.0, 40.0];
        let (found, ringed) = w.clear_for_lair(&child, beside, south).unwrap();
        assert!(ringed);
        assert!(distance(found, beside) > 5.0, "{found:?}");
        // An enemy's unit in the gap is in its way, one of its own isn't.
        for (owner, room) in [(2, false), (1, true)] {
            let mut w = w.clone();
            let mut near = member(90, [20.0, 23.0], 0.0);
            near.shape = Some(tgdata::Shape::Circle { radius: 0.5 });
            w.add_new_organization(organization(91, "squad", owner, near));
            assert_eq!(w.clear_for_lair(&child, open, south), Some((open, false)));
            assert_eq!(w.room_for_lair(1, &child, open, south), room);
        }
    }

    #[test]
    fn a_saved_lair_goes_on_from_where_it_was() {
        // `saved-state#lair-unused`, `saved-state#lair-unguarded`
        let mut w = camp(1.0);
        let id = w.buildings[HALL].id;
        let saved = |next_event| tgmap::Lair {
            children: vec![7],
            unguarded: 1,
            next_event,
            ..tgmap::Lair::empty(0)
        };
        w.resume_lairs(&[(id, saved(-1.0))].into());
        assert_eq!(w.den(id).due, None);
        w.resume_lairs(&[(id, saved(4.0))].into());
        let den = w.den(id);
        assert!(den.unguarded && den.children == [7]);
        run(&mut w, 3.5);
        assert_eq!(companies(&w), []);
        run(&mut w, 1.0);
        assert_eq!(companies(&w).len(), 1);
    }

    #[test]
    fn militia_face_a_job_thats_waiting_rather_than_the_enemy() {
        // `settlements#where-company-appears`
        let mut w = camp(0.0);
        w.rules.lairs.clear();
        w.rules.resupply_rates.clear();
        (w.buildings[MILL].constructing, w.buildings[MILL].health) = (true, 10.0);
        let (hall, site) = (w.buildings[HALL].id, w.buildings[MILL].id);
        w.dens.entry(hall).or_default().children.push(site);
        crate::militia::tests::enemy(&mut w, 16.0);
        run_until(&mut w, 3.0, |w| companies(w).len() == 2);
        let r = companies(&w)[1];
        let [x, y] = w.organizations[r].position;
        assert!(x > 42.0 && (y - 40.0).abs() < 2.0, "{x} {y}");
    }
}
