//! The scoring statistics (`[Statistic]` in `Scoring/`), which the score
//! screen shows and computer players' moods are filtered by, and what each
//! template's things count as among them.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;

use crate::strings::said;
use crate::{GameData, Id, Strings, defs, named, scoped};

/// A statistic as its block holds it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct StatisticBlock {
    ids: Option<Id>,
    name: Option<String>,
    display_type: Option<String>,
    /// What it measures, set by the template it's made from.
    stat_type: Option<String>,
    resource_ids: Option<Id>,
    /// What a score adds up.
    #[serde(rename = "statistic")]
    terms: Vec<TermBlock>,
}

/// One of the statistics a score adds up.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TermBlock {
    stat_ids: Option<Id>,
    factor: Option<f32>,
}

/// A tab of the score screen as its block holds it.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct TabBlock {
    ids: Option<Id>,
    name: Option<String>,
    default_graphed_stat: Option<Id>,
    #[serde(rename = "statistic")]
    statistics: Vec<TermBlock>,
}

/// Which tabs the score screen has, as its block holds them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct PanelBlock {
    default_tab: Option<Id>,
    #[serde(rename = "tab")]
    tabs: Vec<ListedTab>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ListedTab {
    tab_ids: Option<Id>,
}

/// A tab of the score screen: the statistics it has a column for, in
/// order ([scoring#score-tabs]).
///
/// [scoring#score-tabs]: ../../../docs/spec/scoring.toml
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreTab {
    pub name: String,
    pub columns: Vec<ScoreColumn>,
}

/// A statistic as the score screen heads and writes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ScoreColumn {
    pub ids: Id,
    pub name: String,
    pub shown: ShownAs,
}

/// How the score screen writes a statistic's value
/// ([scoring#score-values]).
///
/// [scoring#score-values]: ../../../docs/spec/scoring.toml
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShownAs {
    /// A whole number, rounded down.
    Whole,
    /// A whole number, rounded to the nearest.
    Rounded,
    /// The name of a favourite.
    Name,
}

/// What a statistic measures.
#[derive(Debug, Clone, PartialEq)]
pub enum Statistic {
    /// A count, held now or added up as play goes.
    Count(Count),
    /// A favourite, with no number.
    Favorite(Favorite),
    /// The total of a resource produced since play began.
    Production(Id),
    /// A resource's net amount a minute.
    Rate(Id),
    /// A weighted sum of other statistics.
    Score(Score),
}

/// What a side has the highest tally of, by what's tallied
/// ([scoring#favourite-tallies]).
///
/// [scoring#favourite-tallies]: ../../../docs/spec/scoring.toml
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Favorite {
    Unit,
    Hero,
    Building,
    Enemy,
    Organization,
}

impl Favorite {
    /// The favourite the data calls `id`, in any case.
    fn named(id: &Id) -> Option<Favorite> {
        Some(match id.as_str().to_ascii_uppercase().as_str() {
            "FAVORITE_UNIT" => Favorite::Unit,
            "FAVORITE_HERO" => Favorite::Hero,
            "FAVORITE_BUILDING" => Favorite::Building,
            "FAVORITE_ENEMY" => Favorite::Enemy,
            "FAVORITE_ORGANIZATION" => Favorite::Organization,
            _ => return None,
        })
    }
}

/// A score: each statistic it adds up, with what it's multiplied by.
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    pub ids: Id,
    pub terms: Vec<(Statistic, f32)>,
}

/// Makes the enum of the game's own counts and what finds one by its id.
macro_rules! counts {
    ($($variant:ident = $id:literal),* $(,)?) => {
        /// One of the game's own counts ([scoring#fixed-counts]).
        ///
        /// [scoring#fixed-counts]: ../../../docs/spec/scoring.toml
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Count { $($variant),* }

        impl Count {
            /// Every count, in the game's fixed order.
            pub const ALL: &[Count] = &[$(Count::$variant),*];

            /// The count the data calls `id`, in any case.
            pub fn named(id: &Id) -> Option<Count> {
                $(if id.as_str().eq_ignore_ascii_case($id) {
                    return Some(Count::$variant);
                })*
                None
            }
        }
    };
}

