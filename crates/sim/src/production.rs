//! Buildings' queues: putting out what they commission and sending it on.

use std::collections::VecDeque;

use crate::delivery::spot;
use crate::summons::rings_round;
use crate::{
    Commission, Notice, Work, World, at_angle, bearing, bounding_radius, deploy_point, distance,
    heading,
};

/// How far apart the rings round where a regiment or company comes out
/// are, in world units: the game's search goes out roughly a unit at a
/// time.
const RING_STEP: f32 = 1.0;

/// Moves the first commission of `queue`, `progress` seconds under way, on
/// by `step`, giving it once it's done.
pub(crate) fn advance_queue(
    queue: &mut VecDeque<Commission>,
    progress: &mut f32,
    step: f32,
    no_wait: bool,
) -> Option<Commission> {
    let first = queue.front_mut()?;
    // Its time is fixed as it starts: script-commands#no-wait-cheat.
    if *progress == 0.0 && no_wait {
        first.seconds = crate::cheats::NO_WAIT_SECONDS;
    }
    *progress += step;
    if *progress < first.seconds {
        return None;
    }
    *progress = 0.0;
    queue.pop_front()
}

impl World {
    pub(crate) fn enqueue(&mut self, building: usize, mut commission: Commission) {
        commission.id = self.next_commission;
        self.next_commission += 1;
        self.buildings[building].queue.push_back(commission);
    }

    /// Calls off all a building's commissions, giving its owner back what
    /// they paid.
    pub(crate) fn drop_queue(&mut self, building: usize) {
        let b = &mut self.buildings[building];
        let refund: f32 = b.queue.drain(..).map(|c| c.paid).sum();
        b.progress = 0.0;
        b.paused = None;
        let owner = b.owner;
        self.refund(owner, refund);
    }

    /// Moves buildings on with what they're commissioning, and puts out
    /// what's done where they deploy it, sent on to where it goes.
    pub(crate) fn produce(&mut self) {
        for b in 0..self.buildings.len() {
            if self.held_up(b) {
                continue;
            }
            let (step, no_wait) = (self.step(), self.no_wait);
            let building = &mut self.buildings[b];
            let (queue, progress) = (&mut building.queue, &mut building.progress);
            let Some(done) = advance_queue(queue, progress, step, no_wait) else {
                continue;
            };
            let mut organization = match done.work {
                Work::Raise(organization) => *organization,
                Work::Research(item) => {
                    self.researched(b, &item);
                    continue;
                }
            };
            // One whose transport can't be made is refunded, unheard.
            if let Some(to) = done.to {
                if !self.dispatch(b, organization, done.paid, to) {
                    let owner = self.buildings[b].owner;
                    self.refund(owner, done.paid);
                }
                continue;
            }
            let building = &self.buildings[b];
            let (position, facing, owner) = (building.position, building.facing, building.owner);
            let rally = building.rally;
            organization.owner = owner;
            // Without points to come out by, a lone unit is made only
            // where there's no room round the building, the game using its
            // search the wrong way round, and refunded otherwise.
            if building.deploy.is_none() && organization.lone() {
                let shape = organization.members[0].shape;
                // Only things stand in the way, not the ground.
                let blocking = self.blocking();
                let clear = |&(p, f): &([f32; 2], [f32; 2])| {
                    let there = spot(p, f, shape);
                    blocking.iter().all(|o| !o.blocks(&there))
                };
                if self.lone_spots(b, shape).iter().any(clear) {
                    self.refund(owner, done.paid);
                    continue;
                }
                organization.place(position, facing);
                let r = self.add_new_organization(organization);
                self.put_out(b, r, rally);
                continue;
            }
            // A regiment's put round the building.
            let Some(deploy) = building.deploy else {
                let template = organization.template.clone();
                match self.come_out(b, organization) {
                    Some(r) => self.put_out(b, r, rally),
                    None => {
                        self.refund(owner, done.paid);
                        let told = Notice::NotCreated {
                            player: owner,
                            template,
                        };
                        self.notices.push(told);
                    }
                }
                continue;
            };
            let from = deploy_point(position, facing, deploy.creation);
            let to = deploy_point(position, facing, deploy.deployment);
            let heading = heading(from, to).unwrap_or(facing);
            organization.place(from, heading);
            let r = self.add_new_organization(organization);
            self.await_followers(r);
            let out_of = self.buildings[b].id;
            let walking = self.roll_out(r, out_of, to, heading);
            self.buildings[b].walkers.sent(walking);
            self.put_out(b, r, rally);
        }
    }

