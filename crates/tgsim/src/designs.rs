//! Company designs as they're drawn up: what can go in each slot, and how
//! a front-line unit picks the template. A [`Design`] need not be one that
//! can be recruited.

use tgdata::{Id, Layout};
use tgmap::Organization;

use crate::{Command, Lacking, World};

/// A company design, complete or not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Design {
    /// None until a front-line unit gives it one.
    pub template: Option<Id>,
    /// The unit in each slot of its layout, a hero included.
    pub units: Vec<Option<Id>>,
}

impl World {
    /// The design a company drawn up at the settlement at `settlement`
    /// starts as, empty; none where the data has no layout to start from.
    pub fn blank_design(&self, settlement: usize) -> Option<Design> {
        let kind = &self.settlements.get(settlement)?.template;
        let layout = self.rules.starting_layouts.get(kind)?;
        Some(Design {
            template: None,
            units: vec![None; layout.kinds.len()],
        })
    }

    /// The layout of `design`, drawn up at the settlement at `settlement`.
    pub fn design_layout(&self, settlement: usize, design: &Design) -> Option<&Layout> {
        match &design.template {
            Some(template) => Some(self.rules.blueprints.get(template)?.layout()),
            None => {
                let kind = &self.settlements.get(settlement)?.template;
                self.rules.starting_layouts.get(kind)
            }
        }
    }

    /// Whether the settlement at `settlement` could ever have `unit` in a
    /// slot whose property is `kind`.
    pub(crate) fn fits(&self, settlement: usize, unit: &Id, kind: &Id) -> bool {
        (self.settlements.get(settlement))
            .and_then(|s| self.rules.settlement_units.get(&s.template))
            .is_some_and(|units| units.contains(unit))
            && self.has_kind(unit, kind)
    }

    pub(crate) fn has_kind(&self, unit: &Id, kind: &Id) -> bool {
        (self.rules.kinds.get(unit)).is_some_and(|k| k.properties.contains(kind))
    }

    pub(crate) fn is_hero(&self, unit: &Id) -> bool {
        self.rules.heroes.iter().any(|h| h.id == *unit)
    }

    /// The units `player` could place in a slot whose property is `kind` at
    /// the settlement at `settlement`, greyed ones included, in the order
    /// of their ids ([recruiting#editor-candidates]).
    ///
    /// [recruiting#editor-candidates]: ../../../docs/spec/recruiting.toml
    pub fn candidates(&self, player: u32, settlement: usize, kind: &Id) -> Vec<Id> {
        let Some(centre) = self.centre_of(settlement) else {
            return Vec::new();
        };
        let kept = &self.settlements[settlement].template;
        let units = self.rules.settlement_units.get(kept).into_iter().flatten();
        let heroes = (self.heroes(player).iter().map(|h| &h.hero))
            .filter(|h| self.hero_available(player, h));
        let mut out: Vec<Id> = (units.chain(heroes))
            .filter(|u| self.has_kind(u, kind))
            .filter(|u| !self.unit_lacks(player, centre, u).hidden)
            .cloned()
            .collect();
        out.sort();
        out
    }

    /// What `player` lacks to have `unit` in a company recruited at the
    /// building at `building`, and whether it's offered: a hero is only
    /// while they're available.
    pub fn unit_offered(&self, player: u32, building: usize, unit: &Id) -> (Lacking, bool) {
        let lacks = self.unit_lacks(player, building, unit);
        let there = !self.is_hero(unit) || self.hero_available(player, unit);
        let offered = lacks.is_empty() && there;
        (lacks, offered)
    }

    /// `unit` by itself, as it would be in a company, with none of the
    /// company's own costs.
    pub fn unit_alone(&self, unit: &Id) -> Option<Organization> {
        let raised = self.rules.raisable.get(unit)?;
        Some(Organization {
            template: Id::from(""),
            members: vec![raised.members.first()?.clone()],
            ..raised.clone()
        })
    }