counts! {
    TributeGiven = "TRIBUTE_GIVEN",
    TributeReceived = "TRIBUTE_RECEIVED",
    TechsResearched = "TECHS_RESEARCHED",
    OrganizationsRecruited = "ORGANIZATIONS_RECRUITED",
    OrganizationsKilled = "ORGANIZATIONS_KILLED",
    OrganizationsLost = "ORGANIZATIONS_LOST",
    OrganizationXpTotalEarned = "ORGANIZATION_XP_TOTAL_EARNED",
    OrganizationXpMax = "ORGANIZATION_XP_MAX",
    UnitsProduced = "UNITS_PRODUCED",
    UnitsKilled = "UNITS_KILLED",
    UnitsLost = "UNITS_LOST",
    TechUnitsProduced = "TECH_UNITS_PRODUCED",
    TechUnitsKilled = "TECH_UNITS_KILLED",
    TechUnitsLost = "TECH_UNITS_LOST",
    HeroesProduced = "HEROES_PRODUCED",
    HeroesKilled = "HEROES_KILLED",
    HeroesLost = "HEROES_LOST",
    HeroXpTotalEarned = "HERO_XP_TOTAL_EARNED",
    HeroXpMax = "HERO_XP_MAX",
    StructuresBuilt = "STRUCTURES_BUILT",
    StructuresUpgraded = "STRUCTURES_UPGRADED",
    StructuresKilled = "STRUCTURES_KILLED",
    StructuresLost = "STRUCTURES_LOST",
    SettlementsBuilt = "SETTLEMENTS_BUILT",
    SettlementsUpgraded = "SETTLEMENTS_UPGRADED",
    SettlementsCaptured = "SETTLEMENTS_CAPTURED",
    SettlementsSurrendered = "SETTLEMENTS_SURRENDERED",
    TechBuildingsBuilt = "TECH_BUILDINGS_BUILT",
    TechBuildingsCaptured = "TECH_BUILDINGS_CAPTURED",
    TechBuildingsSurrendered = "TECH_BUILDINGS_SURRENDERED",
    TechBuildingsKilled = "TECH_BUILDINGS_KILLED",
    TechBuildingsLost = "TECH_BUILDINGS_LOST",
    TechBuildingsPossessionTime = "TECH_BUILDINGS_POSSESSION_TIME",
    TechBuildingsMaxOwned = "TECH_BUILDINGS_MAX_OWNED",
    DefenseBuildingsBuilt = "DEFENSE_BUILDINGS_BUILT",
    DefenseBuildingsUpgraded = "DEFENSE_BUILDINGS_UPGRADED",
    DefenseBuildingsKilled = "DEFENSE_BUILDINGS_KILLED",
    DefenseBuildingsLost = "DEFENSE_BUILDINGS_LOST",
    ResourceBuildingsBuilt = "RESOURCE_BUILDINGS_BUILT",
    ResourceBuildingsUpgraded = "RESOURCE_BUILDINGS_UPGRADED",
    ResourceBuildingsKilled = "RESOURCE_BUILDINGS_KILLED",
    ResourceBuildingsLost = "RESOURCE_BUILDINGS_LOST",
    CitiesCaptured = "CITIES_CAPTURED",
    CitiesSurrendered = "CITIES_SURRENDERED",
    ExperienceGained = "EXPERIENCE_GAINED",
    ExperienceSpent = "EXPERIENCE_SPENT",
    FactionAbilitiesUsed = "FACTION_ABILITIES_USED",
    OrganizationsOwned = "ORGANIZATIONS_OWNED",
    StructuresOwned = "STRUCTURES_OWNED",
    StructureUpgradesOwned = "STRUCTURE_UPGRADES_OWNED",
    SettlementsOwned = "SETTLEMENTS_OWNED",
    SettlementLevelsOwned = "SETTLEMENT_LEVELS_OWNED",
    TechBuildingsOwned = "TECH_BUILDINGS_OWNED",
    BuildingsOwned = "BUILDINGS_OWNED",
    BuildingUpgradesOwned = "BUILDING_UPGRADES_OWNED",
    CitiesOwned = "CITIES_OWNED",
    HeroInventorySize = "HERO_INVENTORY_SIZE",
}

