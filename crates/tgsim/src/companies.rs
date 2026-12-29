//! Companies recruited at settlements: made at once, at the settlement,
//! with only their captain, the rest coming as resupply brings them.

use std::borrow::Cow;

use tgdata::Id;

use crate::{NotYours, Notice, Refused, World};

impl World {
    /// The index into [`World::settlements`] of the settlement whose
    /// centre is the building at `building`.
    pub fn settlement_of(&self, building: usize) -> Option<usize> {
        let id = self.buildings.get(building)?.id;
        self.settlements.iter().position(|s| s.centre == id)
    }

    /// The index into [`World::buildings`] of the settlement at
    /// `settlement`'s centre, while it stands.
    pub fn centre_of(&self, settlement: usize) -> Option<usize> {
        let id = self.settlements.get(settlement)?.centre;
        (self.buildings.iter()).position(|b| b.id == id && b.standing())
    }

    /// Whether the building at `building` is the centre of a settlement
    /// that recruits companies now: one that lists some and isn't under
    /// siege.
    pub fn recruits_companies(&self, building: usize) -> bool {
        (self.settlement_of(building)).is_some_and(|s| !self.company_list(s).is_empty())
            && self.buildings[building].besieged.is_none()
    }

    /// The company templates the settlement at `settlement` lists, in its
    /// menu's order, whether or not it can recruit them yet.
    pub fn company_list(&self, settlement: usize) -> &[Id] {
        (self.settlements.get(settlement))
            .and_then(|s| self.rules.recruit_lists.get(&s.template))
            .map_or(&[], Vec::as_slice)
    }