    /// The properties `unit` would be made with if `player` recruited it
    /// at the building at `building`, from there and from their side.
    pub fn unit_gains(&self, player: u32, building: usize, unit: &Id) -> Vec<Id> {
        let mut gains = self.passes_down(building, &self.rules.passed_to_recruits);
        gains.retain(|p| self.templates_carry(&[unit], p));
        for (technology, _) in self.technologies_fitting(player, &[unit]) {
            if !gains.contains(technology) {
                gains.push(technology.clone());
            }
        }
        gains
    }

    /// The abilities `player`'s `unit` would have as it's made that need no
    /// property: a hero's by the level it's reached, and any other's by the
    /// first.
    pub fn unit_weapons(&self, player: u32, unit: &Id) -> Vec<tgdata::Weapon> {
        let level = (self.heroes(player).iter())
            .find(|h| h.hero == *unit)
            .map_or(0, |h| h.level);
        let fighter = self.lone_member(unit).and_then(|m| m.fighter);
        let weapons = fighter.into_iter().flat_map(|f| f.weapons.clone());
        weapons
            .filter(|w| {
                let [lowest, highest] = w.choice.levels;
                w.choice.requires.is_empty()
                    && lowest.is_none_or(|l| level >= l)
                    && highest.is_none_or(|h| level <= h)
            })
            .collect()
    }

    /// `design` once `player` places `unit` in its slot `slot`; none where
    /// that changes nothing. A front-line unit picks the template
    /// ([recruiting#front-line-template]).
    ///
    /// [recruiting#front-line-template]: ../../../docs/spec/recruiting.toml
    pub fn place(
        &self,
        player: u32,
        settlement: usize,
        design: &Design,
        slot: usize,
        unit: &Id,
    ) -> Option<Design> {
        let layout = self.design_layout(settlement, design)?;
        if design.units.get(slot)?.as_ref() == Some(unit) {
            return None;
        }
        if !layout.locked[slot] {
            let mut placed = design.clone();
            placed.units[slot] = Some(unit.clone());
            return Some(placed);
        }
        if layout.front() != Some(slot) {
            return None;
        }
        let (template, blueprint) = (self.company_list(settlement).iter())
            .filter(|t| !self.barred(player, t))
            .filter_map(|t| Some((t, self.rules.blueprints.get(t)?)))
            .find(|(_, b)| {
                let front = b.front().and_then(|f| b.units().get(f)?.as_ref());
                front == Some(unit)
            })?;
        let theirs = blueprint.layout();
        let mut units = blueprint.units().to_vec();
        let mut free: Vec<bool> = theirs.locked.iter().map(|l| !l).collect();
        for (i, placed) in design.units.iter().enumerate() {
            let Some(placed) = placed.as_ref().filter(|_| i != slot) else {
                continue;
            };
            let same = |&s: &usize| free[s] && theirs.kinds[s] == layout.kinds[i];
            if let Some(s) = (0..units.len()).find(same) {
                units[s] = Some(placed.clone());
                free[s] = false;
            }
        }
        Some(Design {
            template: Some(template.clone()),
            units,
        })
    }

    /// The company `design` makes at the settlement at `settlement`,
    /// whether or not it's complete or could be recruited now; none for
    /// one with no units, or that it never could be. Without a template
    /// it's its units alone.
    pub fn design(&self, settlement: usize, design: &Design) -> Option<Organization> {
        let layout = self.design_layout(settlement, design)?;
        if design.units.len() != layout.kinds.len() {
            return None;
        }
        let blueprint = match &design.template {
            Some(template) => Some(self.rules.blueprints.get(template)?),
            None => None,
        };
        let fits = |(slot, unit): (usize, &Option<Id>)| {
            let kind = &layout.kinds[slot];
            let own = blueprint.is_some_and(|b| b.units().get(slot) == Some(unit));
            match unit {
                _ if layout.locked[slot] => own,
                Some(u) if self.is_hero(u) => self.has_kind(u, kind),
                Some(u) => self.fits(settlement, u, kind),
                None => true,
            }
        };
        if blueprint.is_some() && !design.units.iter().enumerate().all(fits) {
            return None;
        }
        if let Some(blueprint) = blueprint {
            return blueprint.raise(&design.units, |u| self.lone_member(u));
        }
        let members: Vec<tgmap::Member> = (design.units.iter().zip(layout.numbers()))
            .flat_map(|(unit, number)| std::iter::repeat_n(unit.as_ref(), number))
            .flatten()
            .filter_map(|u| self.lone_member(u))
            .collect();
        let any = (self.company_list(settlement).iter())
            .find_map(|t| self.rules.raisable.get(t))
            .filter(|_| !members.is_empty())?;
        Some(Organization {
            template: Id::from(""),
            members,
            ..any.clone()
        })
    }

