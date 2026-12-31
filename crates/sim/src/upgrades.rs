//! Buildings being upgraded into others: "Upgrading" in
//! `docs/spec/buildings.toml`. The new building takes the old one's place
//! in [`World::buildings`], so whatever knew the one knows the other.

use data::Id;
use map::{Domain, Obstacle};

use crate::construction::FULL;
use crate::hash::digest;
use crate::triggers::Happening;
use crate::{Building, Notice, Piece, Refused, Target, TurretAim, World};

/// An upgrade under way.
#[derive(Debug, Clone, PartialEq)]
pub struct Upgrading {
    /// What it's becoming.
    pub template: Id,
    /// That one's health, before what properties make of it.
    pub(crate) health: f32,
    /// What was paid for it, and by which side.
    paid: f32,
    by: u32,
}

digest!(Upgrading {
    template,
    health,
    paid,
    by
});

impl World {
    /// The buildings the one at `b` offers to be upgraded into, in its
    /// template's order, and whether it can be now: a settlement's centre
    /// offers it before it can. None while it doesn't offer it at all
    /// ([buildings#upgrade-offered]).
    ///
    /// [buildings#upgrade-offered]: ../../../docs/spec/buildings.toml
    pub fn upgrades_offered(&self, b: usize) -> (&[Id], bool) {
        let building = &self.buildings[b];
        let offers = building.standing()
            && !building.busy()
            && building.upgrading.is_none()
            && building.besieged.is_none()
            && building.queue.is_empty()
            // Workers see to walls by themselves.
            && !self.rules.zones.wall_pieces.contains(&building.template);
        let into = (self.rules.upgrades.get(&building.template)).filter(|_| offers);
        let ready = self.settlement_of(b).is_none_or(|s| self.built_up(s));
        (into.map_or(&[], Vec::as_slice), ready)
    }

    /// Whether the building at `b` is of a template that upgrades into
    /// `template`, offered now or not.
    pub fn upgrades_into(&self, b: usize, template: &Id) -> bool {
        let into = self.rules.upgrades.get(&self.buildings[b].template);
        into.is_some_and(|into| into.contains(template))
    }

    pub(crate) fn may_upgrade(
        &self,
        player: u32,
        building: usize,
        template: &Id,
    ) -> Result<(), Refused> {
        self.standing_for(player, building)?;
        let (into, ready) = self.upgrades_offered(building);
        match ready && into.contains(template) && self.rules.buildable.contains_key(template) {
            true => Ok(()),
            false => Err(Refused::Unable),
        }
    }

    /// Starts upgrading the building at `b` into `template` for `player`,
    /// or tells them why it can't ([buildings#upgrade-order]).
    ///
    /// [buildings#upgrade-order]: ../../../docs/spec/buildings.toml
    pub(crate) fn order_upgrade(&mut self, player: u32, b: usize, template: Id) {
        // What the map bars is offered all the same, and refused silently.
        if self.barred(player, &template) {
            return;
        }
        let cost = self.site_cost(&template);
        if cost > self.stockpile(player) {
            self.notices.push(Notice::CannotAfford {
                player,
                builder: Piece::Building(b),
                template,
            });
            return;
        }
        self.spend(player, cost);
        self.start_upgrade(b, template, cost);
    }

    /// Has the building at `b` start becoming one of `template`, for which
    /// its owner `paid`, which triggers hear as construction begun
    /// ([triggers#kingdom-begins-construction]).
    ///
    /// [triggers#kingdom-begins-construction]: ../../../docs/spec/triggers.toml
    pub(crate) fn start_upgrade(&mut self, b: usize, template: Id, paid: f32) {
        let Some(health) = self.made_from(&template).map(|made| made.fighter.health) else {
            return;
        };
        let building = &mut self.buildings[b];
        log::debug!(
            "{} {} started on {template}",
            building.template,
            building.id
        );
        let player = building.owner;
        building.upgrading = Some(Upgrading {
            template: template.clone(),
            health,
            paid,
            by: player,
        });
        building.health = building.health.min(building.max_health());
        self.happen(Happening::Begun { player, template });
        self.finish_full(b, None);
    }

    /// What stands for a building or wall piece of `template` once made.
    fn made_from(&self, template: &Id) -> Option<&map::Building> {
        let rules = &self.rules;
        (rules.buildable.get(template)).or_else(|| rules.wall_buildings.get(template))
    }