/// What a template's things count as in the statistics: each that's set
/// ([scoring#what-a-thing-counts-as]).
///
/// [scoring#what-a-thing-counts-as]: ../../../docs/spec/scoring.toml
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CountedAs {
    pub organization: bool,
    pub unit: bool,
    /// A unit that needs some property to be recruited.
    pub tech_unit: bool,
    /// A unit that earns experience of its own.
    pub hero: bool,
    pub building: Option<BuildingKind>,
    /// Whether it's what another building is upgraded into.
    pub upgrade: bool,
    pub wall: bool,
    /// Whether it's a city's centre, which claims a zone: the buildings
    /// round it have a city part too, with none
    /// ([buildings#city-centre-zone]).
    ///
    /// [buildings#city-centre-zone]: ../../../docs/spec/buildings.toml
    pub city: bool,
}

/// The kind of building a building counts as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingKind {
    /// One that belongs to a settlement.
    Structure,
    /// One that offers technologies.
    Tech,
    /// One that has to stand on a given object.
    Resource,
    /// One that houses what defends it.
    Defense,
    Other,
}

impl CountedAs {
    /// What `thing` counts as, given whether it's one of the structures
    /// settlements have and whether it's an upgrade.
    fn of(thing: &defs::Thing, structure: bool, upgrade: bool) -> CountedAs {
        let hq = thing.hq_component.is_some();
        let element = thing.element_component.as_ref().filter(|_| !hq);
        let needs = |e: &defs::ElementComponent| {
            (e.required_properties.as_deref()).is_some_and(|p| named(p).is_some())
        };
        let offers = |s: &defs::StructureComponent| !s.technology_property.is_empty();
        let construction = thing.construction_component.as_ref();
        let stands_on = |c: &defs::ConstructionComponent| {
            (c.required_object_ids.as_ref()).is_some_and(|id| named(id.as_str()).is_some())
        };
        let city = thing.city_component.as_ref();
        let building = match thing.structure_component.as_ref() {
            Some(_) if structure => Some(BuildingKind::Structure),
            _ if construction.is_none() => None,
            Some(s) if offers(s) => Some(BuildingKind::Tech),
            _ if construction.is_some_and(stands_on) => Some(BuildingKind::Resource),
            _ if thing.denizen_component.is_some() => Some(BuildingKind::Defense),
            _ => Some(BuildingKind::Other),
        };
        CountedAs {
            organization: thing.organization_component.is_some() && !hq,
            unit: element.is_some(),
            tech_unit: element.is_some_and(needs),
            hero: element.is_some() && thing.experience_component.is_some(),
            building,
            upgrade,
            wall: thing.wall_component.is_some(),
            city: city.is_some_and(|c| c.zone_radius.is_some_and(|r| r > 0.0)),
        }
    }
}

/// The statistics `blocks` define, in order, a score adding up only those
/// before it and the game's own counts.
fn statistics(blocks: Vec<StatisticBlock>) -> Vec<(Id, Statistic)> {
    let mut out: Vec<(Id, Statistic)> = Vec::new();
    for block in blocks {
        let Some(id) = block.ids.clone() else {
            continue;
        };
        match statistic(&id, block, &out) {
            Ok(statistic) => out.push((id, statistic)),
            Err(why) => log::error!("statistic {id} {why}"),
        }
    }
    out
}

