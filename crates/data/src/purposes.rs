//! What each template's things are for, which sorts them for stepping
//! through one at a time ([selection#tab-sorts]).
//!
//! [selection#tab-sorts]: ../../../docs/spec/selection.toml

use std::collections::HashMap;

use crate::{GameData, Id, defs, named};

/// The parts a template has that say what its things are for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Purpose {
    /// It has to stand on a given object, such as a mine's marker.
    pub stands_on: bool,
    /// It has places for militia.
    pub garrisons: bool,
    pub recruits: bool,
    pub supplies: bool,
    pub defends: bool,
    /// It has a construction part, as every building has.
    pub constructs: bool,
    /// It packs or unpacks.
    pub deploys: bool,
}

impl Purpose {
    fn of(thing: &defs::Thing) -> Purpose {
        let construction = thing.construction_component.as_ref();
        let needed = construction.and_then(|c| c.required_object_ids.as_ref());
        let stock = (thing.denizen_component.as_ref()).and_then(crate::airfields::airfield);
        Purpose {
            stands_on: needed.is_some_and(|id| named(id.as_str()).is_some()),
            garrisons: stock
                .is_some_and(|s| s.companies.iter().any(|c| c.offensive || c.defensive)),
            recruits: thing.recruit_component.is_some(),
            supplies: thing.supply_component.is_some(),
            defends: thing.defender_component.is_some(),
            constructs: construction.is_some(),
            deploys: thing.mobile_deployment_component.is_some(),
        }
    }
}

impl GameData {
    /// What each template's things are for, by template, for those that
    /// are for anything.
    pub fn purposes(&self) -> HashMap<Id, Purpose> {
        self.by_template(|t| Some(Purpose::of(t)).filter(|p| *p != Purpose::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_things_parts_say_what_its_for() {
        let of = |parts: &str| {
            let text = format!("[Thing]\n{{\n\tIDS = thing\n{parts}}}\n");
            Purpose::of(&crate::tests::read(&text, "Thing"))
        };
        assert_eq!(of(""), Purpose::default());
        let mine = of("[ConstructionComponent]\nrequired_object_ids = gold_mine\n");
        assert!(mine.constructs && mine.stands_on && !mine.garrisons);
        let bunker =
            of("[ConstructionComponent]\nrequired_object_ids = NULL\n[DefenderComponent]\n");
        assert!(bunker.constructs && bunker.defends && !bunker.stands_on);
        let truck = of("[MobileDeploymentComponent]\n[SupplyComponent]\n[RecruitComponent]\n");
        assert!(truck.deploys && truck.supplies && truck.recruits && !truck.constructs);
        let housing = |job: &str| {
            of(&format!(
                "[DenizenComponent]\n{{\n\t[Organization]\n\torganization_ids = company\n\
                 \tbehavior = {job}\n\n\t[Inventory]\n\tactor_ids = man\n\tcount = 2\n}}\n"
            ))
        };
        assert!(housing("WORKER + MILITIA_DEFENSIVE").garrisons);
        assert!(housing("MILITIA_OFFENSIVE").garrisons);
        assert!(!housing("WORKER").garrisons);
    }
}