    /// Gives up the upgrade of the building at `b`, if it's under way,
    /// paying back what it cost. Returns whether it was
    /// ([buildings#upgrade-cancelled]).
    ///
    /// [buildings#upgrade-cancelled]: ../../../docs/spec/buildings.toml
    pub(crate) fn drop_upgrade(&mut self, b: usize) -> bool {
        let building = &mut self.buildings[b];
        let Some(upgrading) = building.upgrading.take() else {
            return false;
        };
        building.health = building.health.min(building.max_health());
        self.refund(upgrading.by, upgrading.paid);
        true
    }

    /// Has the building at `b`, back at full health, become what it's being
    /// upgraded into, or gives the upgrade up where that can't stand
    /// ([buildings#upgrade-finished]).
    ///
    /// [buildings#upgrade-finished]: ../../../docs/spec/buildings.toml
    pub(crate) fn finish_upgrade(&mut self, b: usize) {
        let Some(upgrading) = &self.buildings[b].upgrading else {
            return;
        };
        let template = upgrading.template.clone();
        if !self.room_to_become(b, &template) {
            let player = self.buildings[b].owner;
            self.drop_upgrade(b);
            self.notices.push(Notice::NotBuilt {
                player,
                builder: Piece::Building(b),
                template,
            });
            return;
        }
        self.buildings[b].upgrading = None;
        self.become_upgraded(b, &template);
    }

    /// Turns the building at `b` into a whole one of `template`.
    pub(crate) fn become_upgraded(&mut self, b: usize, template: &Id) {
        let Some(made) = self.made_from(template).cloned() else {
            return;
        };
        let was = std::mem::replace(&mut self.buildings[b].template, template.clone());
        // `selection#side-order`
        self.join_side(self.buildings[b].id);
        let ground = self.ground_as(b, &made);
        if ground != self.buildings[b].obstacle {
            if let Some(o) = std::mem::replace(&mut self.buildings[b].obstacle, ground.clone()) {
                self.pathing.unblock(&o);
            }
            if let Some(o) = &ground {
                self.pathing.block(o);
                self.put_over_units(o);
                self.clear_under(o);
            }
        }
        // Its weapons are others now.
        self.told.retain(|t| t.by != Target::Building(b));
        let building = &mut self.buildings[b];
        building.drop_aim();
        (building.shot, building.shot_at) = (None, None);
        building.applied.clear();
        building.fired_ago = vec![f32::INFINITY; made.fighter.weapons.len()];
        building.aimed = vec![None; made.fighter.weapons.len()];
        building.turrets = TurretAim::at_rest(&made.fighter);
        building.deploy = made.deploy;
        building.fighter = made.fighter;
        self.move_denizens(b, &was);
        self.rescale_building_health(b);
        let building = &mut self.buildings[b];
        building.health = building.max_health();
        let player = building.owner;
        log::debug!("{was} {} became {template}", building.id);
        self.score_upgraded(b);
        self.happen(Happening::Finished {
            player,
            template: template.clone(),
        });
    }

    /// The ground the building at `b` would take up as the one `made`.
    fn ground_as(&self, b: usize, made: &map::Building) -> Option<Obstacle> {
        let building = &self.buildings[b];
        (made.obstacle.clone()).map(|o| Obstacle {
            position: building.position,
            facing: building.facing,
            ..o
        })
    }

    /// Whether the building at `b` could stand where it is as one of
    /// `template`. One that takes up the same ground always can.
    fn room_to_become(&self, b: usize, template: &Id) -> bool {
        let Some(made) = self.made_from(template) else {
            return false;
        };
        let building = &self.buildings[b];
        let ground = self.ground_as(b, made);
        let Some(ground) = ground.filter(|g| building.obstacle.as_ref() != Some(g)) else {
            return true;
        };
        // Pieces of a wall stand right up against each other.
        let walls = (self.settlements.iter())
            .map(|s| &s.walls)
            .find(|walls| walls.contains(&Some(building.id)));
        let beside =
            |o: &Building| o.id == building.id || walls.is_some_and(|w| w.contains(&Some(o.id)));
        let others = (self.buildings.iter())
            .filter(|o| !o.gone() && !beside(o))
            .filter_map(|o| o.obstacle.as_ref())
            .chain(&self.scenery);
        let enemies = self.unit_spots(|u| self.in_way_of(building.owner, u));
        (self.pathing).room_for(&ground, Domain::Land, others.chain(&enemies))
    }