fn statistic(
    id: &Id,
    block: StatisticBlock,
    before: &[(Id, Statistic)],
) -> Result<Statistic, String> {
    let resource = block.resource_ids.ok_or("names no resource".to_string());
    let kind = block.stat_type.as_deref().unwrap_or("VARIABLE");
    Ok(match kind.to_ascii_uppercase().as_str() {
        "VARIABLE" => Statistic::Count(Count::named(id).ok_or("is no count the game keeps")?),
        "FAVORITE" => {
            Statistic::Favorite(Favorite::named(id).ok_or("is no favourite the game keeps")?)
        }
        "PRODUCTION" => Statistic::Production(resource?),
        "RATE" => Statistic::Rate(resource?),
        "SCORE" => {
            let mut terms = Vec::new();
            for term in block.terms {
                let of = term.stat_ids.ok_or("adds up a statistic with no name")?;
                let defined = before.iter().find(|(id, _)| *id == of);
                // A count needn't be defined to be added up.
                let found = (defined.map(|(_, s)| s.clone()))
                    .or_else(|| Count::named(&of).map(Statistic::Count));
                match found {
                    None => return Err(format!("adds up {of}, which isn't defined before it")),
                    Some(Statistic::Favorite(_)) => {
                        return Err(format!("adds up {of}, which has no number"));
                    }
                    Some(statistic) => terms.push((statistic, term.factor.unwrap_or(1.0))),
                }
            }
            if terms.is_empty() {
                return Err("adds up nothing".to_string());
            }
            Statistic::Score(Score {
                ids: id.clone(),
                terms,
            })
        }
        _ => return Err(format!("is of no kind there is: {kind}")),
    })
}

/// The tabs `panel` lists, its default first, each with the columns its
/// block in `tabs` gives it, headed as `blocks` name them.
fn score_tabs(
    panel: PanelBlock,
    tabs: &[TabBlock],
    blocks: &[StatisticBlock],
    strings: &Strings,
) -> Vec<ScoreTab> {
    let column = |id: &Id| {
        let found = blocks.iter().find(|b| b.ids.as_ref() == Some(id));
        if found.is_none() {
            log::error!("the score screen shows {id}, which isn't defined");
        }
        let block = found?;
        let shown = match block.display_type.as_deref() {
            Some(t) if t.eq_ignore_ascii_case("FIXED") => ShownAs::Rounded,
            Some(t) if t.eq_ignore_ascii_case("STRING") => ShownAs::Name,
            _ => ShownAs::Whole,
        };
        Some(ScoreColumn {
            ids: id.clone(),
            name: said(strings, block.name.as_deref()),
            shown,
        })
    };
    let listed = panel.tabs.into_iter().filter_map(|t| t.tab_ids);
    (panel.default_tab.into_iter().chain(listed))
        .filter_map(|id| {
            let found = tabs.iter().find(|t| t.ids.as_ref() == Some(&id));
            if found.is_none() {
                log::error!("the score screen has no tab {id}");
            }
            let tab = found?;
            let rest = tab.statistics.iter().filter_map(|s| s.stat_ids.as_ref());
            Some(ScoreTab {
                name: said(strings, tab.name.as_deref()),
                columns: (tab.default_graphed_stat.iter().chain(rest))
                    .filter_map(column)
                    .collect(),
            })
        })
        .collect()
}

/// Whether the archive file `n` says what's scored.
fn scores(n: &str) -> bool {
    n.starts_with("scoring/") || n.starts_with("templates/template_scoring")
}

impl GameData {
    /// The scoring statistics, by id, in the order they're defined.
    pub fn statistics(&self) -> Vec<(Id, Statistic)> {
        statistics(self.read_all(scores, "Statistic"))
    }

    /// The score screen's tabs, in order.
    pub fn score_tabs(&self) -> Vec<ScoreTab> {
        let files = self.parse_tgis(scores);
        let files = scoped(&files);
        // The last defined, should there be more than one.
        let Some(panel) = files.iter().flat_map(|f| f.read("ScoringPanel")).last() else {
            return Vec::new();
        };
        let tabs: Vec<TabBlock> = files.iter().flat_map(|f| f.read("ScoringTab")).collect();
        let blocks: Vec<StatisticBlock> = files.iter().flat_map(|f| f.read("Statistic")).collect();
        score_tabs(panel, &tabs, &blocks, &self.strings())
    }