    /// Whether `design` is complete and `player` is offered every unit in
    /// it at the settlement at `settlement`, which isn't under siege
    /// ([recruiting#design-complete]).
    ///
    /// [recruiting#design-complete]: ../../../docs/spec/recruiting.toml
    pub fn design_ready(&self, player: u32, settlement: usize, design: &Design) -> bool {
        let (Some(template), Some(centre)) = (&design.template, self.centre_of(settlement)) else {
            return false;
        };
        let complete =
            (self.rules.blueprints.get(template)).is_some_and(|b| b.complete(&design.units));
        let mut units = design.units.iter().flatten();
        complete
            && self.buildings[centre].besieged.is_none()
            && !self.barred(player, template)
            && units.all(|u| self.unit_offered(player, centre, u).1)
    }

    /// The order that recruits `design` at the settlement at `settlement`,
    /// for one with a template. A hero in it is named apart.
    pub fn recruit_order(&self, settlement: usize, design: &Design) -> Option<Command> {
        let template = design.template.clone()?;
        let mut units = design.units.clone();
        let primary = self.rules.blueprints.get(&template)?.primary();
        let hero = (primary.and_then(|p| units.get_mut(p)))
            .filter(|u| u.as_ref().is_some_and(|u| self.is_hero(u)))
            .and_then(Option::take);
        Some(Command::Recruit {
            settlement,
            template,
            design: Some(units),
            hero,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::companies::tests::{design, drawing_board};
    use tgdata::Requires;

    /// [`drawing_board`], whose settlement also lists a company of bowmen,
    /// led by a banneret and flanked by dragoons.
    fn two_companies() -> World {
        let mut w = drawing_board();
        let pikemen = w.rules.blueprints[&Id::from("company_pikeman")].clone();
        let bowman = Id::from("bowman");
        let kind = w.rules.kinds[&Id::from("pikeman")].clone();
        w.rules.kinds.insert(bowman.clone(), kind);
        let mut alone = w.rules.raisable[&Id::from("pikeman")].clone();
        alone.members[0].template = bowman.clone();
        w.rules.raisable.insert(bowman.clone(), alone);
        let units = w.rules.settlement_units.get_mut(&Id::from("settlement"));
        units.unwrap().insert(bowman);
        let own = w.rules.raisable[&Id::from("company_pikeman")].clone();
        let bowmen = tgmap::Blueprint::new(
            pikemen.layout().clone(),
            design(["bowman", "dragoon", "banneret"]),
            Organization {
                template: "company_bowman".into(),
                ..own.clone()
            },
        );
        (w.rules.blueprints).insert("company_bowman".into(), bowmen);
        w.rules.raisable.insert("company_bowman".into(), own);
        let list = w.rules.recruit_lists.get_mut(&Id::from("settlement"));
        list.unwrap().push("company_bowman".into());
        w
    }

    /// `design` after each of `placed`, slot by slot.
    fn placed(w: &World, mut design: Design, placed: &[(usize, &str)]) -> Design {
        for &(slot, unit) in placed {
            design = w.place(1, 0, &design, slot, &unit.into()).unwrap();
        }
        design
    }

    fn drawn(template: &str, units: [&str; 3]) -> Design {
        Design {
            template: Some(template.into()),
            units: design(units),
        }
    }

    #[test]
    fn a_front_line_unit_picks_the_template_and_keeps_what_fits() {
        let w = two_companies();
        let blank = w.blank_design(0).unwrap();
        assert_eq!((&blank.template, blank.units.len()), (&None, 3));
        // The first brings the template's captain, but not over one chosen.
        let pikemen = placed(&w, blank.clone(), &[(0, "pikeman")]);
        let own = drawn("company_pikeman", ["pikeman", "", "captain"]);
        assert_eq!(pikemen, own);
        let led = placed(&w, blank, &[(2, "banneret"), (0, "pikeman")]);
        assert_eq!(led.units, design(["pikeman", "", "banneret"]));
        // An empty flank takes the new template's own.
        let bowmen = placed(&w, pikemen, &[(0, "bowman")]);
        let flanked = drawn("company_bowman", ["bowman", "dragoon", "captain"]);
        assert_eq!(bowmen, flanked);
        // What's there already changes nothing, nor does a front unit no
        // template has.
        for unit in ["bowman", "dragoon"] {
            assert_eq!(w.place(1, 0, &bowmen, 0, &unit.into()), None);
        }
    }

    #[test]
    fn a_barred_template_is_never_picked() {
        let mut w = two_companies();
        let side = w.sides.players.iter_mut().find(|p| p.id == 1).unwrap();
        side.barred.push("company_bowman".into());
        let blank = w.blank_design(0).unwrap();
        assert_eq!(w.place(1, 0, &blank, 0, &"bowman".into()), None);
    }

    #[test]
    fn a_design_is_ready_once_its_complete_and_offered() {
        let mut w = two_companies();
        let blank = w.blank_design(0).unwrap();
        let captain = placed(&w, blank.clone(), &[(2, "captain"), (1, "dragoon")]);
        assert!(!w.design_ready(1, 0, &captain));
        // Its units are counted before there's a template.
        let company = w.design(0, &captain).unwrap();
        assert_eq!(company.members.len(), 3);
        assert_eq!(w.cost(0, &company), 10.0);
        assert!(w.design(0, &blank).is_none());

        let whole = placed(&w, captain, &[(0, "pikeman")]);
        assert!(w.design_ready(1, 0, &whole));
        // One without its captain is a design, though not one to recruit.
        let mut headless = whole.clone();
        headless.units[2] = None;
        assert!(w.design(0, &headless).is_some());
        assert!(!w.design_ready(1, 0, &headless));

        let needs = Requires {
            structures: vec![vec!["stable".into()]],
            ..Default::default()
        };
        w.rules.requires.insert("dragoon".into(), needs);
        assert!(!w.design_ready(1, 0, &whole));
        // Greyed, but listed.
        assert_eq!(w.candidates(1, 0, &"flank".into()), [Id::from("dragoon")]);
    }

    #[test]
    fn a_hero_can_be_the_captain_while_theyre_available() {
        let mut w = two_companies();
        let hero = Id::from("belphegor");
        let banneret = Id::from("banneret");
        w.rules.heroes.push(tgdata::Hero {
            id: hero.clone(),
            random: true,
            group: None,
        });
        let kind = w.rules.kinds[&banneret].clone();
        w.rules.kinds.insert(hero.clone(), kind);
        let mut alone = w.rules.raisable[&banneret].clone();
        alone.members[0].template = hero.clone();
        w.rules.raisable.insert(hero.clone(), alone);
        let captains = |w: &World| w.candidates(1, 0, &"captain".into());
        assert!(!captains(&w).contains(&hero));
        w.gain_hero(1, &hero);
        assert_eq!(captains(&w)[1], hero);

        let blank = w.blank_design(0).unwrap();
        let led = placed(&w, blank, &[(2, "belphegor"), (0, "pikeman")]);
        assert!(w.design_ready(1, 0, &led));
        assert_eq!(w.design(0, &led).unwrap().members[2].template, hero);
        let order = w.recruit_order(0, &led).unwrap();
        w.apply(1, order).unwrap();
        assert_eq!(w.led_by(0).map(|h| &h.hero), Some(&hero));
        // Leading that company, they're not offered for another.
        assert!(!w.design_ready(1, 0, &led));
        assert!(!captains(&w).contains(&hero));
    }
}