    /// Finishes the site or the upgrade at `b` once it's at full health,
    /// which `by` brought it to, returning whether it did.
    pub(crate) fn finish_full(&mut self, b: usize, by: Option<Target>) -> bool {
        let building = &self.buildings[b];
        if building.gone() || building.health < building.max_health() - FULL {
            return false;
        }
        match (building.constructing, &building.upgrading) {
            (true, _) => self.finish_site(b, by),
            (false, Some(_)) => self.finish_upgrade(b),
            (false, None) => return false,
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use data::{CommandId, Id, SettlementLevel};

    use crate::denizens::tests::{HALL, MILL};
    use crate::structures::tests::building_town;
    use crate::testing::*;
    use crate::triggers::Happening;
    use crate::{Command, FlareAim, Notice, Piece, Refused, State, Target, World};

    /// The town with 500 money, whose hall can become a castle and whose
    /// mill a foundry or a press, for 100 each. All they become has 200
    /// health where they have 100, as do the castle's wall pieces.
    pub(crate) fn town() -> World {
        let mut w = building_town();
        let zones = &mut w.rules.zones;
        zones.centres.insert("castle".into(), "settlement".into());
        let plan = zones.plans.get_mut(&"settlement".into()).unwrap();
        plan.levels.push(SettlementLevel {
            centre: "castle".into(),
            max_structures: 3,
            pieces: [Some("turret".into()), Some("stone".into()), None],
        });
        let ids = |ids: &[&str]| ids.iter().map(|&i| Id::from(i)).collect::<Vec<_>>();
        w.rules.upgrades = [
            ("hall", ids(&["castle"])),
            ("mill", ids(&["foundry", "press"])),
        ]
        .map(|(from, into)| (Id::from(from), into))
        .into();
        for (template, like) in [("castle", HALL), ("foundry", MILL), ("press", MILL)] {
            let mut made = w.rules.buildable[&Id::from("smithy")].clone();
            made.template = template.into();
            made.fighter.health = 200.0;
            made.obstacle = w.buildings[like].obstacle.clone();
            w.rules.buildable.insert(template.into(), made);
            let cost = w.rules.economies[&Id::from("smithy")].clone();
            w.rules.economies.insert(template.into(), cost);
        }
        let lives = w.rules.airfields[&Id::from("hall")].clone();
        w.rules.airfields.insert("castle".into(), lives);
        for (template, like) in [("turret", "tower"), ("stone", "wall")] {
            let mut made = w.rules.wall_buildings[&Id::from(like)].clone();
            made.template = template.into();
            made.fighter.health = 200.0;
            w.rules.zones.wall_pieces.insert(template.into());
            w.rules.wall_buildings.insert(template.into(), made);
        }
        w
    }

    pub(crate) fn upgrade(building: usize, template: &str) -> Command {
        Command::Upgrade {
            building,
            template: template.into(),
        }
    }

    /// The town with a finished second structure, which fills it.
    pub(crate) fn full() -> World {
        let mut w = town();
        let mut shrine = w.rules.buildable[&Id::from("shrine")].clone();
        (shrine.id, shrine.owner) = (70, 1);
        w.set_down(&mut shrine, [40.0, 50.0], [0.0, -1.0]);
        w.push_buildings(&[shrine], true);
        w.settlements[0].structures.push(70);
        w
    }

    /// The town with its hall's wall standing.
    fn walled() -> World {
        let mut w = full();
        w.settlements[0].walls = vec![None; 4];
        for place in [0, 1, 2, 3] {
            let piece = w.start_wall(0, HALL, place).unwrap();
            let piece = &mut w.buildings[piece];
            (piece.constructing, piece.health) = (false, 100.0);
        }
        w
    }

    fn pieces(w: &World) -> Vec<&str> {
        (0..4)
            .map(|p| w.buildings[w.wall_there(0, p).unwrap()].template.as_str())
            .collect()
    }

    /// Has the hall be a whole castle.
    fn raise(w: &mut World) {
        w.become_upgraded(HALL, &"castle".into());
    }

    #[test]
    fn a_building_offers_its_upgrades_only_in_its_normal_state() {
        // `buildings#upgrade-offered`
        let mut w = town();
        let offered = |w: &World| w.upgrades_offered(MILL).0.len();
        assert_eq!(offered(&w), 2);
        w.buildings[MILL].besieged = Some(1.0);
        assert_eq!(offered(&w), 0);
        w.buildings[MILL].besieged = None;
        w.buildings[MILL].constructing = true;
        assert_eq!(offered(&w), 0);
        w.buildings[MILL].constructing = false;
        assert_eq!(w.check(2, &upgrade(MILL, "press")), Err(Refused::NotYours));
        assert_eq!(w.check(1, &upgrade(MILL, "castle")), Err(Refused::Unable));
        w.apply(1, upgrade(MILL, "press")).unwrap();
        assert_eq!(offered(&w), 0);
        let sell = Command::Sell { building: MILL };
        w.rules.sellable.insert("mill".into());
        assert_eq!(w.check(1, &sell), Err(Refused::Unable));
    }

    #[test]
    fn a_centre_waits_for_its_settlement_to_be_full() {
        // `buildings#upgrade-offered`
        let castle = [Id::from("castle")];
        let mut w = town();
        assert_eq!(w.upgrades_offered(HALL), (&castle[..], false));
        assert_eq!(w.check(1, &upgrade(HALL, "castle")), Err(Refused::Unable));
        w = full();
        w.buildings[2].constructing = true;
        assert_eq!(w.upgrades_offered(HALL), (&castle[..], false));
        w.buildings[2].constructing = false;
        assert_eq!(w.upgrades_offered(HALL), (&castle[..], true));
    }

    #[test]
    fn an_upgrade_is_paid_for_at_once_or_refused() {
        // `buildings#upgrade-order`
        let mut w = town();
        w.set_stockpile(1, 50.0);
        w.apply(1, upgrade(MILL, "press")).unwrap();
        assert_eq!(w.buildings[MILL].upgrading, None);
        let poor = Notice::CannotAfford {
            player: 1,
            builder: Piece::Building(MILL),
            template: "press".into(),
        };
        assert_eq!(w.notices.last(), Some(&poor));
        // `triggers#kingdom-begins-construction`: heard once it's paid for.
        let begun = |w: &World| {
            let press = |h: &&Happening| matches!(h, Happening::Begun { player: 1, template } if template == "press");
            w.triggers.happened.iter().filter(press).count()
        };
        assert_eq!(begun(&w), 0);
        w.set_stockpile(1, 500.0);
        w.apply(1, upgrade(MILL, "press")).unwrap();
        assert_eq!(w.stockpile(1), 400.0);
        assert_eq!(begun(&w), 1);
    }

    #[test]
    fn workers_upgrade_a_structure_which_stays_the_same_thing() {
        // `buildings#upgrade-work`, `buildings#upgrade-finished`,
        // `settlements#worker-jobs`
        let mut w = town();
        w.buildings[MILL].health = 90.0;
        w.apply(1, upgrade(MILL, "foundry")).unwrap();
        let mill = &w.buildings[MILL];
        assert_eq!((mill.health, mill.max_health()), (90.0, 200.0));
        assert_eq!(mill.template, "mill");
        assert_eq!(w.structure_state(MILL), "structure_upgrading");
        run_until(&mut w, 200.0, |w| w.buildings[MILL].upgrading.is_none());
        let foundry = &w.buildings[MILL];
        assert_eq!((foundry.id, foundry.owner), (51, 1));
        assert_eq!(foundry.template, "foundry");
        assert_eq!((foundry.health, foundry.max_health()), (200.0, 200.0));
        assert_eq!(foundry.position, [60.0, 40.0]);
        let posted = |n: &Notice| matches!(n, Notice::Constructed { .. } | Notice::Mended { .. });
        assert!(!w.notices.iter().any(posted));
    }

    #[test]
    fn being_short_doesnt_stop_an_upgrade_but_a_siege_does() {
        // `settlements#jobs-while-short`, `settlements#workers-under-siege`
        let mut w = town();
        w.apply(1, upgrade(MILL, "press")).unwrap();
        w.buildings[HALL].besieged = Some(f32::INFINITY);
        run(&mut w, 5.0);
        assert_eq!(w.buildings[MILL].health, 100.0);
        w.buildings[HALL].besieged = None;
        let shortage = |w: &mut World| w.treasuries.get_mut(&1).unwrap().shortage = Some(10.0);
        shortage(&mut w);
        for _ in 0..400 {
            shortage(&mut w);
            w.tick();
        }
        assert!(w.buildings[MILL].health > 100.0);
    }

    #[test]
    fn cancelling_an_upgrade_pays_it_back() {
        // `buildings#upgrade-cancelled`
        let mut w = town();
        let cancel = Command::CancelConstruction { building: MILL };
        assert_eq!(w.check(1, &cancel), Err(Refused::Unable));
        w.apply(1, upgrade(MILL, "press")).unwrap();
        w.buildings[MILL].health = 150.0;
        w.apply(1, cancel).unwrap();
        let mill = &w.buildings[MILL];
        assert!(mill.standing() && mill.upgrading.is_none());
        assert_eq!((mill.health, mill.max_health()), (100.0, 100.0));
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn an_upgrade_lost_with_its_building_is_paid_back_to_who_paid() {
        // `buildings#upgrade-cancelled`
        let lost = |lose: &dyn Fn(&mut World)| {
            let mut w = town();
            w.apply(1, upgrade(MILL, "press")).unwrap();
            w.notices.clear();
            lose(&mut w);
            assert_eq!(w.buildings[MILL].upgrading, None);
            assert_eq!(w.stockpile(1), 500.0);
            w
        };
        let w = lost(&|w| {
            w.buildings[MILL].fighter.destructible = true;
            w.fall(MILL, None);
        });
        assert!(matches!(w.buildings[MILL].state, State::Destroyed(_)));
        assert!(!(w.notices.iter()).any(|n| matches!(n, Notice::Destroyed { .. })));
        let w = lost(&|w| w.hand_over(MILL, 2));
        assert_eq!((w.buildings[MILL].owner, w.stockpile(2)), (2, 0.0));
    }

    #[test]
    fn an_upgraded_building_is_worth_both_its_prices() {
        // `buildings#building-worth`
        let mut w = town();
        w.rules.economy.sell_factor = 0.5;
        assert_eq!(w.sale_value(MILL), 50.0);
        w.become_upgraded(MILL, &"press".into());
        assert_eq!(w.sale_value(MILL), 100.0);
    }

    #[test]
    fn an_upgrade_with_no_room_is_given_up() {
        // `buildings#upgrade-finished`
        let mut w = town();
        let press = w.rules.buildable.get_mut(&Id::from("press")).unwrap();
        let o = press.obstacle.as_mut().unwrap();
        o.shape = data::Shape::Rect {
            width: 60.0,
            height: 60.0,
        };
        o.soft = o.shape;
        w.apply(1, upgrade(MILL, "press")).unwrap();
        w.heal(Target::Building(MILL), 500.0, None);
        assert_eq!(w.buildings[MILL].template, "mill");
        assert_eq!((w.buildings[MILL].health, w.stockpile(1)), (100.0, 500.0));
        let told = Notice::NotBuilt {
            player: 1,
            builder: Piece::Building(MILL),
            template: "press".into(),
        };
        assert!(w.notices.contains(&told));
    }

    #[test]
    fn a_settlements_workers_upgrade_its_walls_and_corners_follow() {
        // `settlements#worker-jobs`, `settlements#wall-corners`
        let mut w = walled();
        run(&mut w, 2.0);
        assert_eq!(pieces(&w), ["tower", "wall", "tower", "wall"]);
        raise(&mut w);
        run_until(&mut w, 1.5, |w| w.buildings.iter().any(|b| b.going_up()));
        // Each corner has a neighbour on either side, so both go up only
        // once both segments have.
        let going_up = w.buildings.iter().filter(|b| b.going_up()).count();
        assert_eq!(going_up, 1);
        run_until(&mut w, 200.0, |w| pieces(w).contains(&"stone"));
        assert_eq!(pieces(&w).iter().filter(|&&p| p == "tower").count(), 2);
        run_until(&mut w, 200.0, |w| pieces(w)[1] == pieces(w)[3]);
        w.tick();
        assert_eq!(pieces(&w), ["turret", "stone", "turret", "stone"]);
        assert!((w.buildings[3..].iter()).all(|b| b.health == b.max_health()));
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn a_missing_piece_pushes_out_an_upgrade_thats_waiting() {
        // `settlements#wall-order`
        let mut w = walled();
        raise(&mut w);
        let round = w.wall_round(0);
        let segments: Vec<usize> = round.into_iter().filter(|p| p % 2 == 1).collect();
        let missing = w.wall_there(0, segments[1]).unwrap();
        w.remove(missing, State::Sold(w.time));
        run_until(&mut w, 1.5, |w| w.wall_there(0, segments[1]).is_some());
        let site = w.wall_there(0, segments[1]).unwrap();
        assert!(w.buildings[site].constructing);
        assert_eq!(w.buildings[site].template, "stone");
        run_until(&mut w, 3.0, |w| !w.organizations.is_empty());
        w.tick();
        assert_eq!(w.organizations[0].task.mending, Some(Piece::Building(site)));
    }

    #[test]
    fn a_wall_that_heals_itself_upgrades_all_round() {
        // `settlements#walls-without-workers`
        let mut w = walled();
        w.rules.airfields.clear();
        for template in ["settlement", "wall", "tower"] {
            w.rules.regrowths.insert(template.into(), 10.0);
        }
        raise(&mut w);
        run_until(&mut w, 1.5, |w| {
            w.buildings[3..].iter().all(|b| b.going_up())
        });
        run(&mut w, 12.0);
        assert_eq!(pieces(&w), ["turret", "stone", "turret", "stone"]);
    }

    #[test]
    fn denizens_move_into_the_new_building() {
        // `settlements#denizens-upgraded`: a hall's two guards and four
        // workers into a castle with one guard's place, a knight's and
        // three workers'.
        let mut w = town();
        let stock = ["guard", "knight", "worker", "worker", "worker"];
        let castle = w.rules.airfields.get_mut(&Id::from("castle")).unwrap();
        castle.stock = stock.map(Id::from).to_vec();
        let hangar = &mut w.buildings[HALL].airbase.hangar;
        for (place, health) in hangar.iter_mut().zip([0.5, 0.75, 0.0, 1.0, 0.25, 0.5]) {
            place.health = health;
        }
        hangar[3].outside = Some(0);
        raise(&mut w);
        let hangar = &w.buildings[HALL].airbase.hangar;
        let healths: Vec<f32> = hangar.iter().map(|p| p.health).collect();
        assert_eq!(healths, [0.5, 0.75, 1.0, 0.25, 0.5]);
        assert_eq!(hangar[2].outside, Some(0));
    }

    #[test]
    fn a_build_flare_stays_on_what_can_be_built_on() {
        // `team-commands#build-flare-on-thing`
        let mut w = town();
        let kind = data::Flare {
            command: "construct".into(),
            on_thing: true,
            duration: 180.0,
            offset: [0.0; 3],
            all_allies: [1.0; 3],
        };
        w.rules.flares.insert("build_flare".into(), kind);
        let kept = |w: &World, b: usize, damaged: bool, then: &dyn Fn(&mut World)| {
            let mut w = w.clone();
            if damaged {
                w.buildings[b].health = 50.0;
            }
            let order = Command::Flare {
                command: CommandId::TeamBuild,
                to: None,
                aimed: FlareAim::Thing(Piece::Building(b)),
            };
            w.apply(1, order).unwrap();
            then(&mut w);
            w.keep_flares();
            !w.flares.is_empty()
        };
        // The hall's town has room for another structure.
        assert!(kept(&w, HALL, false, &|_| {}) && kept(&w, MILL, false, &|_| {}));
        // One asking for mending goes once that's done.
        assert!(kept(&w, MILL, true, &|_| {}));
        assert!(!kept(&w, MILL, true, &|w| w.buildings[MILL].health = 100.0));
        w.rules.upgrades.clear();
        assert!(!kept(&w, MILL, false, &|_| {}));
        let mut w = full();
        w.rules.flares = town().rules.flares;
        w.rules.upgrades.clear();
        assert!(!w.has_places(0));
    }

    #[test]
    fn a_centre_goes_on_recruiting_as_its_upgraded() {
        // `commands#busy-states`
        let mut w = full();
        w.rules
            .recruit_lists
            .insert("settlement".into(), vec!["squad".into()]);
        w.apply(1, upgrade(HALL, "castle")).unwrap();
        let rally = |building| Command::Rally { building, at: None };
        assert_eq!(w.check(1, &rally(HALL)), Ok(()));
        assert_eq!(w.check(1, &rally(MILL)), Err(Refused::Unable));
        assert!(w.recruits_companies(HALL));
    }
}