    /// The 33 spots looked at for room for a lone unit of `shape` by the
    /// building at `b`: its position, then four rings of eight round it
    /// and round a step from it along its facing and that turned 120° and
    /// 240° clockwise, each ring as far out as the building's radius and
    /// the unit's together. Each comes with the way the unit would face
    /// there: the building's at its position, away from it on the rings.
    fn lone_spots(&self, b: usize, shape: Option<data::Shape>) -> Vec<([f32; 2], [f32; 2])> {
        let building = &self.buildings[b];
        let reach = building.radius() + shape.map_or(0.0, bounding_radius);
        let step = self.rules.recruit_search_step;
        self.recruit_spots(building.position, building.facing, reach, step)
    }

    /// The 33 spots looked at for room for a single unit a recruiter at
    /// `at` facing `facing` makes, the rings `reach` out and `step` apart
    /// ([recruiting#clear-spot-rings]): `at`, then four rings of eight
    /// round it and round a step from it along `facing` and that turned
    /// 120° and 240° clockwise. Each comes with the way the unit would
    /// face there: `facing` at `at`, away from it on the rings.
    ///
    /// [recruiting#clear-spot-rings]: ../../../docs/spec/recruiting.toml
    pub(crate) fn recruit_spots(
        &self,
        at: [f32; 2],
        facing: [f32; 2],
        reach: f32,
        step: f32,
    ) -> Vec<([f32; 2], [f32; 2])> {
        let along = bearing(facing);
        let off = |turn: f32| at_angle(at, along - turn.to_radians(), step);
        let centres = [at, off(0.0), off(120.0), off(240.0)];
        let rings = centres
            .into_iter()
            .flat_map(|c| rings_round(c, facing, reach, 1));
        let away = |p: [f32; 2]| (p, heading(at, p).unwrap_or(facing));
        std::iter::once((at, facing))
            .chain(rings.map(away))
            .collect()
    }

    /// Tells the side the organization at `r` is out of the building at
    /// `b`, under the building's HQ, and sends it on to `rally`.
    pub(crate) fn put_out(&mut self, b: usize, r: usize, rally: Option<[f32; 2]>) {
        log::debug!(
            "{} {} put out by {} {}",
            self.organizations[r].template,
            self.organizations[r].id,
            self.buildings[b].template,
            self.buildings[b].id
        );
        self.organizations[r].hq = self.hq_of(b);
        self.pass_down(b, r);
        self.recruited(self.buildings[b].owner, r);
        self.score_raised(r);
        self.notices.push(Notice::PutOut {
            player: self.buildings[b].owner,
            building: b,
            organization: r,
        });
        self.organizations[r].task.rally = rally;
    }

    /// Gives the new organization at `r` its own copy of each property the
    /// building at `b` that recruited it holds and passes down
    /// ([recruiting#pass-down-recruit]).
    ///
    /// [recruiting#pass-down-recruit]: ../../../docs/spec/recruiting.toml
    fn pass_down(&mut self, b: usize, r: usize) {
        for property in self.passes_down(b, &self.rules.passed_to_recruits) {
            self.gain_own(crate::targets::Thing::Organization(r), property);
        }
    }

    /// The properties the building at `b` holds that `table` has passed
    /// down, each with what a thing needs for it to be on it.
    pub(crate) fn passes_down(
        &self,
        b: usize,
        table: &std::collections::HashMap<data::Id, Vec<data::Id>>,
    ) -> Vec<data::Id> {
        if table.is_empty() {
            return Vec::new();
        }
        let recruiter = crate::Target::Building(b);
        let building = &self.buildings[b];
        self.bearing_ids(
            table,
            Vec::as_slice,
            building.owner,
            &building.template,
            self.timed_on(recruiter),
            &self.weighed(recruiter),
            true,
        )
        .into_iter()
        .filter_map(|(p, passes)| passes.map(|_| p.clone()))
        .collect()
    }

