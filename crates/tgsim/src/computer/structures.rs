//! What a computer player puts up in its settlements: "Settlement
//! templates" and "Settlement structures" in
//! `docs/spec/computer-players.toml`.

use std::collections::HashMap;

use tgdata::sai::{BuildItem, Ego, SettlementTemplate};
use tgdata::{Id, ZoneRules};
use tgmap::Layout;

use super::flares::mend_on;
use super::money::Purse;
use super::picture::Picture;
use super::planner::{Goal, Key, Planner, Work, within};
use super::{economy, liking};
use crate::{Command, Piece, World};

/// What it keeps of its settlements from think to think, by their ids.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// The template each follows.
    templates: HashMap<u32, SettlementTemplate>,
    /// Each one's layout, moved on by the places looked for in it. The
    /// match's own copy is only moved on by orders.
    layouts: HashMap<u32, Layout>,
    /// What making room is worth in each that needs it this think.
    room: HashMap<u32, Room>,
}

/// What making room in a settlement for the first item its template lacks
/// adds to the goals that would.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Room {
    /// To each of its centre's upgrades.
    pub upgrade: f32,
    /// To getting rid of each thing the template doesn't list.
    pub clear: f32,
}

impl Memory {
    /// The template the settlement of id `id` follows.
    pub fn followed(&self, id: u32) -> Option<&SettlementTemplate> {
        self.templates.get(&id)
    }

    /// What making room in the settlement at `s` is worth, if it needs it.
    pub fn room(&self, world: &World, s: usize) -> Option<Room> {
        self.room.get(&world.settlements[s].id).copied()
    }

    /// What getting rid of the building at `b` gains for the room it makes
    /// in its settlement ([computer-players#settlement-needs-room]).
    ///
    /// [computer-players#settlement-needs-room]: ../../../../docs/spec/computer-players.toml
    pub fn clearing(&self, world: &World, b: usize) -> f32 {
        let Some(s) = world.home_settlement(b) else {
            return 0.0;
        };
        let template = &world.buildings[b].template;
        let zones = &world.rules.zones;
        let centre = world.centre_of(s);
        let upgrading = centre.is_some_and(|c| world.buildings[c].upgrading.is_some());
        let kept = (self.followed(world.settlements[s].id))
            .is_none_or(|t| items(t).any(|(_, item)| zones.becomes(template, item)));
        match self.room(world, s) {
            Some(room) if !kept && !upgrading && centre != Some(b) => room.clear,
            _ => 0.0,
        }
    }
}

/// Its settlements, by index into [`World::settlements`].
fn settlements(picture: &Picture) -> Vec<usize> {
    (picture.buildings.iter())
        .filter_map(|&b| picture.world.settlement_of(b))
        .collect()
}

/// The structures the settlement at `s` has, sites included.
pub(super) fn had(world: &World, s: usize) -> Vec<&Id> {
    (world.structures_of(s).into_iter())
        .map(|b| &world.buildings[b].template)
        .collect()
}

/// The structures `template` lists.
fn items(template: &SettlementTemplate) -> impl Iterator<Item = (&BuildItem, &Id)> {
    (template.build.iter()).filter_map(|i| Some((i, i.ids.as_ref()?)))
}

