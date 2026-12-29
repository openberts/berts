//! The militia who live in a building coming out to see off its enemies:
//! "Militia" in `docs/spec/settlements.toml`. How any company comes out and
//! goes back is in [`denizens`](crate::denizens), and how the building
//! notices enemies with the airfields', in `airfields`.

use std::collections::BTreeSet;

use tgdata::DenizenCompany;

use crate::combat::besiege;
use crate::denizens::{Housed, Way};
use crate::{Guard, Notice, Order, Piece, Step, Target, World, distance};

impl World {
    fn companies_of(&self, b: usize) -> &[DenizenCompany] {
        (self.rules.airfields.get(&self.buildings[b].template)).map_or(&[], |a| &a.companies)
    }

    /// Whether the building at `b` keeps militia.
    pub(crate) fn has_militia(&self, b: usize) -> bool {
        (self.companies_of(b).iter()).any(|c| c.offensive || c.defensive)
    }

    /// Whether the player may choose if the building at `b`'s defensive
    /// militia come out through whole walls
    /// ([commands#militia-switch]).
    ///
    /// [commands#militia-switch]: ../../../docs/spec/commands.toml
    pub fn offers_sally(&self, b: usize) -> bool {
        self.settlement_of(b).is_some() && self.companies_of(b).iter().any(|c| c.defensive)
    }

    /// Whether `player` may set how the building at `b`'s militia come out.
    pub(crate) fn may_sally(&self, player: u32, b: usize) -> Result<(), crate::Refused> {
        let building = (self.buildings.get(b)).filter(|b| b.standing() && b.owner == player);
        match building {
            Some(building) if !building.constructing && self.offers_sally(b) => Ok(()),
            _ => Err(crate::Refused::Unable),
        }
    }

    /// What's bombarded the settlement at `s`, centred on the building at
    /// `b`, or any of those who live in it, as lately as it's remembered.
    pub(crate) fn bombarding(&self, s: usize, b: usize) -> Vec<Piece> {
        let town: Vec<u32> = self.settlements[s].town().collect();
        let standing = (self.buildings.iter().enumerate())
            .filter(|(i, o)| *i == b || town.contains(&o.id))
            .flat_map(|(_, o)| &o.bombarded);
        let out = (0..self.organizations.len())
            .filter(|&r| !self.destroyed(r) && self.home_of(r) == Some(b))
            .flat_map(|r| &self.organizations[r].bombarded);
        let mut by: Vec<Piece> = Vec::new();
        for bombarder in standing.chain(out).filter(|o| o.remembered(self.time)) {
            if !by.contains(&bombarder.by) && !self.left(bombarder.by) {
                by.push(bombarder.by);
            }
        }
        by
    }

    /// The combat value of all who live in the building at `b`, in or out,
    /// each by its share of health.
    pub(crate) fn garrison_value(&self, b: usize) -> f32 {
        (self.buildings[b].airbase.hangar.iter())
            .map(|berth| match berth.outside {
                Some(u) if !self.units[u].alive() => 0.0,
                Some(u) => {
                    let share = self.health_share(Target::Unit(u)).unwrap_or(1.0);
                    self.unit_value(u) * share
                }
                None => self.template_value(&berth.template) * berth.health,
            })
            .sum()
    }

    /// Whether the building at `b` has no wall between it and its enemies:
    /// its settlement's has a piece missing or unfinished, or it's in none.
    fn walls_open(&self, b: usize) -> bool {
        let Some(s) = self.settlement_of(b) else {
            return true;
        };
        let places = self.settlements[s].walls.len();
        places == 0
            || (0..places).any(|p| {
                (self.wall_there(s, p)).is_none_or(|i| {
                    let piece = &self.buildings[i];
                    piece.gone() || piece.constructing
                })
            })
    }

    /// Whether the building at `b` lets those who defend it out to its
    /// enemies: its walls are open, or it's been told to sally forth.
    pub(crate) fn lets_out_defenders(&self, b: usize) -> bool {
        self.buildings[b].airbase.sallies || self.walls_open(b)
    }

    /// Whether the building at `b` wants `company` out to fight
    /// ([settlements#militia-offensive-defensive]).
    ///
    /// [settlements#militia-offensive-defensive]: ../../../docs/spec/settlements.toml
    pub(crate) fn militia_wanted(&self, b: usize, company: &DenizenCompany) -> bool {
        !self.buildings[b].airbase.intruders.is_empty()
            && (company.offensive || company.defensive && self.lets_out_defenders(b))
    }