    /// Puts `organization` on the map by the building at `centre`, which
    /// has no points its recruits come out by, facing the way it does,
    /// with only its leader there and the rest awaited, returning its
    /// index; none if its leader has nowhere to stand.
    pub(crate) fn come_out(
        &mut self,
        centre: usize,
        mut organization: map::Organization,
    ) -> Option<usize> {
        let b = &self.buildings[centre];
        let (at, facing) = (b.position, b.facing);
        let leader = organization.primary.unwrap_or(0);
        let shape = organization.members.get(leader)?.shape;
        // The centre is what it comes out of, so doesn't stand in its
        // leader's way at the start point.
        let start = std::iter::once(at);
        self.first_clear(start, facing, shape, &self.blocking_but(Some(centre)))?;
        let reach = b.radius() + spread_of(&organization);
        let count = (reach / RING_STEP).ceil().max(1.0) as u32;
        let around = rings_round(at, facing, RING_STEP, count);
        // With nowhere clear round it, it's still made at the start point.
        let stand = (self.first_clear(around, facing, shape, &self.blocking())).unwrap_or(at);
        // The leader stands there, at the company's position.
        organization.place(stand, facing);
        let r = self.add_new_organization(organization);
        self.await_followers(r);
        Some(r)
    }

    /// Has the new organization at `r`, if it resupplies, come out as its
    /// leader alone, the rest to follow, unless it's recruited whole.
    fn await_followers(&mut self, r: usize) {
        let used = self.logistics_of(&self.organizations[r].template);
        if !used.is_some_and(|l| l.supply_used && !l.recruit_full) {
            return;
        }
        let leader = self.organizations[r].primary.unwrap_or(0);
        for (p, &u) in self.organizations[r].units.iter().enumerate() {
            // Only those resupply can bring.
            let rate = self.rules.resupply_rates.get(&self.units[u].template);
            self.units[u].awaited = p != leader && rate.is_some_and(|&r| r > 0.0);
        }
    }

    /// Orders organizations just put out on to the rally point of what put
    /// them out: a regiment at once, and a unit on its own, which takes no
    /// orders till then, once it's walked out.
    pub(crate) fn rally(&mut self) {
        for r in 0..self.organizations.len() {
            let Some(at) = self.organizations[r].task.rally else {
                continue;
            };
            if self.destroyed(r) {
                self.organizations[r].task.rally = None;
            } else if !(self.lone(r) && self.underway(r)) {
                // The building sends it, so one no player commands goes too.
                if self.orderable(r) {
                    self.order_move(r, at, None);
                }
            }
        }
    }

    /// Sends an organization just put out straight to `to`, through
    /// `out_of`, the thing id of what put it out, each member to its place
    /// in the formation there; how many walk out.
    fn roll_out(
        &mut self,
        organization: usize,
        out_of: u32,
        to: [f32; 2],
        facing: [f32; 2],
    ) -> usize {
        let r = &mut self.organizations[organization];
        (r.position, r.banner) = (to, crate::Banner::at(to));
        r.facing = facing;
        let offsets: Vec<[f32; 2]> = (0..r.offsets().len()).map(|p| r.offset_of(p)).collect();
        let mut walking = 0;
        for (&u, &offset) in r.units.iter().zip(&offsets) {
            let unit = &mut self.units[u];
            if unit.awaited {
                continue;
            }
            // Walking out to its place, it has to get right there.
            unit.take(vec![map::from_local(to, facing, offset)], true);
            unit.end_facing = facing;
            (unit.walking_out, unit.walked_out_of) = (true, Some(out_of));
            unit.stepped_from = Some((unit.position, unit.facing));
            walking += 1;
        }
        walking
    }
}