/// Gives its mood's templates out among its settlements afresh
/// ([computer-players#settlement-template-when]).
///
/// [computer-players#settlement-template-when]: ../../../../docs/spec/computer-players.toml
pub(super) fn give_out(planner: &mut Planner, picture: &Picture) {
    let ego = planner.held_ego();
    let world = picture.world;
    let before = std::mem::take(&mut planner.structures.templates);
    let mut scores: Vec<(f32, u32, usize)> = Vec::new();
    for s in settlements(picture) {
        let id = world.settlements[s].id;
        let favoured = favoured(&ego, picture, &before, s);
        for (i, template) in ego.settlement_templates.iter().enumerate() {
            if !within(picture, &template.filters) || !suits(world, s, template) {
                continue;
            }
            let p = &template.priority;
            let mut score = p.priority + planner.fuzz(p.fuzziness) + likeness(world, s, template);
            if template.ids.is_some() && template.ids.as_ref() == favoured {
                score += p.inertia;
            }
            let region = world
                .centre_of(s)
                .and_then(|c| picture.region(world.buildings[c].position));
            score += region.map_or(0.0, |r| picture.enemy[r] + picture.enemy_static[r])
                * p.enemy_influence_mult;
            if score > 0.0 {
                scores.push((score, id, i));
            }
        }
    }
    // computer-players#settlement-template-choice
    let mut given = vec![0.0; ego.settlement_templates.len()];
    loop {
        scores.retain(|&(score, id, i)| {
            let template = &ego.settlement_templates[i];
            !planner.structures.templates.contains_key(&id)
                && given[i] < template.filters.instances_max
                && score > template.priority.repeat_penalty * given[i]
        });
        let left = |&(score, _, i): &(f32, u32, usize)| {
            score - ego.settlement_templates[i].priority.repeat_penalty * given[i]
        };
        let Some(&(_, id, i)) = (scores.iter()).max_by(|a, b| left(a).total_cmp(&left(b))) else {
            break;
        };
        given[i] += 1.0;
        let template = ego.settlement_templates[i].clone();
        log::debug!(
            "{}: settlement {id} follows {:?}",
            picture.player,
            template.ids
        );
        planner.structures.templates.insert(id, template);
    }
    planner.structures.room = (settlements(picture).into_iter())
        .filter_map(|s| {
            let id = world.settlements[s].id;
            let room = needs_room(world, s, planner.structures.followed(id)?)?;
            Some((id, room))
        })
        .collect();
}

/// What making room in the settlement at `s`, which follows `template`, is
/// worth, if it needs it
/// ([computer-players#settlement-needs-room]).
///
/// [computer-players#settlement-needs-room]: ../../../../docs/spec/computer-players.toml
fn needs_room(world: &World, s: usize, template: &SettlementTemplate) -> Option<Room> {
    if world.has_places(s) {
        return None;
    }
    let zones = &world.rules.zones;
    let has = had(world, s);
    let (item, id) = items(template).find(|(_, item)| !has_item(zones, &has, item))?;
    let centre = &world.buildings[world.centre_of(s)?].template;
    let leads = has.iter().any(|t| zones.becomes(t, id)) || zones.becomes(centre, id);
    (!leads).then_some(Room {
        upgrade: item.upgrade_settlement_priority,
        clear: item.destroy_mismatch_priority,
    })
}

/// The template the settlement at `s` counts as having, going by those
/// each had `before`: its own, or the one after that once it's done with it
/// ([computer-players#settlement-next-template]).
///
/// [computer-players#settlement-next-template]: ../../../../docs/spec/computer-players.toml
fn favoured<'a>(
    ego: &'a Ego,
    picture: &Picture,
    before: &'a HashMap<u32, SettlementTemplate>,
    s: usize,
) -> Option<&'a Id> {
    let world = picture.world;
    let id = world.settlements[s].id;
    let own = before.get(&id)?;
    let holds = |template: &SettlementTemplate| {
        let others = (before.iter())
            .filter(|&(&other, t)| other != id && t.ids == template.ids)
            .count();
        within(picture, &template.filters) && (others as f32) < template.filters.instances_max
    };
    let listed = |name: Option<&Id>| {
        name.and_then(|n| (ego.settlement_templates.iter()).find(|t| t.ids.as_ref() == Some(n)))
    };
    let current = listed(own.ids.as_ref());
    let has = had(world, s);
    let complete = || items(own).all(|(_, item)| has_item(&world.rules.zones, &has, item));
    let done = current.is_none_or(|t| !holds(t)) || complete();
    let next = listed(own.links.next_template.as_ref()).filter(|n| done && holds(n));
    next.or(Some(own)).and_then(|t| t.ids.as_ref())
}

/// Whether every structure `template` lists is one the settlement at `s`
/// can come by ([computer-players#settlement-template-qualifies]).
///
/// [computer-players#settlement-template-qualifies]: ../../../../docs/spec/computer-players.toml
fn suits(world: &World, s: usize, template: &SettlementTemplate) -> bool {
    let zones = &world.rules.zones;
    let Some(plan) = zones.plans.get(&world.settlements[s].template) else {
        return false;
    };
    items(template).all(|(_, item)| {
        (plan.structures.iter())
            .any(|has| zones.becomes(&has.template, item) || zones.becomes(item, &has.template))
    })
}