    /// What each template's things count as in the statistics, by template,
    /// for those that count as anything.
    pub fn counted_as(&self) -> HashMap<Id, CountedAs> {
        let upgrades = self.upgrades();
        let upgraded: HashSet<&Id> = upgrades.values().flatten().collect();
        let structures: HashSet<Id> = (self.definitions().things.iter())
            .filter_map(|t| t.thing.settlement_component.as_ref())
            .flat_map(|s| crate::companies::possible_structures(s, &upgrades))
            .collect();
        self.by_template(|t| {
            let is = |ids: &dyn Fn(&Id) -> bool| t.ids.as_ref().is_some_and(ids);
            let structure = is(&|id| structures.contains(id));
            let counted = CountedAs::of(t, structure, is(&|id| upgraded.contains(id)));
            (counted != CountedAs::default()).then_some(counted)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATES: &str = "[template Statistic]\n{\n\tstring ids\n\tstring stat_type = VARIABLE\n}\n\
        [template ResourceRateStatistic inherit = Statistic]\n{\n\tstat_type = RATE\n\tstring resource_ids\n}\n\
        [template ScoreStatistic inherit = Statistic]\n{\n\tstat_type = SCORE\n\t[list Statistic]\n\tstring stat_ids\n\tfixed factor = 1\n}\n";

    fn read(text: &str) -> Vec<(Id, Statistic)> {
        statistics(crate::tests::read_all(
            &format!("{TEMPLATES}{text}"),
            "Statistic",
        ))
    }

    #[test]
    fn a_statistic_is_what_its_template_makes_it() {
        let stats = read(
            "[Statistic template = Statistic]\n{\n\tids = UNITS_KILLED\n}\n\
            [Statistic template = ResourceRateStatistic]\n{\n\tids = gold_rate\n\tresource_ids = gold\n}\n",
        );
        let killed = Statistic::Count(Count::UnitsKilled);
        assert_eq!(
            stats,
            [
                (Id::from("UNITS_KILLED"), killed),
                (Id::from("gold_rate"), Statistic::Rate(Id::from("gold")))
            ]
        );
    }

    #[test]
    fn a_favourite_is_one_of_the_games_own_and_no_part_of_a_score() {
        // `scoring#statistic-kinds`, `scoring#score`
        let favourite =
            |id: &str| format!("[Statistic]\n{{\n\tids = {id}\n\tstat_type = FAVORITE\n}}\n");
        let text = [
            favourite("FAVORITE_ENEMY"),
            favourite("FAVORITE_COLOUR"),
            "[Statistic template = ScoreStatistic]\n{\n\tids = fondness\n\
                \t[Statistic]\n\tstat_ids = FAVORITE_ENEMY\n}\n"
                .to_string(),
        ];
        let enemy = Statistic::Favorite(Favorite::Enemy);
        assert_eq!(read(&text.concat()), [(Id::from("FAVORITE_ENEMY"), enemy)]);
    }

    #[test]
    fn a_score_adds_up_counts_and_the_statistics_before_it() {
        let score = |id: &str, of: &str, factor: &str| {
            format!(
                "[Statistic template = ScoreStatistic]\n{{\n\tids = {id}\n\
                \t[Statistic]\n\tstat_ids = {of}\n{factor}}}\n"
            )
        };
        let text = [
            score("early", "military", ""),
            score("military", "UNITS_KILLED", "\tfactor = 2.5\n"),
            score("overall", "military", ""),
        ];
        let military = Statistic::Score(Score {
            ids: "military".into(),
            terms: vec![(Statistic::Count(Count::UnitsKilled), 2.5)],
        });
        let overall = Statistic::Score(Score {
            ids: "overall".into(),
            terms: vec![(military.clone(), 1.0)],
        });
        // One naming a score defined after it is refused.
        let expected = [("military", military), ("overall", overall)];
        assert_eq!(
            read(&text.concat()),
            expected.map(|(id, s)| (Id::from(id), s))
        );
    }

    #[test]
    fn the_score_screen_has_the_panels_tabs_with_the_graphed_statistic_first() {
        // `scoring#score-tabs`, `scoring#score-columns`
        let text = "[Statistic]\n{\n\tids = kills\n\tname = \"Kills\"\n}\n\
            [Statistic]\n{\n\tids = score\n\tname = \"#Score\"\n\tdisplay_type = FIXED\n}\n\
            [Statistic]\n{\n\tids = best\n\tname = \"Best\"\n\tdisplay_type = STRING\n}\n\
            [ScoringTab]\n{\n\tids = first\n\tname = \"First\"\n\tdefault_graphed_stat = best\n}\n\
            [ScoringTab]\n{\n\tids = main\n\tname = \"Main\"\n\tdefault_graphed_stat = score\n\
            \t[Statistic]\n\tstat_ids = kills\n\t[Statistic]\n\tstat_ids = missing\n}\n\
            [ScoringTab]\n{\n\tids = unlisted\n\tdefault_graphed_stat = kills\n}\n\
            [ScoringPanel]\n{\n\tdefault_tab = main\n\t[Tab]\n\ttab_ids = first\n}\n";
        fn all<T: serde::de::DeserializeOwned + 'static>(text: &str, kind: &str) -> Vec<T> {
            crate::tests::read_all(text, kind)
        }
        let mut strings = Strings::default();
        strings.insert("score", "Overall".to_string());
        let panel = all(text, "ScoringPanel").remove(0);
        let tabs = score_tabs(
            panel,
            &all(text, "ScoringTab"),
            &all(text, "Statistic"),
            &strings,
        );
        let column = |ids: &str, name: &str, shown| ScoreColumn {
            ids: ids.into(),
            name: name.into(),
            shown,
        };
        let main = ScoreTab {
            name: "Main".into(),
            columns: vec![
                column("score", "Overall", ShownAs::Rounded),
                column("kills", "Kills", ShownAs::Whole),
            ],
        };
        let first = ScoreTab {
            name: "First".into(),
            columns: vec![column("best", "Best", ShownAs::Name)],
        };
        assert_eq!(tabs, [main, first]);
    }

    #[test]
    fn a_thing_counts_as_what_its_components_make_it() {
        let of = |components: &str, structure: bool| {
            let text = format!("[Thing]\n{{\n\tIDS = thing\n{components}}}\n");
            CountedAs::of(&crate::tests::read(&text, "Thing"), structure, false)
        };
        let regiment = of("[OrganizationComponent]\n", false);
        assert!(regiment.organization && !regiment.unit);
        let hq = of("[OrganizationComponent]\n[HQComponent]\n", false);
        assert_eq!(hq, CountedAs::default());
        let tank = of("[ElementComponent]\nrequired_properties = armor\n", false);
        assert!(tank.unit && tank.tech_unit && !tank.hero);
        let hero = of("[ElementComponent]\n[ExperienceComponent]\n", false);
        assert!(hero.unit && hero.hero && !hero.tech_unit);
        let kind = |components: &str, structure| of(components, structure).building;
        let bunker = "[ConstructionComponent]\nrequired_object_ids = NULL\n[DenizenComponent]\n";
        assert_eq!(kind(bunker, false), Some(BuildingKind::Defense));
        let depot = "[ConstructionComponent]\n";
        assert_eq!(kind(depot, false), Some(BuildingKind::Other));
        let mine = "[ConstructionComponent]\nrequired_object_ids = gold_mine\n";
        assert_eq!(kind(mine, false), Some(BuildingKind::Resource));
        let wall = "[ConstructionComponent]\n[StructureComponent]\n";
        assert_eq!(kind(wall, true), Some(BuildingKind::Structure));
        assert_eq!(kind(wall, false), Some(BuildingKind::Other));
        assert_eq!(kind("", false), None);
        assert!(of("[ConstructionComponent]\n[WallComponent]\n", false).wall);
        assert!(!of(depot, false).wall);
        let town = |radius: u32| {
            let city = format!("{depot}[CityComponent]\nzone_radius = {radius}\n");
            of(&city, false)
        };
        assert!(town(42).city && !town(0).city);
        assert_eq!(town(0).building, Some(BuildingKind::Other));
    }
}