    /// Whether the building at `b` is hard enough pressed to send `company`
    /// out short of members ([settlements#company-make-up]).
    ///
    /// [settlements#company-make-up]: ../../../docs/spec/settlements.toml
    pub(crate) fn may_come_out_short(&self, b: usize, company: &DenizenCompany) -> bool {
        self.buildings[b].besieged.is_some() && (company.offensive || company.defensive)
    }

    /// The enemy the building at `b` has noticed nearest it.
    pub(crate) fn nearest_intruder_of(&self, b: usize) -> Option<Piece> {
        let building = &self.buildings[b];
        let far = |&e: &Piece| distance(building.position, self.middle(e));
        (building.airbase.intruders.iter().copied())
            .filter(|&e| self.piece_stands(e))
            .min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// Which of the companies of the building at `b` the one at `r` came
    /// out as, if it's militia.
    fn militia_of(&self, r: usize, b: usize) -> Option<&DenizenCompany> {
        let template = &self.organizations[r].template;
        (self.companies_of(b).iter())
            .find(|c| c.template == *template)
            .filter(|c| !c.works)
    }

    /// Whether the company at `r`, out of the building at `b`, is its
    /// militia rather than its workers.
    pub(crate) fn fights_for(&self, r: usize, b: usize) -> bool {
        self.militia_of(r, b).is_some()
    }

    /// Has the militia at `r` guard the building at `b` they came out of
    /// while they're wanted, and go home once they aren't. On their way in,
    /// only defensive ones turn round ([settlements#militia-go-home]).
    ///
    /// [settlements#militia-go-home]: ../../../docs/spec/settlements.toml
    pub(crate) fn keep_militia(&mut self, r: usize, b: usize, housed: Housed) {
        let Some(company) = self.militia_of(r, b) else {
            return;
        };
        let wanted = self.militia_wanted(b, company);
        let turns = !company.offensive && self.on_beat(b);
        match housed.way {
            Way::Out if !wanted => self.send_home(r, b),
            Way::Out if self.organizations[r].task.guard.is_none() => self.defend_home(r, b),
            Way::Home | Way::In if wanted && turns => {
                for u in self.organizations[r].units.clone() {
                    self.units[u].astray = None;
                }
                self.set_way(r, Way::Out);
                self.defend_home(r, b);
            }
            _ => {}
        }
    }

    /// Has the militia at `r` guard the building at `b` from where they
    /// are.
    fn defend_home(&mut self, r: usize, b: usize) {
        let organization = &mut self.organizations[r];
        let (at, facing) = (organization.position, organization.facing);
        organization.take_order(Order::Move);
        organization.task.guard = Some(Guard {
            of: Some(Piece::Building(b)),
            post: at,
            facing: Some(facing),
            from: self.buildings[b].position,
            step: Step::Unsent,
            unreachable: None,
        });
    }

    /// Tells the owner of the building at `b` that its militia have come
    /// out, unless it's just been told ([settlements#militia-dispatched]).
    ///
    /// [settlements#militia-dispatched]: ../../../docs/spec/settlements.toml
    pub(crate) fn tell_dispatched(&mut self, b: usize) {
        let (now, every) = (self.time, self.rules.dispatched_seconds);
        let building = &mut self.buildings[b];
        if (building.airbase.dispatched).is_some_and(|told| now - told < every) {
            return;
        }
        building.airbase.dispatched = Some(now);
        self.notices.push(Notice::MilitiaDispatched {
            player: building.owner,
            building: b,
        });
    }

    /// The centre the building at `b` belongs to, itself for one that's in
    /// no settlement.
    fn centre_or_self(&self, b: usize) -> usize {
        let id = self.buildings[b].id;
        (self.settlements.iter())
            .position(|s| s.town().any(|t| t == id))
            .and_then(|s| self.centre_of(s))
            .unwrap_or(b)
    }

    /// Has the settlement of the building at `b`, just hurt by an enemy,
    /// come under siege `until` then ([buildings#settlement-siege-conditions]),
    /// and notice `from`, what did it ([settlements#militia-guard-range]).
    ///
    /// [buildings#settlement-siege-conditions]: ../../../docs/spec/buildings.toml
    /// [settlements#militia-guard-range]: ../../../docs/spec/settlements.toml
    pub(crate) fn attacked(&mut self, b: usize, from: Option<Target>, until: f32) {
        let centre = self.centre_or_self(b);
        if centre != b {
            besiege(&mut self.buildings[centre].besieged, until);
        }
        let Some(from) = from.filter(|_| self.has_militia(centre)) else {
            return;
        };
        let owner = self.buildings[centre].owner;
        let seen = match from {
            Target::Unit(u) => self.sees_unit(owner, u),
            Target::Building(o) => self.sees_building(owner, o),
        };
        let piece = self.piece(from);
        let known = self.buildings[centre].airbase.intruders.contains(&piece);
        if seen && !known && self.still_intruding(Target::Building(centre), piece) {
            self.buildings[centre].airbase.intruders.push(piece);
        }
    }

    /// Whether an enemy the building at `b` has noticed is inside its open
    /// walls, which puts it under siege unharmed
    /// ([buildings#settlement-siege-conditions]).
    ///
    /// [buildings#settlement-siege-conditions]: ../../../docs/spec/buildings.toml
    pub(crate) fn open_to_intruders(&self, b: usize) -> bool {
        let intruders = &self.buildings[b].airbase.intruders;
        let Some(s) = self.settlement_of(b).filter(|_| !intruders.is_empty()) else {
            return false;
        };
        if !self.walls_open(b) {
            return false;
        }
        let settlement = &self.settlements[s];
        let bare = (0..settlement.walls.len()).all(|p| self.wall_there(s, p).is_none());
        let Some(walls) = (self.rules.zones.walls.get(&settlement.template)).filter(|_| !bare)
        else {
            return true;
        };
        let at = self.buildings[b].position;
        (intruders.iter())
            .flat_map(|&e| self.targets_of(e))
            .any(|t| walls.enclose(at, self.position(t)))
    }

    /// Has each settlement's structures be under siege exactly when its
    /// centre is ([buildings#settlement-siege-conditions]), and tells its
    /// owner as that begins ([buildings#no-siege-message]).
    ///
    /// [buildings#settlement-siege-conditions]: ../../../docs/spec/buildings.toml
    /// [buildings#no-siege-message]: ../../../docs/spec/buildings.toml
    pub(crate) fn share_sieges(&mut self) {
        let mut sieges = BTreeSet::new();
        for s in 0..self.settlements.len() {
            let Some(centre) = self.centre_of(s) else {
                continue;
            };
            let besieged = self.buildings[centre].besieged;
            if besieged.is_some() {
                let id = self.settlements[s].id;
                sieges.insert(id);
                if (self.sieges.as_ref()).is_some_and(|known| !known.contains(&id)) {
                    self.notices.push(Notice::Besieged {
                        player: self.buildings[centre].owner,
                        building: centre,
                    });
                }
            }
            let structures = &self.settlements[s].structures;
            for building in &mut self.buildings {
                if structures.contains(&building.id) {
                    building.besieged = besieged;
                }
            }
        }
        self.sieges = Some(sieges);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::denizens::tests::{HALL, MILL, town};
    use crate::testing::*;
    use crate::{Command, Notice, Piece, World, distance};

    /// The town's hall with two guards and four pikes, who come out as
    /// pairs: the guards whatever its walls, the pikes once they're open.
    /// It notices enemies within 20 of it, at 40,40.
    pub(crate) fn garrison(walls: usize) -> World {
        let mut w = town();
        w.settlements[0].walls = vec![None; walls];
        w.rules.economy.stockpile_max = 0.0;
        let workers = w.rules.blueprints[&"workers".into()].clone();
        let mut pair = w.rules.raisable[&"worker".into()].clone();
        let member = &mut pair.members[0];
        let fighter = member.fighter.as_mut().unwrap();
        fighter.repairs.clear();
        fighter.weapons = vec![rifle(4.0, 10.0)];
        for unit in ["guard", "pike"] {
            let mut lone = pair.clone();
            lone.members[0].template = unit.into();
            w.rules.raisable.insert(unit.into(), lone.clone());
            let company = format!("{unit}s");
            let mut layout = workers.layout().clone();
            layout.formations[0].aggressive = true;
            let mut raised = organization(1, &company, 0, lone.members[0].clone());
            raised.members.push(lone.members[0].clone());
            raised.formations[0].offsets = vec![[-1.0, 0.0], [1.0, 0.0]];
            raised.formations[0].aggressive = true;
            (raised.operational_range, raised.control_range) = (Some(20.0), Some(8.0));
            let units = vec![Some(unit.into())];
            let blueprint = tgmap::Blueprint::new(layout, units, raised);
            w.rules.blueprints.insert(company.into(), blueprint);
            w.rules.kinds.insert(
                unit.into(),
                tgdata::Kind {
                    properties: vec!["front".into()],
                    flags: Vec::new(),
                    soft: tgdata::Shape::Circle { radius: 0.5 },
                },
            );
            w.rules.resupply_rates.insert(unit.into(), 0.1);
        }
        let hall = w.rules.airfields.get_mut(&"hall".into()).unwrap();
        let comes = |template: &str, offensive| tgdata::DenizenCompany {
            template: template.into(),
            works: false,
            offensive,
            defensive: !offensive,
        };
        hall.companies = vec![comes("guards", true), comes("pikes", false)];
        hall.stock = ["guard", "guard", "pike", "pike", "pike", "pike"]
            .map(Into::into)
            .to_vec();
        (hall.guard_range, hall.guard_operational_range) = (20.0, 22.0);
        let berths = w.buildings[HALL].airbase.hangar.iter_mut();
        for (berth, unit) in berths.zip(&hall.stock) {
            berth.template = unit.clone();
        }
        w
    }

    /// An enemy of the hall's, standing `off` to its south, that never
    /// fires.
    pub(crate) fn enemy(w: &mut World, off: f32) -> usize {
        let mut foe = member(90, [40.0, 40.0 + off], 0.0);
        foe.fighter = Some(soldier(Vec::new()));
        let mut foe = organization(91, "squad", 2, foe);
        foe.formations[0].aggressive = false;
        w.add_new_organization(foe)
    }

    fn out(w: &World, template: &str) -> Vec<usize> {
        (0..w.organizations.len())
            .filter(|&r| !w.destroyed(r) && w.organizations[r].template == *template)
            .collect()
    }

    fn whole_wall(w: &mut World) {
        for place in 0..w.settlements[0].walls.len() {
            let b = w.start_wall(0, HALL, place).unwrap();
            (w.buildings[b].constructing, w.buildings[b].health) = (false, 100.0);
        }
    }

    fn dispatched(w: &World) -> usize {
        let told = |n: &&Notice| matches!(n, Notice::MilitiaDispatched { .. });
        w.notices.iter().filter(told).count()
    }

    #[test]
    fn an_enemy_in_range_brings_out_all_the_militia_one_company_a_second() {
        // `settlements#militia-offensive-defensive`,
        // `settlements#militia-dispatched`
        let mut w = garrison(0);
        enemy(&mut w, 26.0);
        run(&mut w, 4.0);
        assert!(w.buildings[HALL].airbase.intruders.is_empty());
        let mut w = garrison(0);
        let foe = enemy(&mut w, 16.0);
        run_until(&mut w, 2.0, |w| !out(w, "guards").is_empty());
        assert_eq!(out(&w, "pikes").len(), 0);
        run_until(&mut w, 2.5, |w| out(w, "pikes").len() == 2);
        assert_eq!(dispatched(&w), 1);
        let r = out(&w, "guards")[0];
        assert!(w.organizations[r].uncommanded && w.home_of(r) == Some(HALL));
        let guard = w.organizations[r].task.guard.unwrap();
        assert_eq!(guard.of, Some(Piece::Building(HALL)));
        run_until(&mut w, 60.0, |w| w.destroyed(foe));
    }

    #[test]
    fn militia_go_home_once_no_enemy_is_left_and_come_out_again() {
        // `settlements#militia-go-home`, `settlements#militia-come-out-again`
        let mut w = garrison(0);
        let foe = enemy(&mut w, 16.0);
        run_until(&mut w, 60.0, |w| w.destroyed(foe));
        run_until(&mut w, 60.0, |w| {
            out(w, "guards").is_empty() && out(w, "pikes").is_empty()
        });
        assert!(w.buildings[HALL].airbase.hangar.iter().all(|p| p.home()));
        enemy(&mut w, 16.0);
        run_until(&mut w, 20.0, |w| out(w, "guards").len() == 1);
    }

    #[test]
    fn whole_walls_keep_defensive_militia_in_until_theyre_told_to_sally() {
        // `settlements#militia-switch-effect`
        let mut w = garrison(4);
        whole_wall(&mut w);
        let foe = enemy(&mut w, 19.0);
        w.units[w.organizations[foe].units[0]].health = 1e9;
        run_until(&mut w, 3.0, |w| !out(w, "guards").is_empty());
        run(&mut w, 3.0);
        assert!(out(&w, "pikes").is_empty());
        let sally = |on| Command::Sally { building: HALL, on };
        assert!(w.apply(2, sally(true)).is_err());
        assert!(
            w.apply(
                1,
                Command::Sally {
                    building: MILL,
                    on: true
                }
            )
            .is_err()
        );
        w.apply(1, sally(true)).unwrap();
        run_until(&mut w, 4.0, |w| out(w, "pikes").len() == 2);
        // Told to stay in again, they go home though there's an enemy left.
        w.apply(1, sally(false)).unwrap();
        run(&mut w, 1.5);
        let pikes = out(&w, "pikes");
        let calm = |&r: &usize| w.organizations[r].engaged.is_empty();
        assert!((pikes.iter().filter(|r| calm(r))).all(|&r| w.going_home(r)));
        assert!(!w.going_home(out(&w, "guards")[0]));
    }

    #[test]
    fn a_missing_piece_lets_the_defensive_militia_out() {
        let mut w = garrison(4);
        whole_wall(&mut w);
        let piece = w.wall_there(0, 3).unwrap();
        w.fall(piece, None);
        enemy(&mut w, 19.0);
        run_until(&mut w, 4.0, |w| !out(w, "pikes").is_empty());
    }

    #[test]
    fn militia_come_out_short_only_under_siege() {
        // `settlements#company-make-up`
        let short = |besieged: bool| {
            let mut w = garrison(4);
            whole_wall(&mut w);
            w.buildings[HALL].airbase.hangar[0].health = 0.0;
            w.rules.resupply_rates.clear();
            if besieged {
                w.buildings[HALL].besieged = Some(f32::INFINITY);
            }
            enemy(&mut w, 19.0);
            run(&mut w, 3.0);
            let guards = out(&w, "guards");
            guards.first().map(|&r| w.survivors(r).count())
        };
        assert_eq!(short(false), None);
        assert_eq!(short(true), Some(1));
    }

    #[test]
    fn whoever_hits_a_settlement_is_noticed_and_puts_all_of_it_under_siege() {
        // `buildings#settlement-siege-conditions`,
        // `settlements#militia-guard-range`
        let mut w = garrison(4);
        whole_wall(&mut w);
        let foe = enemy(&mut w, 21.5);
        run(&mut w, 1.5);
        assert!(w.buildings[HALL].airbase.intruders.is_empty());
        let by = crate::Target::Unit(w.organizations[foe].units[0]);
        let until = w.time + 7.0;
        w.attacked(MILL, Some(by), until);
        assert_eq!(
            w.buildings[HALL].airbase.intruders,
            [Piece::Organization(foe)]
        );
        run(&mut w, 0.2);
        let besieged = |w: &World| [HALL, MILL].map(|b| w.buildings[b].besieged.is_some());
        assert_eq!(besieged(&w), [true; 2]);
        // `buildings#no-siege-message`
        let told = |w: &World| {
            let of = |n: &&Notice| matches!(n, Notice::Besieged { building: HALL, .. });
            w.notices.iter().filter(of).count()
        };
        assert_eq!(told(&w), 1);
        run_until(&mut w, 12.0, |w| besieged(w) == [false; 2]);
        assert_eq!(told(&w), 1);
    }

    #[test]
    fn an_enemy_near_a_town_without_walls_puts_it_under_siege_unharmed() {
        let mut w = garrison(0);
        w.rules
            .airfields
            .get_mut(&"hall".into())
            .unwrap()
            .companies
            .truncate(1);
        w.buildings[HALL]
            .airbase
            .hangar
            .iter_mut()
            .for_each(|p| p.health = 0.0);
        w.rules.resupply_rates.clear();
        enemy(&mut w, 16.0);
        run_until(&mut w, 2.5, |w| w.buildings[HALL].besieged.is_some());
        let mut walled = garrison(4);
        whole_wall(&mut walled);
        enemy(&mut walled, 19.0);
        run(&mut walled, 2.5);
        assert!(walled.buildings[HALL].besieged.is_none());
    }

    #[test]
    fn militia_come_out_towards_their_enemy() {
        let mut w = garrison(0);
        enemy(&mut w, 16.0);
        run_until(&mut w, 2.0, |w| !out(w, "guards").is_empty());
        let r = out(&w, "guards")[0];
        let at = w.units[w.organizations[r].units[0]].position;
        assert!(at[1] > 40.0 && distance(at, [40.0, 40.0]) < 12.0, "{at:?}");
    }

    #[test]
    fn militia_attack_their_hall_once_its_captured() {
        // `settlements#home-lost`
        let mut w = garrison(0);
        let foe = enemy(&mut w, 16.0);
        run_until(&mut w, 3.0, |w| !out(w, "guards").is_empty());
        let r = out(&w, "guards")[0];
        run(&mut w, 0.2);
        assert!(w.organizations[r].task.guard.is_some());
        w.change_hands(HALL, 2);
        for u in w.organizations[foe].units.clone() {
            let now = w.time;
            w.units[u].die(now);
        }
        assert!(w.organizations[r].task.guard.is_none());
        let hall = Piece::Building(HALL);
        run_until(&mut w, 20.0, |w| {
            let o = &w.organizations[r];
            o.order == crate::Order::Pursue(hall) || o.engaged.contains(&hall)
        });
    }

    #[test]
    fn a_short_company_part_fills_its_optional_slots_too() {
        // `settlements#company-make-up`
        let mut w = garrison(0);
        let mut layout = w.rules.blueprints[&"guards".into()].layout().clone();
        layout.formations[0].slots = vec![vec![[0.0, 0.0]], vec![[-1.0, 0.0], [1.0, 0.0]]];
        layout.locked = vec![false; 2];
        layout.required = vec![true, false];
        layout.kinds = vec!["front".into(), "flank".into()];
        w.rules.kinds.get_mut(&"pike".into()).unwrap().properties = vec!["flank".into()];
        let guard = w.rules.raisable[&"guard".into()].members[0].clone();
        let pike = w.rules.raisable[&"pike".into()].members[0].clone();
        let mut raised = organization(1, "guards", 0, guard);
        raised.members.extend([pike.clone(), pike]);
        raised.formations[0].offsets = layout.formations[0].slots.concat();
        let units = vec![Some("guard".into()), Some("pike".into())];
        let blueprint = tgmap::Blueprint::new(layout, units, raised);
        w.rules.blueprints.insert("guards".into(), blueprint);
        for place in &mut w.buildings[HALL].airbase.hangar[3..] {
            place.health = 0.0;
        }
        let members = |short| {
            let (_, made) = w.make_up(HALL, &"guards".into(), short).unwrap();
            made.len()
        };
        assert_eq!((members(false), members(true)), (1, 2));
    }

    #[test]
    fn those_with_no_room_in_their_places_come_out_beside_them_or_stay_in() {
        // `settlements#company-members-placed`: the hall is 40 from the
        // map's edge on every side.
        let let_out = |aside: f32| {
            let mut w = garrison(0);
            let (mut company, made) = w.make_up(HALL, &"guards".into(), false).unwrap();
            (company.primary, company.formations[0].offsets) =
                (None, vec![[-aside, 0.0], [1.0, 0.0]]);
            let r = w.let_out(HALL, company, &made, [40.0, 60.0]).unwrap();
            (w, r)
        };
        let (near, r) = let_out(1.0);
        let (edge, e) = let_out(40.5);
        assert_eq!(
            edge.organizations[e].position,
            near.organizations[r].position
        );
        let first = &edge.units[edge.organizations[e].units[0]];
        assert_eq!(edge.pacer_unit(e), Some(edge.organizations[e].units[0]));
        let [x, y] = first.position;
        assert!(edge.on_map([x, y]) && !(5.0..75.0).contains(&x), "{x} {y}");
        let (far, f) = let_out(60.0);
        let [lost, came] = far.organizations[f].units[..] else {
            panic!()
        };
        assert!(!far.units[lost].alive() && far.units[came].alive());
        assert_eq!(far.pacer_unit(f), Some(came));
        let out = |p: &&crate::Berth| p.outside.is_some();
        assert_eq!(
            far.buildings[HALL]
                .airbase
                .hangar
                .iter()
                .filter(out)
                .count(),
            1
        );
    }
}