/// What the structures the settlement at `s` has already make of
/// `template` for it ([computer-players#settlement-template-score]).
///
/// [computer-players#settlement-template-score]: ../../../../docs/spec/computer-players.toml
fn likeness(world: &World, s: usize, template: &SettlementTemplate) -> f32 {
    let zones = &world.rules.zones;
    let p = &template.priority;
    (had(world, s).into_iter())
        .map(|t| {
            let price: f32 = world.economy_of(t).cost.iter().map(|(_, a)| a).sum();
            let matches = items(template).any(|(_, item)| zones.becomes(t, item));
            price
                * match matches {
                    true => p.match_structure_cost_mult,
                    false => p.mismatch_structure_cost_mult,
                }
        })
        .sum()
}

/// Whether one of the structures `has` is `item`, or was before it was
/// upgraded.
fn has_item(zones: &ZoneRules, has: &[&Id], item: &Id) -> bool {
    has.iter().any(|t| zones.becomes(item, t))
}

/// What `template` adds to building `structure` in a settlement that `has`
/// what it has: by the first item it lacks that this is, or upgrades into
/// ([computer-players#structure-priority]).
///
/// [computer-players#structure-priority]: ../../../../docs/spec/computer-players.toml
pub(super) fn bonus(
    zones: &ZoneRules,
    template: &SettlementTemplate,
    has: &[&Id],
    structure: &Id,
) -> f32 {
    let found = items(template)
        .filter(|(_, item)| !has_item(zones, has, item))
        .enumerate()
        .find(|(_, (_, item))| zones.becomes(structure, item));
    let Some((place, (item, id))) = found else {
        return 0.0;
    };
    match (place == 0, id == structure) {
        (true, true) => item.build_next_item_priority,
        (true, false) => item.build_next_item_precursor_priority,
        (false, true) => item.build_later_item_priority,
        (false, false) => item.build_later_item_precursor_priority,
    }
}

/// A goal for each structure each of its settlements could put up now
/// ([computer-players#structure-goal]).
///
/// [computer-players#structure-goal]: ../../../../docs/spec/computer-players.toml
pub(super) fn goals(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let ego = planner.held_ego();
    let world = picture.world;
    let purse = Purse::new(&ego, picture);
    let cities = economy::city_zones(world);
    let mut out = Vec::new();
    for s in settlements(picture) {
        let Some(centre) = world.centre_of(s).filter(|&c| world.builds_structures(c)) else {
            continue;
        };
        let id = world.settlements[s].id;
        let has = had(world, s);
        let flared = mend_on(planner.flares.heeded(), Piece::Building(centre));
        for (template, offered) in world.structures_offered(s) {
            let cost = world.site_cost(&template);
            if !offered || !purse.reaches(cost) {
                continue;
            }
            let Some(at) = place(planner, picture, s, &template) else {
                continue;
            };
            let mut one = liking::to_build(world, &template, Some(at));
            one.own.push(Piece::Building(centre));
            let parts = liking::Parts::STRUCTURE;
            let follows = planner.structures.templates.get(&id);
            let priority = liking::worth(&ego, picture, picture.player, parts, &[one])
                + liking::priority(&ego, picture, &[&template], false)
                + liking::excess(&ego, picture, &world.economy_of(&template).upkeep)
                + economy::defence_bonus(&ego, picture, &cities, &template, at)
                + follows.map_or(0.0, |t| bonus(&world.rules.zones, t, &has, &template));
            // Nor is one whose worth has no value built.
            if priority <= 0.0 || priority.is_nan() {
                continue;
            }
            out.push(Goal {
                key: Key::Build(id, template.clone()),
                priority: priority + flared,
                cost,
                work: Work::Order(Command::BuildStructure {
                    settlement: s,
                    template,
                    at: Some(at),
                }),
            });
        }
    }
    out
}

/// Where the settlement at `s` would put a structure of `template`, moving
/// on the layout it goes by
/// ([computer-players#structure-goal-place]).
///
/// [computer-players#structure-goal-place]: ../../../../docs/spec/computer-players.toml
fn place(planner: &mut Planner, picture: &Picture, s: usize, template: &Id) -> Option<[f32; 2]> {
    let world = picture.world;
    let settlement = &world.settlements[s];
    let kept = planner.structures.layouts.remove(&settlement.id);
    let mut layout = kept.or_else(|| settlement.layout.clone());
    let mut chance = || planner.chance();
    let at = world.find_place(picture.player, s, template, &mut layout, &mut chance);
    if let Some(layout) = layout {
        planner.structures.layouts.insert(settlement.id, layout);
    }
    at
}
