//! Companies: the organizations a Kohan II settlement recruits.

use std::collections::{HashMap, HashSet};

use crate::{GameData, Id, Layout, Requires, defs};

/// What a thing's `recruitable` says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recruitable {
    Yes,
    No,
    WithPrimary,
}

impl Recruitable {
    /// `default` where it says nothing, or something unknown.
    fn of(thing: &defs::Thing, default: Recruitable) -> Recruitable {
        match thing.recruitable.as_deref().map(str::to_ascii_lowercase) {
            Some(r) if r == "yes" => Recruitable::Yes,
            Some(r) if r == "no" => Recruitable::No,
            Some(r) if r == "with_primary" => Recruitable::WithPrimary,
            _ => default,
        }
    }
}

impl GameData {
    /// The company templates each settlement template can recruit, by the
    /// settlement's id, in the order they're defined: those recruitable
    /// whose every unit is one this kind of settlement could ever have the
    /// structures for. Whether a particular settlement has them yet is
    /// for the match to say.
    pub fn settlement_recruits(&self) -> HashMap<Id, Vec<Id>> {
        let definitions = self.definitions();
        // Companies may name their units by ids since renamed.
        let things = definitions.by_id(&self.translations());
        let layouts = self.layouts();
        let companies: Vec<(Id, Vec<Id>)> = (definitions.things.iter())
            .filter_map(|t| Some((t.id.clone(), company(&t.thing, &layouts, &things)?)))
            .collect();
        let requires = self.requirements();
        let upgrades = self.upgrades();
        (definitions.things.iter())
            .filter_map(|t| {
                let possible =
                    possible_structures(t.thing.settlement_component.as_ref()?, &upgrades);
                let list = (companies.iter())
                    .filter(|(_, units)| {
                        units.iter().all(|u| buildable(requires.get(u), &possible))
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                Some((t.id.clone(), list))
            })
            .collect()
    }

    /// The units a company designed at each settlement template can have,
    /// by the settlement's id: the recruitable elements this kind of
    /// settlement could ever have the structures for
    /// ([recruiting#editor-candidates]). Heroes aren't among them, as only
    /// a side's pool gives those.
    ///
    /// [recruiting#editor-candidates]: ../../../docs/spec/recruiting.toml
    pub fn settlement_units(&self) -> HashMap<Id, HashSet<Id>> {
        let definitions = self.definitions();
        let heroes: HashSet<Id> = self.heroes().into_iter().map(|h| h.id).collect();
        let units: Vec<&Id> = (definitions.things.iter())
            .filter(|t| element(&t.thing) && !heroes.contains(&t.id))
            .map(|t| &t.id)
            .collect();
        let requires = self.requirements();
        let upgrades = self.upgrades();
        (definitions.things.iter())
            .filter_map(|t| {
                let possible =
                    possible_structures(t.thing.settlement_component.as_ref()?, &upgrades);
                let units = (units.iter())
                    .filter(|u| buildable(requires.get(**u), &possible))
                    .map(|&u| u.clone())
                    .collect();
                Some((t.id.clone(), units))
            })
            .collect()
    }

    /// The layout a company designed at each settlement template starts
    /// from, by the settlement's id ([recruiting#editor-opens]).
    ///
    /// [recruiting#editor-opens]: ../../../docs/spec/recruiting.toml
    pub fn starting_layouts(&self) -> HashMap<Id, Layout> {
        let layouts = self.layouts();
        (self.definitions().things.iter())
            .filter_map(|t| {
                let settlement = t.thing.settlement_component.as_ref()?;
                let listed = crate::listed(settlement.default_layout_ids.as_deref());
                let first = listed.iter().find_map(|l| layouts.get(l))?;
                Some((t.id.clone(), first.clone()))
            })
            .collect()
    }

    /// The units that list something to build, such as settlers.
    pub fn builders(&self) -> HashSet<Id> {
        let builds = |t: &defs::Thing| {
            (t.builder_component.as_ref()).is_some_and(|b| !b.build_actor.is_empty())
        };
        (self.definitions().things.iter())
            .filter(|t| builds(&t.thing))
            .map(|t| t.id.clone())
            .collect()
    }

    /// The company templates each settlement template's favourites start
    /// as, by the settlement's id, those with a unit that builds first
    /// ([recruiting#default-layouts]).
    ///
    /// [recruiting#default-layouts]: ../../../docs/spec/recruiting.toml
    pub fn default_favourites(&self) -> HashMap<Id, Vec<Id>> {
        let definitions = self.definitions();
        let things = definitions.by_id(&self.translations());
        let layouts = self.layouts();
        let requires = self.requirements();
        let units: HashMap<Id, Vec<Id>> = (definitions.things.iter())
            .filter_map(|t| Some((t.id.clone(), company(&t.thing, &layouts, &things)?)))
            .collect();
        let builds = |u: &Id| things.get(u).is_some_and(|t| t.builder_component.is_some());
        let most = self.favourite_slots();
        (self.settlement_recruits().into_iter())
            .map(|(settlement, list)| (settlement, defaults(list, &units, &requires, builds, most)))
            .collect()
    }

    /// How many favourite designs a player keeps for each kind of
    /// settlement.
    pub fn favourite_slots(&self) -> usize {
        self.avar(|v| v.favorites_max).unwrap_or(20)
    }

    /// How many rows a player's favourite designs are shown in.
    pub fn favourite_rows(&self) -> usize {
        self.avar(|v| v.favorites_rows).unwrap_or(2).max(1)
    }

    /// The archive path of the picture of each property that says what part
    /// a unit plays, by the property's id ([recruiting#favourite-icon]).
    ///
    /// [recruiting#favourite-icon]: ../../../docs/spec/recruiting.toml
    pub fn role_glyphs(&self) -> HashMap<Id, String> {
        self.property_effects(|p| {
            let glyph = p.role_glyph.as_deref().filter(|_| p.is_role_property)?;
            crate::ui_path(glyph)
        })
    }

    /// What the game calls each property that says what part a unit plays,
    /// by the property's id.
    pub fn role_names(&self) -> HashMap<Id, String> {
        let strings = self.strings();
        self.property_effects(|p| {
            let name = p.name.as_deref().filter(|_| p.is_role_property)?;
            crate::strings::localized(&strings, Some(name))
        })
    }

    /// The company templates that can be recruited, whichever settlements
    /// could have their units.
    pub fn company_templates(&self) -> HashSet<Id> {
        let definitions = self.definitions();
        let things = definitions.by_id(&self.translations());
        let layouts = self.layouts();
        (definitions.things.iter())
            .filter(|t| company(&t.thing, &layouts, &things).is_some())
            .map(|t| t.id.clone())
            .collect()
    }
}

/// The first `most` of `list`'s companies, whose units `units` has, with
/// every unit needing a structure and no property, those with a unit that
/// `builds` first.
fn defaults(
    list: Vec<Id>,
    units: &HashMap<Id, Vec<Id>>,
    requires: &HashMap<Id, Requires>,
    builds: impl Fn(&Id) -> bool,
    most: usize,
) -> Vec<Id> {
    let of = |c: &Id| units.get(c).map_or(&[][..], Vec::as_slice);
    let plain = |u: &Id| {
        (requires.get(u)).is_some_and(|r| !r.structures.is_empty() && r.properties.is_empty())
    };
    let (mut out, rest): (Vec<Id>, Vec<Id>) = (list.into_iter())
        .filter(|c| of(c).iter().all(plain))
        .partition(|c| of(c).iter().any(&builds));
    out.extend(rest);
    out.truncate(most);
    out
}

/// Whether `thing` is an element that can be recruited, as units are unless
/// they say otherwise.
fn element(thing: &defs::Thing) -> bool {
    thing.element_component.is_some() && Recruitable::of(thing, Recruitable::Yes) != Recruitable::No
}

/// The units of `thing`'s design, for a company template that can be
/// recruited: an organization recruitable by its `recruitable` (by default
/// when its layout has a primary slot), whose every unit is a recruitable
/// element.
fn company(
    thing: &defs::Thing,
    layouts: &HashMap<Id, Layout>,
    things: &HashMap<Id, &defs::Thing>,
) -> Option<Vec<Id>> {
    let o = thing.organization_component.as_ref()?;
    let layout = layouts.get(o.layout_ids.as_ref()?)?;
    let recruitable = match Recruitable::of(thing, Recruitable::WithPrimary) {
        Recruitable::Yes => true,
        Recruitable::No => false,
        Recruitable::WithPrimary => layout.primary.is_some(),
    };
    if !recruitable {
        return None;
    }
    let units: Vec<Id> = o.slot.iter().filter_map(|s| s.unit().cloned()).collect();
    let known = |u: &Id| things.get(u).is_some_and(|t| element(t));
    (!units.is_empty() && units.iter().all(known)).then_some(units)
}

/// Every structure a settlement could ever have: its centres at every
/// level, the structures it can build, and what those upgrade into.
pub(crate) fn possible_structures(
    settlement: &defs::SettlementComponent,
    upgrades: &HashMap<Id, Vec<Id>>,
) -> HashSet<Id> {
    let centres = crate::settlements::centres(settlement);
    let available = (settlement.available_structures.iter())
        .flat_map(|a| &a.structure)
        .filter_map(|s| s.structure_ids.clone());
    (centres.into_iter().chain(available))
        .flat_map(|s| crate::recruiting::meeting(&s, |s| vec![s.clone()], upgrades))
        .collect()
}

/// Whether every structure a unit requires is among `possible`, by any of
/// the ids it goes by. A unit with none passes everywhere.
fn buildable(requires: Option<&Requires>, possible: &HashSet<Id>) -> bool {
    requires.is_none_or(|r| {
        let found = |ids: &Vec<Id>| ids.iter().any(|id| possible.contains(id));
        r.structures.iter().all(found)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(text: &str) -> defs::Thing {
        let parsed = tgi::parse(text);
        let files = [("units/test.tgi".to_string(), parsed)];
        let files = crate::scoped(&files);
        files[0].read::<defs::Thing>("Thing").next().unwrap()
    }

    fn layout(primary: Option<usize>) -> Layout {
        Layout {
            formations: Vec::new(),
            default: 0,
            combat: None,
            retreat: None,
            primary,
            locked: Vec::new(),
            required: Vec::new(),
            kinds: Vec::new(),
            names: Vec::new(),
            broken: Default::default(),
            broken_types: Vec::new(),
        }
    }

    #[test]
    fn a_company_is_recruitable_with_a_captain_unless_it_says_otherwise() {
        let unit = thing("[Thing]\n{\n\tids = pikeman\n\t[ElementComponent]\n}\n");
        let id = Id::from("pikeman");
        let things = HashMap::from([(id.clone(), &unit)]);
        let layouts = HashMap::from([
            (Id::from("captained"), layout(Some(1))),
            (Id::from("leaderless"), layout(None)),
        ]);
        let company_of = |text: &str| company(&thing(text), &layouts, &things);
        let body = "\t[OrganizationComponent]\n\t{\n\t\tlayout_IDS = LAYOUT\n\
                    \t\t[Slot]\n\t\telement_IDS = pikeman\n\t\t[Slot]\n\t\telement_IDS = null\n\t}\n";
        let with = |layout: &str, extra: &str| {
            format!(
                "[Thing]\n{{\n\tids = c\n{extra}{}}}\n",
                body.replace("LAYOUT", layout)
            )
        };
        assert_eq!(company_of(&with("captained", "")), Some(vec![id.clone()]));
        assert_eq!(company_of(&with("leaderless", "")), None);
        assert_eq!(company_of(&with("captained", "\trecruitable = no\n")), None);
        let yes = with("leaderless", "\trecruitable = YES\n");
        assert_eq!(company_of(&yes), Some(vec![id]));
    }

    #[test]
    fn default_favourites_need_structures_alone_and_put_builders_first() {
        let ids = |ids: &[&str]| ids.iter().map(|&i| Id::from(i)).collect::<Vec<_>>();
        let units = HashMap::from([
            (Id::from("bowmen"), ids(&["bowman", "captain"])),
            (Id::from("knights"), ids(&["knight", "captain"])),
            (Id::from("engineers"), ids(&["bowman", "engineer"])),
            (Id::from("pikemen"), ids(&["pikeman"])),
            (Id::from("heroes"), ids(&["bowman", "hero"])),
        ]);
        let needs = |structures: &[&str], properties: &[&str]| Requires {
            structures: structures.iter().map(|s| ids(&[s])).collect(),
            properties: ids(properties),
            hide: true,
        };
        // Needing a property rules a company out, and so does a unit that
        // needs nothing at all.
        let requires = HashMap::from([
            (Id::from("bowman"), needs(&["woodmill"], &[])),
            (Id::from("knight"), needs(&["stable"], &["chivalry"])),
            (Id::from("captain"), needs(&["village"], &[])),
            (Id::from("engineer"), needs(&["village"], &[])),
            (Id::from("pikeman"), needs(&["blacksmith"], &[])),
        ]);
        let list = ids(&["heroes", "bowmen", "knights", "engineers", "pikemen"]);
        let builds = |u: &Id| u.as_str() == "engineer";
        let of = |most| defaults(list.clone(), &units, &requires, builds, most);
        assert_eq!(of(20), ids(&["engineers", "bowmen", "pikemen"]));
        assert_eq!(of(2), ids(&["engineers", "bowmen"]));
    }

    #[test]
    fn a_companys_unit_of_none_as_written_is_an_empty_slot() {
        let unit = thing("[Thing]\n{\n\tids = pikeman\n\t[ElementComponent]\n}\n");
        let id = Id::from("pikeman");
        let layouts = HashMap::from([(Id::from("l"), layout(Some(0)))]);
        let company_with = |second: &str, things: &HashMap<Id, &defs::Thing>| {
            let text = format!(
                "[Thing]\n{{\n\tids = c\n\t[OrganizationComponent]\n\t{{\n\t\tlayout_IDS = l\n\
                 \t\t[Slot]\n\t\telement_IDS = pikeman\n\t\t[Slot]\n\t\telement_IDS = {second}\n\t}}\n}}\n"
            );
            company(&thing(&text), &layouts, things)
        };
        let mut things = HashMap::from([(id.clone(), &unit)]);
        assert_eq!(company_with("none", &things), Some(vec![id.clone()]));
        assert_eq!(company_with("None", &things), None);
        let none = Id::from("none");
        things.insert(none.clone(), &unit);
        assert_eq!(company_with("none", &things), Some(vec![id.clone()]));
        assert_eq!(company_with("NONE", &things), Some(vec![id, none]));
    }

    #[test]
    fn a_company_of_what_isnt_a_recruitable_element_isnt_recruitable() {
        let layouts = HashMap::from([(Id::from("l"), layout(Some(0)))]);
        let doodad = thing("[Thing]\n{\n\tids = doodad\n}\n");
        let hidden =
            thing("[Thing]\n{\n\tids = hidden\n\trecruitable = NO\n\t[ElementComponent]\n}\n");
        let (d, h) = (Id::from("doodad"), Id::from("hidden"));
        let things = HashMap::from([(d, &doodad), (h, &hidden)]);
        for unit in ["doodad", "hidden", "missing"] {
            let text = format!(
                "[Thing]\n{{\n\tids = c\n\t[OrganizationComponent]\n\t{{\n\t\tlayout_IDS = l\n\
                 \t\t[Slot]\n\t\telement_IDS = {unit}\n\t}}\n}}\n"
            );
            assert_eq!(company(&thing(&text), &layouts, &things), None, "{unit}");
        }
    }

    #[test]
    fn a_settlement_could_have_its_centres_its_structures_and_their_upgrades() {
        let settlement = thing(
            "[Thing]\n{\n\tids = s\n\t[SettlementComponent]\n\t{\n\
             \t\t[AvailableStructures]\n\t\t{\n\t\t\t[Structure]\n\t\t\tstructure_ids = woodmill\n\t\t}\n\
             \t\t[Levels]\n\t\t{\n\t\t\t[Level]\n\t\t\tsettlement_center_ids = village\n\t\t}\n\t}\n}\n",
        );
        let ids = |ids: &[&str]| ids.iter().map(|&i| Id::from(i)).collect::<Vec<_>>();
        let upgrades = HashMap::from([
            (Id::from("village"), ids(&["town"])),
            (Id::from("town"), ids(&["city"])),
            (Id::from("woodmill"), ids(&["sawmill", "woodexport"])),
        ]);
        let found =
            possible_structures(settlement.settlement_component.as_ref().unwrap(), &upgrades);
        let want: HashSet<Id> = ids(&[
            "village",
            "town",
            "city",
            "woodmill",
            "sawmill",
            "woodexport",
        ])
        .into_iter()
        .collect();
        assert_eq!(found, want);
        let needs = |groups: &[&[&str]]| Requires {
            structures: groups.iter().map(|g| ids(g)).collect(),
            properties: Vec::new(),
            hide: true,
        };
        assert!(buildable(None, &found));
        assert!(buildable(Some(&needs(&[&["sawmill"], &["town"]])), &found));
        assert!(buildable(Some(&needs(&[&["renamed", "city"]])), &found));
        assert!(!buildable(Some(&needs(&[&["town"], &["orc_pit"]])), &found));
    }
}