/// How far an organization's members stand from its position, at most,
/// in its starting formation.
fn spread_of(organization: &map::Organization) -> f32 {
    let offsets = (organization.formations.get(organization.formation))
        .map_or(&[][..], |f| f.offsets.as_slice());
    (offsets.iter())
        .map(|&o| distance(o, [0.0, 0.0]))
        .fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {

    use crate::testing::*;

    use data::{Id, Requires};

    use crate::{Command, Notice, Refused, State, World};

    #[test]
    fn commissions_come_out_of_their_building_in_turn() {
        let mut w = headquarters();
        w.rules.recruit_times.insert(Id::from("truck"), 10.0);
        assert_eq!(
            w.commission(2, 0, &Id::from("truck"), None),
            Err(Refused::NotYours)
        );
        w.apply(1, commission(0, "truck")).unwrap();
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 9.0);
        assert!(w.organizations.is_empty());
        run(&mut w, 1.0);
        assert_eq!(w.organizations.len(), 1);
        assert_eq!(w.buildings[0].queue.len(), 1);
        let put_out = Notice::PutOut {
            player: 1,
            building: 0,
            organization: 0,
        };
        assert_eq!(w.notices.iter().filter(|&n| *n == put_out).count(), 1);
        let r = &w.organizations[0];
        assert_eq!(r.owner, 1);
        // New ids, the lone truck's its organization's too.
        assert_eq!((r.id, w.units[0].id), (6, 6));
        // It drives out to the HQ's left, which facing -y is +x.
        assert!(near(w.units[0].position, [20.0, 20.0]));
        run(&mut w, 3.0);
        assert!(near(w.units[0].position, [26.0, 20.0]));
        // The first is out, so calling it off is refused; the second isn't.
        let cancel = |commission| Command::CancelCommission {
            building: 0,
            commission,
        };
        assert_eq!(w.apply(1, cancel(0)), Err(Refused::Unable));
        w.apply(1, cancel(1)).unwrap();
        run(&mut w, 10.0);
        assert_eq!(w.organizations.len(), 1);
    }

    /// The economy's HQ with no points its recruits come out by, earning
    /// nothing, and recruiting a free-standing truck for 250 and a squad
    /// of two of them.
    fn no_way_out() -> World {
        let mut w = economy();
        w.buildings[0].deploy = None;
        w.rules.economies.remove(&Id::from("house"));
        let truck = w.rules.economies.get_mut(&Id::from("truck")).unwrap();
        truck.upkeep = Default::default();
        let mut squad = crate::testing::truck();
        squad.template = "squad".into();
        squad.members.push(squad.members[0].clone());
        squad.formations[0].offsets = vec![[0.0, 0.0], [2.0, 0.0]];
        squad.unpacks = None;
        recruits(&mut w, "house", squad, 1.0);
        w
    }

    /// Hems the HQ in with a rock wider than any search round it.
    fn hem_in(w: &mut World) {
        w.scenery.push(map::Obstacle {
            position: [20.0, 20.0],
            facing: [0.0, -1.0],
            shape: data::Shape::Circle { radius: 12.0 },
            soft: data::Shape::Circle { radius: 12.0 },
        });
    }

    #[test]
    fn a_regiment_with_no_way_out_is_put_round_its_building() {
        let mut w = no_way_out();
        w.apply(1, commission(0, "squad")).unwrap();
        run(&mut w, 1.0);
        assert_eq!(w.organizations.len(), 1);
        let put_out = Notice::PutOut {
            player: 1,
            building: 0,
            organization: 0,
        };
        assert!(w.notices.contains(&put_out));
        // Clear of the HQ's 6 by 6, facing the way it does.
        let leader = &w.units[w.organizations[0].units[0]];
        assert!(crate::distance(leader.position, [20.0, 20.0]) >= 3.0);
        assert_eq!(w.organizations[0].facing, w.buildings[0].facing);
        // Paid for, less the little it's earned since.
        assert!(w.stockpile(1) < 1.0);
    }

    #[test]
    fn a_regiment_with_nowhere_to_stand_is_refunded() {
        let mut w = no_way_out();
        hem_in(&mut w);
        w.apply(1, commission(0, "squad")).unwrap();
        run(&mut w, 1.0);
        assert!(w.organizations.is_empty() && w.buildings[0].queue.is_empty());
        assert_eq!(w.stockpile(1), 500.0);
        assert!(w.notices.contains(&Notice::NotCreated {
            player: 1,
            template: Id::from("squad"),
        }));
    }

    #[test]
    fn a_lone_unit_isnt_kept_off_the_water_round_its_building() {
        let mut w = no_way_out();
        w.pathing = map::Pathing::uniform(40, map::Domain::Naval);
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 1.0);
        assert!(w.organizations.is_empty());
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn a_lone_unit_with_no_way_out_is_made_only_where_theres_no_room() {
        let mut w = no_way_out();
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 1.0);
        // Room round the HQ: nothing's made, and nothing said.
        assert!(w.organizations.is_empty() && w.buildings[0].queue.is_empty());
        assert_eq!(w.stockpile(1), 500.0);
        assert!(
            !w.notices
                .iter()
                .any(|n| matches!(n, Notice::NotCreated { .. }))
        );
        // Hemmed in, it's made on the HQ, facing the way it does.
        hem_in(&mut w);
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 1.0);
        assert_eq!(w.organizations.len(), 1);
        assert!(near(w.units[0].position, [20.0, 20.0]));
        assert_eq!(w.organizations[0].facing, w.buildings[0].facing);
    }

    #[test]
    fn commissions_need_their_owners_required_buildings() {
        let mut w = headquarters();
        let ids = |ids: &[&str]| ids.iter().map(|&id| Id::from(id)).collect();
        w.rules.requires.insert(
            Id::from("TRUCK"),
            Requires {
                structures: vec![ids(&["pool", "old_pool"]), ids(&["depot"])],
                ..Requires::default()
            },
        );
        let commission = || commission(0, "truck");
        let lacks = |w: &World| -> Vec<String> {
            w.lacks(1, 0, &truck())
                .structures
                .iter()
                .map(|id| id.to_string())
                .collect()
        };
        assert_eq!(lacks(&w), ["pool", "depot"]);
        assert_eq!(w.check(1, &commission()), Err(Refused::Lacking));
        assert_eq!(w.apply(1, commission()), Err(Refused::Lacking));
        // An enemy's doesn't count; one under a name it once had does.
        let theirs = building_of("pool", 6, 2, [5.0, 5.0]);
        let ours = building_of("Old_Pool", 7, 1, [35.0, 5.0]);
        w.add_buildings(&[theirs, ours]);
        assert_eq!(lacks(&w), ["depot"]);
        w.add_buildings(&[building_of("depot", 8, 1, [65.0, 5.0])]);
        assert!(lacks(&w).is_empty());
        w.apply(1, commission()).unwrap();
        // Losing it stops further commissions.
        w.buildings[2].state = State::Destroyed(0.0);
        assert_eq!(w.apply(1, commission()), Err(Refused::Lacking));
    }

    #[test]
    fn technologies_grey_or_hide_what_needs_them() {
        let mut w = headquarters();
        w.buildings[0].template = "hq".into();
        let needs = |properties: &[&str], hide: bool| Requires {
            properties: properties.iter().map(|&p| Id::from(p)).collect(),
            hide,
            ..Requires::default()
        };
        // A second member, which decides where the two differ.
        let mut organization = truck();
        let mut rifleman = organization.members[0].clone();
        rifleman.template = "rifleman".into();
        organization.members.push(rifleman);
        recruits(&mut w, "hq", organization.clone(), 1.0);
        let commission = || commission(0, "truck");
        w.rules
            .requires
            .insert(Id::from("truck"), needs(&["tech_heavy"], false));
        w.rules
            .requires
            .insert(Id::from("rifleman"), needs(&["boat"], true));
        let lacking = w.lacks(1, 0, &organization);
        assert_eq!(
            lacking.properties,
            [Id::from("tech_heavy"), Id::from("boat")]
        );
        assert!(lacking.hidden);
        assert_eq!(w.apply(1, commission()), Err(Refused::Lacking));
        // What the recruiter carries itself counts only for it.
        w.rules.kinds.insert(Id::from("hq"), kind(&["boat"]));
        let lacking = w.lacks(1, 0, &organization);
        assert_eq!(lacking.properties, [Id::from("tech_heavy")]);
        assert!(!lacking.hidden);
        // A technology counts once the side holds it, and only for that side.
        w.grant(2, Id::from("tech_heavy"));
        assert!(!w.lacks(1, 0, &organization).is_empty());
        w.grant(1, Id::from("tech_heavy"));
        assert!(w.lacks(1, 0, &organization).is_empty());
        w.apply(1, commission()).unwrap();
    }

    #[test]
    fn commissions_put_out_onto_a_neighbours_ground_can_leave_it() {
        // A depot beside the HQ covers where it puts out what it makes,
        // and a house stands in the way out.
        let depot = building(6, 1, [28.0, 20.0]);
        let house = building(7, 1, [26.0, 12.0]);
        let mut w = with_buildings(headquarters(), &[depot, house]);
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 4.0);
        assert!(near(w.units[0].position, [26.0, 20.0]));
        w.units[0].shape = Some(data::Shape::Circle { radius: 0.5 });
        move_to(&mut w, 1, 0, [26.0, 4.0]);
        for _ in 0..300 {
            w.tick();
            assert!(w.buildings[2].distance(w.units[0].position) > 0.0);
        }
        assert!(near(w.units[0].position, [26.0, 4.0]));
    }

    #[test]
    fn one_no_player_commands_moves_on_to_the_rally_point_too() {
        // `recruiting#recruit-to-rally-point`
        let mut w = headquarters();
        w.rules.uncommanded.insert(data::Id::from("truck"));
        let at = Some([26.0, 30.0]);
        w.apply(1, Command::Rally { building: 0, at }).unwrap();
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 10.0);
        assert!(!w.commands(1, 0));
        assert!(near(w.units[0].position, [26.0, 30.0]));
        assert!(w.organizations[0].task.rally.is_none());
    }

    #[test]
    fn commissions_move_on_to_the_rally_point() {
        let mut w = headquarters();
        assert_eq!(
            w.set_rally(2, 0, Some([26.0, 30.0])),
            Err(Refused::NotYours)
        );
        w.apply(
            1,
            Command::Rally {
                building: 0,
                at: Some([26.0, 30.0]),
            },
        )
        .unwrap();
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 1.0);
        // Out to its deployment point first, then on to the rally point.
        assert_eq!(w.destination(0), [26.0, 20.0]);
        run(&mut w, 3.0);
        assert_eq!(w.destination(0), [26.0, 30.0]);
        run(&mut w, 5.0);
        assert!(near(w.units[0].position, [26.0, 30.0]));
        assert!(w.organizations[0].task.rally.is_none());
        // An order on the way calls it off.
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 2.0);
        // Not while it walks out, though (`selection#uncommanded-things`).
        let stop = Command::Stop { organization: 1 };
        assert!(w.units[1].walking_out);
        assert_eq!(w.check(1, &stop), Err(Refused::NotYours));
        run_until(&mut w, 5.0, |w| w.destination(1) == [26.0, 30.0]);
        w.apply(1, stop).unwrap();
        run(&mut w, 8.0);
        assert!(w.units[1].position[1] < 25.0);
        // Without one, they stay where they come out.
        w.apply(
            1,
            Command::Rally {
                building: 0,
                at: None,
            },
        )
        .unwrap();
        w.apply(1, commission(0, "truck")).unwrap();
        run(&mut w, 10.0);
        assert!(near(w.units[2].position, [26.0, 20.0]));
        let mut house = siege(&[building(9, 1, [10.0, 30.0])]);
        assert_eq!(
            house.set_rally(1, 0, Some([0.0, 0.0])),
            Err(Refused::Unable)
        );
    }

    /// A company just put out by an HQ whose rally point is `at`, its three
    /// soldiers in a row across its front, the first leading, a second into
    /// their walk out.
    fn company_walking_out(at: Option<[f32; 2]>) -> World {
        let mut w = headquarters();
        let mut squad = raised_company(&mut w, 1);
        squad.primary = Some(0);
        squad.control_range = Some(18.0);
        squad.formations[0].offsets = vec![[0.0, 0.0], [-2.0, 0.0], [2.0, 0.0]];
        recruits(&mut w, "house", squad, 1.0);
        w.apply(1, Command::Rally { building: 0, at }).unwrap();
        w.apply(1, commission(0, "company")).unwrap();
        run_until(&mut w, 5.0, |w| !w.organizations.is_empty());
        run(&mut w, 1.0);
        assert_eq!(w.leader_unit(0), Some(0));
        w
    }

    /// Plays on till the company's leader ends his walk out, which has to be
    /// at the deployment point, and then till it's at `to`.
    fn leader_walks_out_then_goes_to(w: &mut World, to: [f32; 2]) {
        run_until(w, 10.0, |w| w.units[0].walked_out_of.is_none());
        assert!(near(w.units[0].position, [26.0, 20.0]));
        assert_eq!(w.organizations[0].route.first(), Some(&to));
        run(w, 1.5);
        assert!(w.units[0].moving());
        assert_eq!(w.units[0].course.goal, Some(to));
        run(w, 30.0);
        assert!(near(w.units[0].position, to), "{:?}", w.units[0].position);
    }

    #[test]
    fn a_regiment_is_ordered_to_the_rally_point_as_its_leader_walks_out() {
        // `recruiting#walk-out`, `recruiting#recruit-to-rally-point`
        let to = [26.0, 34.0];
        let mut w = company_walking_out(Some(to));
        assert!(w.organizations[0].task.rally.is_none());
        assert_eq!(w.organizations[0].route, [to]);
        // The others left their walks for copies of the route.
        assert!(w.units[0].walking_out);
        assert!(!w.units[1].walking_out && !w.units[2].walking_out);
        assert!(w.units[1].moving() && w.units[2].moving());
        leader_walks_out_then_goes_to(&mut w, to);
    }

    #[test]
    fn a_move_ordered_as_its_leader_walks_out_waits_for_him() {
        // `recruiting#walk-out`
        let to = [6.0, 34.0];
        let mut w = company_walking_out(None);
        assert!(w.units.iter().all(|u| u.walking_out));
        move_to(&mut w, 1, 0, to);
        run(&mut w, 0.5);
        assert!(w.units[0].walking_out && !w.units[1].walking_out);
        leader_walks_out_then_goes_to(&mut w, to);
    }

    #[test]
    fn a_leader_taking_up_his_route_after_walking_out_doesnt_use_up_a_try() {
        // `recruiting#walk-out`, `movement#regiment-arrival`
        let to = [26.0, 34.0];
        let mut w = company_walking_out(Some(to));
        // Planned again on the way, as for a change of formation, and with
        // the time before it may give up gone.
        w.organizations[0].hand_out = true;
        w.rules.move_fail_seconds = 1.0;
        run_until(&mut w, 10.0, |w| w.organizations[0].tries == 2);
        assert!(w.units[0].walking_out);
        run_until(&mut w, 10.0, |w| !w.units[0].walking_out);
        run_until(&mut w, 2.5, |w| w.units[0].course.goal == Some(to));
        assert_eq!(w.organizations[0].tries, 2);
    }

    #[test]
    fn a_leader_stopped_on_his_walk_out_is_handed_the_next_move_at_once() {
        // `recruiting#walk-out`
        let to = [26.0, 34.0];
        let mut w = company_walking_out(None);
        w.units[0].halt();
        move_to(&mut w, 1, 0, to);
        run(&mut w, 0.25);
        assert_eq!(w.units[0].course.goal, Some(to));
    }

    #[test]
    fn out_of_formation_members_with_the_regiment_finish_walking_out_too() {
        // `recruiting#walk-out`
        let to = [26.0, 34.0];
        let mut w = company_walking_out(None);
        w.organizations[0].formations[0].organized = false;
        // The last is out of the regiment's control zone.
        w.units[2].position = [50.0, 20.0];
        move_to(&mut w, 1, 0, to);
        run(&mut w, 0.5);
        assert!(w.units[0].walking_out && w.units[1].walking_out);
        assert!(!w.units[2].walking_out);
        run_until(&mut w, 10.0, |w| !w.units[1].walking_out);
        run_until(&mut w, 5.0, |w| !w.units[1].course.sources.is_empty());
        run(&mut w, 30.0);
        assert!(w.units[..2].iter().all(|u| u.position[1] > 30.0));
    }

    #[test]
    fn a_leader_saved_walking_out_ahead_of_a_move_finishes_his_walk_once_loaded() {
        // `saved-games#load-walking-out`, `recruiting#walk-out`
        let to = [26.0, 34.0];
        let mut w = company_walking_out(Some(to));
        let mut saved: std::collections::HashMap<u32, map::Underway> =
            (0..3).map(|u| (w.units[u].id, w.unit_midway(u))).collect();
        saved.insert(w.organizations[0].id, w.midway(0));
        for unit in &mut w.units {
            unit.halt();
            (unit.walking_out, unit.walked_out_of) = (false, None);
        }
        w.resume_underway(&saved);
        assert!(w.units[0].walked_out_of.is_some() && w.units[1].walked_out_of.is_none());
        assert_eq!(w.units[0].course.goal, Some([26.0, 20.0]));
        leader_walks_out_then_goes_to(&mut w, to);
    }
}