    /// What recruiting a company of `template`, to `design` if one's given
    /// and led by `hero` if one is named, at the settlement at `settlement`
    /// would recruit for `player`, unless it's refused.
    pub(crate) fn may_recruit(
        &self,
        player: u32,
        settlement: usize,
        template: &Id,
        design: Option<&[Option<Id>]>,
        hero: Option<&Id>,
    ) -> Result<Cow<'_, tgmap::Organization>, Refused> {
        (self.settlements.get(settlement))
            .filter(|s| s.owner == player)
            .ok_or(NotYours)?;
        let centre = self.centre_of(settlement).ok_or(NotYours)?;
        let organization = match design {
            Some(units) => {
                Cow::Owned(self.designed(settlement, template, units, hero.is_some())?)
            }
            None => {
                let listed = self.company_list(settlement).contains(template);
                (self.rules.raisable.get(template))
                    .filter(|_| listed)
                    .map(Cow::Borrowed)
                    .ok_or(Refused::Unable)?
            }
        };
        let organization = match hero {
            Some(hero) => Cow::Owned(self.led_by_hero(player, &organization, hero)?),
            None => organization,
        };
        // A template can name a hero of its own, who has to be the side's
        // too ([recruiting#hero-allowance]).
        //
        // [recruiting#hero-allowance]: ../../../docs/spec/recruiting.toml
        let mut units = organization.members.iter().map(|m| &m.template);
        if units.any(|u| self.is_hero(u) && !self.hero_available(player, u)) {
            return Err(Refused::Unable);
        }
        if !self.lacks(player, centre, &organization).is_empty() {
            return Err(Refused::Lacking);
        }
        if self.buildings[centre].besieged.is_some() {
            return Err(Refused::Besieged);
        }
        if self.cost(centre, &organization) > self.stockpile(player) {
            return Err(Refused::Unaffordable);
        }
        if self.over_limit(player, &organization).is_some() {
            return Err(Refused::OverLimit);
        }
        Ok(organization)
    }

    /// A company of `template` made to the design `units`, one for each
    /// slot of its layout, refused unless it's complete and the settlement
    /// at `settlement` could have each unit in its slot
    /// ([recruiting#editor-candidates]). `led` lets the captain's slot be
    /// empty, the template's own standing in for the hero to come.
    ///
    /// [recruiting#editor-candidates]: ../../../docs/spec/recruiting.toml
    fn designed(
        &self,
        settlement: usize,
        template: &Id,
        units: &[Option<Id>],
        led: bool,
    ) -> Result<tgmap::Organization, Refused> {
        let blueprint = (self.rules.blueprints.get(template)).ok_or(Refused::Unable)?;
        let mut units = units.to_vec();
        // The hero's to come, whatever stands in for them.
        let mut awaited = None;
        if led
            && let Some(p) = blueprint.primary()
            && let Some(captain @ None) = units.get_mut(p)
        {
            *captain = blueprint.units().get(p).cloned().flatten();
            awaited = Some(p);
        }
        let fits = |(slot, (unit, kind)): (usize, (&Option<Id>, &Id))| {
            let allowed = |u: &Id| self.fits(settlement, u, kind);
            Some(slot) == awaited || unit.as_ref().is_none_or(allowed)
        };
        if !blueprint.complete(&units) || !units.iter().zip(blueprint.kinds()).enumerate().all(fits)
        {
            return Err(Refused::Unable);
        }
        (blueprint.raise(&units, |u| self.lone_member(u))).ok_or(Refused::Unable)
    }

    /// `organization` with `player`'s hero `hero` in its captain's place,
    /// refused unless the hero is available.
    fn led_by_hero(
        &self,
        player: u32,
        organization: &tgmap::Organization,
        hero: &Id,
    ) -> Result<tgmap::Organization, Refused> {
        if !self.hero_available(player, hero) {
            return Err(Refused::Unable);
        }
        let place = organization.primary.ok_or(Refused::Unable)?;
        let mut led = organization.clone();
        let captain = led.members.get_mut(place).ok_or(Refused::Unable)?;
        let mut member = self.lone_member(hero).ok_or(Refused::Unable)?;
        (member.id, member.position, member.facing) =
            (captain.id, captain.position, captain.facing);
        *captain = member;
        Ok(led)
    }

    /// Recruits a company of `template` at the settlement at `settlement`
    /// for `player`, as [`World::may_recruit`] has it, paid for at once.
    /// One with nowhere to come out is refunded, and its side told.
    pub(crate) fn recruit(
        &mut self,
        player: u32,
        settlement: usize,
        template: &Id,
        design: Option<&[Option<Id>]>,
        hero: Option<&Id>,
    ) -> Result<(), Refused> {
        let mut organization = self
            .may_recruit(player, settlement, template, design, hero)?
            .into_owned();
        let centre = self.centre_of(settlement).ok_or(NotYours)?;
        let paid = self.cost(centre, &organization);
        self.spend(player, paid);
        organization.owner = player;
        for m in &mut organization.members {
            // Its hero is as hurt as the pool has them.
            if let Some(h) = self.heroes(player).iter().find(|h| h.hero == m.template) {
                m.health = h.health;
            }
        }
        let Some(r) = self.come_out(centre, organization) else {
            self.refund(player, paid);
            self.notices.push(Notice::NotCreated {
                player,
                template: template.clone(),
            });
            return Ok(());
        };
        for u in self.organizations[r].units.clone() {
            let unit = self.units[u].template.clone();
            if let Some(pooled) = self.pooled_mut(player, &unit) {
                pooled.unit = Some(u);
            }
        }
        // It arrives as any building's recruit does.
        self.put_out(centre, r, self.buildings[centre].rally);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::testing::*;

    use tgdata::{Id, Requires, Shape};
    use tgmap::Obstacle;

    use crate::{Command, Notice, Refused, World, distance};

    /// Player 1's village centre at 20,20 with its settlement, recruiting
    /// a company of two pikemen and a captain for 8 a pikeman, with room
    /// under the village's limit for two companies, and 500 to spend.
    pub(crate) fn village() -> World {
        let centre = building_of("village", 50, 1, [20.0, 20.0]);
        let mut w = with_buildings(open_ground(), &[centre]);
        w.settlements.push(tgmap::Settlement {
            id: 60,
            template: Id::from("settlement"),
            owner: 1,
            centre: 50,
            structures: Vec::new(),
            walls: Vec::new(),
            layout: None,
        });
        let unit = |id, template: &str, x| {
            let mut m = member(id, [x, 0.0], 3.0);
            m.template = template.into();
            m.shape = Some(Shape::Circle { radius: 0.5 });
            m
        };
        let mut company = raised_company(&mut w, 1);
        company.template = "company_pikeman".into();
        company.members = vec![
            unit(1, "pikeman", -1.5),
            unit(2, "pikeman", 1.5),
            unit(3, "captain", 0.0),
        ];
        company.primary = Some(2);
        company.formations[0].offsets = vec![[-1.5, 1.0], [1.5, 1.0], [0.0, 0.0]];
        let economy = |cost, upkeep| tgdata::Economy {
            cost: amounts(cost),
            upkeep: amounts(upkeep),
            ..Default::default()
        };
        let rules = &mut w.rules;
        rules.economies.insert(
            Id::from("company_pikeman"),
            economy(&[], &[("unit_limit_consumed", 1.0)]),
        );
        let pikeman = economy(&[("money", 8.0)], &[]);
        rules.economies.insert(Id::from("pikeman"), pikeman);
        let provides = tgdata::Economy {
            production: amounts(&[("unit_limit_provided", 2.0)]),
            ..Default::default()
        };
        rules.economies.insert(Id::from("village"), provides);
        for t in ["pikeman", "captain"] {
            rules.resupply_rates.insert(Id::from(t), 0.1);
        }
        rules.economy = tgdata::EconomyRules {
            resources: aa_resources(),
            limited_max: 20.0,
            stockpile_max: 99999.0,
            ..Default::default()
        };
        (rules.recruit_lists).insert(Id::from("settlement"), vec![Id::from("company_pikeman")]);
        rules.raisable.insert(Id::from("company_pikeman"), company);
        (rules.logistics).insert(Id::from("company_pikeman"), logistics(None));
        for p in 1..=3 {
            w.set_default_defeat(p, false);
        }
        w.set_stockpile(1, 500.0);
        w
    }

    pub(crate) fn recruit(template: &str) -> Command {
        Command::Recruit {
            settlement: 0,
            template: Id::from(template),
            design: None,
            hero: None,
        }
    }

    #[test]
    fn a_company_comes_out_at_once_by_its_settlement_with_only_its_captain() {
        let mut w = village();
        w.apply(1, recruit("company_pikeman")).unwrap();
        assert_eq!(w.organizations.len(), 1);
        assert_eq!(w.stockpile(1), 484.0);
        let put_out = Notice::PutOut {
            player: 1,
            building: 0,
            organization: 0,
        };
        assert!(w.notices.contains(&put_out));
        let r = &w.organizations[0];
        assert_eq!((r.owner, r.hq), (1, None));
        let awaited: Vec<bool> = r.units.iter().map(|&u| w.units[u].awaited).collect();
        assert_eq!(awaited, [true, true, false]);
        // The captain stands clear of the centre, facing the way it does.
        let captain = &w.units[r.units[2]];
        assert!(distance(captain.position, [20.0, 20.0]) > 3.5);
        assert!(distance(captain.position, [20.0, 20.0]) < 12.0);
        assert_eq!(r.facing, [0.0, -1.0]);
    }

    /// [`village`], whose settlement's companies can be designed: two front
    /// places locked to the template's pikemen, a pair of flanks, and a
    /// captain. Dragoons, for 5 each, can flank; knights need a structure
    /// this kind of settlement never has.
    pub(crate) fn drawing_board() -> World {
        let mut w = village();
        let template = Id::from("company_pikeman");
        let own = w.rules.raisable[&template].clone();
        for (unit, kind) in [
            ("pikeman", "front"),
            ("dragoon", "flank"),
            ("knight", "flank"),
            ("captain", "captain"),
            ("banneret", "captain"),
        ] {
            let mut alone = own.clone();
            alone.template = unit.into();
            alone.members.truncate(1);
            alone.members[0].template = unit.into();
            w.rules.raisable.insert(unit.into(), alone);
            let kind = tgdata::Kind {
                properties: vec![kind.into()],
                flags: Vec::new(),
                soft: Shape::Circle { radius: 0.5 },
            };
            w.rules.kinds.insert(unit.into(), kind);
            w.rules.resupply_rates.insert(unit.into(), 0.1);
        }
        let dragoon = tgdata::Economy {
            cost: amounts(&[("money", 5.0)]),
            upkeep: amounts(&[("ammo", 1.0)]),
            ..Default::default()
        };
        w.rules.economies.insert("dragoon".into(), dragoon);
        let units = ["pikeman", "dragoon", "captain", "banneret"];
        let units = units.map(Id::from).into_iter().collect();
        w.rules.settlement_units.insert("settlement".into(), units);
        let layout = tgdata::Layout {
            formations: vec![tgdata::Formation {
                id: "line".into(),
                slots: vec![
                    vec![[-1.5, 1.0], [1.5, 1.0]],
                    vec![[-3.0, 0.0], [3.0, 0.0]],
                    vec![[0.0, 0.0]],
                ],
                aggressive: false,
                organized: true,
                herding: false,
                effect: Default::default(),
                types: Vec::new(),
            }],
            default: 0,
            combat: None,
            retreat: None,
            primary: Some(2),
            locked: vec![true, false, false],
            required: vec![true, false, true],
            kinds: ["front", "flank", "captain"].map(Id::from).to_vec(),
            names: Vec::new(),
            broken: Default::default(),
            broken_types: Vec::new(),
        };
        (w.rules.starting_layouts).insert("settlement".into(), layout.clone());
        let units = design(["pikeman", "", "captain"]);
        let blueprint = tgmap::Blueprint::new(layout, units, own);
        w.rules.blueprints.insert(template, blueprint);
        w
    }

    /// The unit in each slot, none where it's named nothing.
    pub(crate) fn design(units: [&str; 3]) -> Vec<Option<Id>> {
        let named = |u: &str| (!u.is_empty()).then(|| Id::from(u));
        units.map(named).to_vec()
    }

    fn recruit_to(units: [&str; 3]) -> Command {
        Command::Recruit {
            settlement: 0,
            template: Id::from("company_pikeman"),
            design: Some(design(units)),
            hero: None,
        }
    }

    #[test]
    fn a_company_recruited_to_a_design_has_its_units_and_pays_for_them() {
        let mut w = drawing_board();
        w.apply(1, recruit_to(["pikeman", "dragoon", "banneret"]))
            .unwrap();
        // Two pikemen at 8 and two dragoons at 5.
        assert_eq!(w.stockpile(1), 474.0);
        let r = &w.organizations[0];
        let units: Vec<&str> = (r.units.iter())
            .map(|&u| w.units[u].template.as_str())
            .collect();
        assert_eq!(
            units,
            ["pikeman", "pikeman", "dragoon", "dragoon", "banneret"]
        );
        assert_eq!((r.primary, r.leader), (Some(4), Some(4)));
        assert_eq!(r.formations[0].offsets[3], [3.0, 0.0]);
        assert_eq!(r.slots[2].as_str(), "flank");
        assert_eq!(r.design, Some(design(["pikeman", "dragoon", "banneret"])));
        // Only its captain is there, but it keeps up every place.
        assert!(w.units[r.units[2]].awaited && !w.units[r.units[4]].awaited);
        assert_eq!(w.organization_ledger(0).upkeep.get("ammo"), 2.0);
    }

    #[test]
    fn the_templates_own_design_is_as_the_template_has_it() {
        let mut w = drawing_board();
        w.apply(1, recruit_to(["pikeman", "", "captain"])).unwrap();
        assert_eq!(w.organizations[0].design, None);
        assert_eq!(w.organizations[0].units.len(), 3);
        assert_eq!(w.stockpile(1), 484.0);
    }

    #[test]
    fn a_design_is_refused_unless_complete_and_of_units_for_their_slots() {
        let mut w = drawing_board();
        for (units, why) in [
            (["dragoon", "", "captain"], "the front is locked"),
            (["", "", "captain"], "the front is needed"),
            (["pikeman", "", ""], "a captain is needed"),
            (["pikeman", "pikeman", "captain"], "pikemen don't flank"),
            (["pikeman", "knight", "captain"], "never had here"),
        ] {
            assert_eq!(w.apply(1, recruit_to(units)), Err(Refused::Unable), "{why}");
        }
        let short = Command::Recruit {
            settlement: 0,
            template: Id::from("company_pikeman"),
            design: Some(design(["pikeman", "", "captain"])[..2].to_vec()),
            hero: None,
        };
        assert_eq!(w.apply(1, short), Err(Refused::Unable));
        // One that needs what isn't built yet isn't offered.
        let needs = Requires {
            structures: vec![vec![Id::from("stables")]],
            ..Requires::default()
        };
        w.rules.requires.insert(Id::from("dragoon"), needs);
        assert_eq!(
            w.apply(1, recruit_to(["pikeman", "dragoon", "captain"])),
            Err(Refused::Lacking)
        );
        assert_eq!(w.stockpile(1), 500.0);
    }

    #[test]
    fn a_hero_leads_a_design_with_no_captain_named() {
        let mut w = drawing_board();
        let mut hero = w.rules.raisable[&Id::from("captain")].clone();
        hero.template = "andyr".into();
        hero.members[0].template = "andyr".into();
        w.rules.raisable.insert("andyr".into(), hero);
        w.rules.heroes = vec![tgdata::Hero {
            id: "andyr".into(),
            random: true,
            group: None,
        }];
        let led = Command::Recruit {
            settlement: 0,
            template: Id::from("company_pikeman"),
            design: Some(design(["pikeman", "dragoon", ""])),
            hero: Some(Id::from("andyr")),
        };
        assert_eq!(w.apply(1, led.clone()), Err(Refused::Unable));
        w.gain_hero(1, &Id::from("andyr"));
        w.apply(1, led).unwrap();
        let captain = w.organizations[0].leader_unit().unwrap();
        assert_eq!(w.units[captain].template.as_str(), "andyr");
        assert_eq!(w.organizations[0].units.len(), 5);
    }

    #[test]
    fn a_recruit_takes_a_copy_of_what_its_recruiter_passes_down() {
        // `recruiting#pass-down-recruit`
        let mut w = village();
        let kind = |properties: &[&str]| tgdata::Kind {
            properties: properties.iter().map(|&p| Id::from(p)).collect(),
            flags: Vec::new(),
            soft: Shape::Circle { radius: 0.5 },
        };
        w.rules
            .kinds
            .insert(Id::from("village"), kind(&["melee", "drilled", "settled"]));
        w.rules
            .kinds
            .insert(Id::from("company_pikeman"), kind(&["melee"]));
        for (property, needs) in [("drilled", vec!["melee"]), ("walled", vec!["settled"])] {
            let needs: Vec<Id> = needs.into_iter().map(Id::from).collect();
            (w.rules.property_requires).insert(Id::from(property), needs.clone());
            w.rules.passed_to_recruits.insert(Id::from(property), needs);
        }
        w.give(crate::Piece::Building(0), Id::from("walled"), 5.0);
        w.apply(1, recruit("company_pikeman")).unwrap();
        // It isn't settled, so can't be walled.
        let held = &w.organizations[0].properties;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].property.as_str(), "drilled");
        assert_eq!(held[0].until, f32::INFINITY);
    }

    #[test]
    fn a_company_that_isnt_supplied_comes_out_whole() {
        let mut w = village();
        w.rules.logistics.remove(&Id::from("company_pikeman"));
        w.apply(1, recruit("company_pikeman")).unwrap();
        let r = &w.organizations[0];
        assert!(r.units.iter().all(|&u| !w.units[u].awaited));
    }

    #[test]
    fn a_company_recruited_full_comes_out_whole() {
        let mut w = village();
        let logistics = w
            .rules
            .logistics
            .get_mut(&Id::from("company_pikeman"))
            .unwrap();
        logistics.recruit_full = true;
        w.apply(1, recruit("company_pikeman")).unwrap();
        let r = &w.organizations[0];
        assert!(r.units.iter().all(|&u| !w.units[u].awaited));
    }

    #[test]
    fn a_settlement_sends_its_companies_to_its_rally_point_while_it_can_recruit() {
        let mut w = village();
        let rally = |at| Command::Rally {
            building: 0,
            at: Some(at),
        };
        w.apply(1, rally([30.0, 30.0])).unwrap();
        w.apply(1, recruit("company_pikeman")).unwrap();
        assert_eq!(w.organizations[0].task.rally, Some([30.0, 30.0]));
        let r = &w.organizations[0];
        let captain = r.leader_unit().unwrap();
        let before = distance(w.units[captain].position, [30.0, 30.0]);
        run(&mut w, 2.0);
        assert!(distance(w.units[captain].position, [30.0, 30.0]) < before);
        // Not while it's under siege, as it can't recruit then.
        w.buildings[0].besieged = Some(w.time + 100.0 * crate::TICK);
        assert_eq!(w.apply(1, rally([10.0, 10.0])), Err(Refused::Unable));
        assert_eq!(w.buildings[0].rally, Some([30.0, 30.0]));
    }

    #[test]
    fn the_leader_stands_where_room_was_found_whatever_its_place() {
        let mut w = village();
        let company = w
            .rules
            .raisable
            .get_mut(&Id::from("company_pikeman"))
            .unwrap();
        company.formations[0].offsets[2] = [0.0, -2.0];
        w.apply(1, recruit("company_pikeman")).unwrap();
        let r = &w.organizations[0];
        let captain = w.units[r.units[2]].position;
        // The first point tried with room is straight out ahead of the
        // centre, facing -y, clear of its 6-wide footprint.
        assert_eq!(captain, [20.0, 16.0]);
    }

    #[test]
    fn recruiting_is_refused_for_what_the_settlement_cant_recruit_now() {
        let mut w = village();
        assert_eq!(
            w.apply(2, recruit("company_pikeman")),
            Err(Refused::NotYours)
        );
        assert_eq!(w.apply(1, recruit("company_bowman")), Err(Refused::Unable));
        w.set_stockpile(1, 10.0);
        assert_eq!(
            w.apply(1, recruit("company_pikeman")),
            Err(Refused::Unaffordable)
        );
        w.set_stockpile(1, 500.0);
        w.buildings[0].besieged = Some(w.time + 100.0 * crate::TICK);
        assert_eq!(
            w.apply(1, recruit("company_pikeman")),
            Err(Refused::Besieged)
        );
        w.buildings[0].besieged = None;
        // The village has room for two.
        w.apply(1, recruit("company_pikeman")).unwrap();
        w.apply(1, recruit("company_pikeman")).unwrap();
        assert_eq!(
            w.apply(1, recruit("company_pikeman")),
            Err(Refused::OverLimit)
        );
        assert_eq!(w.stockpile(1), 468.0);
    }

    #[test]
    fn a_settlement_counts_its_own_structures_and_those_in_none() {
        let mut w = village();
        w.rules.requires.insert(
            Id::from("pikeman"),
            Requires {
                structures: vec![vec![Id::from("woodmill")]],
                ..Requires::default()
            },
        );
        let recruited = |w: &mut World| w.apply(1, recruit("company_pikeman"));
        assert_eq!(recruited(&mut w), Err(Refused::Lacking));
        let mill = building_of("woodmill", 70, 1, [5.0, 35.0]);
        w = with_buildings(w, &[mill]);
        assert_eq!(recruited(&mut w), Ok(()));
        // Another settlement's doesn't count.
        w.settlements.push(tgmap::Settlement {
            id: 61,
            template: Id::from("settlement"),
            owner: 1,
            centre: 70,
            structures: Vec::new(),
            walls: Vec::new(),
            layout: None,
        });
        assert_eq!(recruited(&mut w), Err(Refused::Lacking));
    }

    #[test]
    fn a_company_with_nowhere_to_come_out_is_refunded() {
        let mut w = village();
        let rock = Obstacle {
            position: [20.0, 20.0],
            facing: [0.0, -1.0],
            shape: Shape::Circle { radius: 2.0 },
            soft: Shape::Circle { radius: 2.0 },
        };
        w.scenery.push(rock);
        w.apply(1, recruit("company_pikeman")).unwrap();
        assert!(w.organizations.is_empty());
        assert_eq!(w.stockpile(1), 500.0);
        let failed = Notice::NotCreated {
            player: 1,
            template: Id::from("company_pikeman"),
        };
        assert!(w.notices.contains(&failed));
    }

    #[test]
    fn a_new_companys_members_arrive_one_about_every_ten_seconds_in_supply() {
        let mut w = village();
        (w.rules.supplies).insert(Id::from("village"), supply(30.0, false, 0.0));
        // A company needs no HQ to be in supply.
        let detached = tgdata::Logistics {
            detached: true,
            ..logistics(None)
        };
        (w.rules.logistics).insert(Id::from("company_pikeman"), detached);
        let company = (w.rules.raisable.get_mut(&Id::from("company_pikeman"))).unwrap();
        for m in &mut company.members {
            m.fighter = Some(soldier(Vec::new()));
        }
        w.apply(1, recruit("company_pikeman")).unwrap();
        let arrived = |w: &World| {
            let r = &w.organizations[0];
            r.units.iter().filter(|&&u| w.units[u].alive()).count()
        };
        run(&mut w, 2.0);
        assert!(w.organizations[0].in_supply);
        assert_eq!(arrived(&w), 1);
        // At 0.1 of its health a second, each comes ten seconds after the
        // one before.
        run(&mut w, 9.5);
        assert_eq!(arrived(&w), 2);
        run(&mut w, 10.0);
        assert_eq!(arrived(&w), 3);
    }
}
