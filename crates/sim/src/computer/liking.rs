//! How much a computer player's mood likes things: their worth, its
//! `[ActorPriority]` for them and goals' preferences for units.

use data::Id;
use data::sai::{ActorPriority, Ego, GoalPriority};

use super::picture::{self, Picture};
use crate::{Piece, World};

/// Whether something of `template` has the property `property`.
pub(super) fn has(world: &World, template: &Id, property: &Id) -> bool {
    world.lists_property(template, property)
}

/// Whether `template` is `actor` or has `property`, as an entry naming one
/// or the other asks.
fn matches(world: &World, template: &Id, actor: Option<&Id>, property: Option<&Id>) -> bool {
    actor == Some(template) || property.is_some_and(|p| has(world, template, p))
}

/// How many things its side owns have `property`, or without one are of
/// `kind`: an organization and each of its members on their own account
/// ([computer-players#owned-count]).
///
/// [computer-players#owned-count]: ../../../../docs/spec/computer-players.toml
pub(super) fn owned(picture: &Picture, kind: Option<&Id>, property: Option<&Id>) -> usize {
    let world = picture.world;
    let player = picture.player;
    let counts = |template: &Id| match property {
        Some(property) => has(world, template, property),
        None => kind == Some(template),
    };
    // What a thing packs or unpacks into counts by kind alone.
    let turns_into = |template: &Id| property.is_none() && kind == Some(template);
    let mut n = 0;
    let mut count = |yes: bool| n += usize::from(yes);
    for (r, o) in world.organizations.iter().enumerate() {
        if o.owner != player || !picture::counted(world, r) {
            continue;
        }
        if !world.lone(r) {
            count(counts(&o.template));
        }
        for u in world.survivors(r) {
            count(counts(&world.units[u].template));
        }
        if let Some(unpacks) = &o.unpacks {
            count(turns_into(&unpacks.building.template));
        }
    }
    for (b, building) in world.buildings.iter().enumerate() {
        if building.owner != player || !building.standing() {
            continue;
        }
        count(counts(&building.template));
        // The regiment it's the member of, its truck having unpacked.
        if let Some(r) = world.stood_as(b) {
            count(counts(&world.organizations[r].template));
        }
        if let Some(packs) = world.rules.packing.get(&building.template) {
            count((packs.truck.members.iter()).any(|m| turns_into(&m.template)));
        }
        if let Some(s) = world.settlement_of(b) {
            count(counts(&world.settlements[s].template));
        }
    }
    n
}

/// What the mood's `[ActorPriority]` makes of a thing of `template`, by its
/// own kind and properties and not its members': the best of the entries
/// that apply, each its value less its repeat penalty for each the side
/// has, plus its one-time bonus if it has none. For a thing that's
/// `existing`, one fewer is counted and there's no one-time bonus.
pub(super) fn priority(ego: &Ego, picture: &Picture, template: &Id, existing: bool) -> f32 {
    let entries = &ego.goal_engine.actor_priority;
    (entries.iter())
        .filter(|e| applies(picture.world, template, e))
        .map(|e| entry_priority(e, picture, template, existing))
        .max_by(f32::total_cmp)
        .unwrap_or(0.0)
}

/// Whether the priority entry `e` is for a thing of `template`.
fn applies(world: &World, template: &Id, e: &ActorPriority) -> bool {
    matches(
        world,
        template,
        e.actor_ids.as_ref(),
        e.property_ids.as_ref(),
    )
}

fn entry_priority(e: &ActorPriority, picture: &Picture, template: &Id, existing: bool) -> f32 {
    let property = e
        .property_ids
        .as_ref()
        .filter(|_| e.count_all_property_actors);
    let mut n = owned(picture, Some(template), property);
    if existing {
        n = n.saturating_sub(1);
    }
    let once = match n == 0 && !existing {
        true => e.one_time_bonus,
        false => 0.0,
    };
    e.value - e.repeat_penalty * n as f32 + once
}

/// The most of a kind of thing, by its `template`, it recruits in one think.
pub(super) fn most_per_think(ego: &Ego, world: &World, template: &Id) -> u32 {
    let engine = &ego.goal_engine;
    let set = (engine.actor_priority.iter())
        .filter(|e| applies(world, template, e))
        .map(|e| e.max_recruited_per_think)
        .find(|&m| m > 0);
    set.unwrap_or(engine.default_max_recruited_per_think)
}

/// The worth of a defence where neither side has any strength. It isn't
/// above, below or equal to anything, and nothing added to it or
/// multiplying it gives it a value, which is how each use of a worth comes
/// to treat it as it should (`computer-players#worth-without-value`).
pub(super) const NO_VALUE: f32 = f32::NAN;

/// Which parts of a thing's worth a use weighs besides what it brings
/// (`computer-players#worth-uses`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Parts {
    /// Its own side's and its enemies' strength where it is.
    pub enemy: bool,
    /// The computer player's things it supplies.
    pub supplies: bool,
    /// Its strength.
    pub military: bool,
    /// How far it is from the computer player's centre.
    pub distance: bool,
}

impl Parts {
    /// What it brings alone: its economic worth.
    pub const ECONOMIC: Parts = Parts {
        enemy: false,
        supplies: false,
        military: false,
        distance: false,
    };
    /// A target to attack.
    pub const TARGET: Parts = Parts {
        distance: true,
        ..Parts::OPERATION
    };
    /// A thing to aim a special operation at.
    pub const OPERATION: Parts = Parts {
        enemy: false,
        supplies: true,
        military: true,
        distance: false,
    };
    /// A thing to defend, or one a request is for.
    pub const MILITARY: Parts = Parts {
        enemy: false,
        supplies: false,
        military: true,
        distance: false,
    };
    /// A structure for one of its settlements.
    pub const STRUCTURE: Parts = Parts {
        enemy: true,
        ..Parts::MILITARY
    };
    /// A thing of its own kept: repaired or built.
    pub const KEPT: Parts = Parts {
        enemy: true,
        supplies: true,
        military: true,
        distance: false,
    };
    /// A thing of its own got rid of: sold or disbanded.
    pub const ALL: Parts = Parts {
        distance: true,
        ..Parts::KEPT
    };
}

/// One thing weighed: a building, a unit, or what an organization's own
/// template brings.
#[derive(Clone, Debug)]
pub(super) struct One<'a> {
    pub template: &'a Id,
    /// What it unpacks into, for a packed building.
    pub unpacks: Option<&'a Id>,
    /// Where it's weighed, if anywhere.
    pub at: Option<[f32; 2]>,
    /// Whether its template can move.
    pub mobile: bool,
    /// How far it defends, for one that can't move.
    pub reach: f32,
    /// Whether it stands yet, rather than being weighed for building.
    pub standing: bool,
    /// Whether it's a settlement as a whole, or would found one.
    pub settlement: bool,
    /// What's left out of what it supplies: itself, and its regiment or
    /// settlement.
    pub own: Vec<Piece>,
}

/// What `things`, together one thing of `side`'s, are worth to the
/// computer player with `parts` weighed, reckoned by `side`'s income, or
/// [`NO_VALUE`].
pub(super) fn worth(ego: &Ego, picture: &Picture, side: u32, parts: Parts, things: &[One]) -> f32 {
    let balance = picture.balance_of(side);
    let mut out = 0.0;
    for one in things {
        let mut brings =
            brings(ego, picture.world, &balance, one) + component_value(ego, picture.world, one);
        if parts.enemy
            && let Some(at) = one.at
        {
            let factor = enemy_factor(ego, picture, at);
            brings = match brings < 0.0 {
                true => brings / factor,
                false => brings * factor,
            };
        }
        let supplies = match parts.supplies {
            true => supplied(ego, picture, side, one),
            false => 0.0,
        };
        let military = match parts.military {
            true => military(ego, picture, side, one),
            false => 0.0,
        };
        let distance = match (parts.distance, one.at) {
            (true, Some(at)) => distance_factor(ego, picture.world, picture.side_centre, at),
            _ => 1.0,
        };
        out += (brings + supplies + military) * distance * ego.goal_engine.actor_value.scaling_mult;
    }
    out
}

/// What a thing's worth is scaled by at `at`, by how far that is from
/// its side's `centre` over the map's diagonal
/// ([computer-players#worth-distance]).
///
/// [computer-players#worth-distance]: ../../../../docs/spec/computer-players.toml
pub(super) fn distance_factor(
    ego: &Ego,
    world: &World,
    centre: Option<[f32; 2]>,
    at: [f32; 2],
) -> f32 {
    let size = world.pathing.size();
    let Some(centre) = centre.filter(|&c| world.on_map(c) && world.on_map(at)) else {
        return 1.0;
    };
    let v = &ego.goal_engine.actor_value;
    let diagonal = size * std::f32::consts::SQRT_2;
    let near = 1.0 - crate::distance(at, centre) / diagonal;
    v.distance_mult_min + (v.distance_mult_max - v.distance_mult_min) * near
}

/// What one thing makes and uses, by how much a side whose economy stands
/// at `balance` needs it. A packed building counts what it unpacks into,
/// if that's worth more.
fn brings(ego: &Ego, world: &World, balance: &crate::Balance, one: &One) -> f32 {
    let own = economic(ego, world, balance, &[one.template]);
    match one.unpacks {
        Some(building) => own.max(economic(ego, world, balance, &[building])),
        None => own,
    }
}

/// What the mood values `one` at for the components its template has
/// ([computer-players#component-values]).
///
/// [computer-players#component-values]: ../../../../docs/spec/computer-players.toml
fn component_value(ego: &Ego, world: &World, one: &One) -> f32 {
    let has = |component: &Id| match *component == "settlement" {
        true => one.settlement,
        false => world.rules.gives_component(one.template, component.clone()),
    };
    (ego.goal_engine.actor_value.component_value.iter())
        .filter(|v| !(v.new_construction_only && one.standing))
        .filter(|v| v.component_ids.as_ref().is_some_and(has))
        .map(|v| v.value)
        .sum()
}

/// What a thing gains for each resource that isn't stockpiled
/// there'd be plenty of with `upkeep` more used: nothing unless there'd be
/// some of all of them ([computer-players#economic-excess]).
///
/// [computer-players#economic-excess]: ../../../../docs/spec/computer-players.toml
pub(super) fn excess(ego: &Ego, picture: &Picture, upkeep: &crate::economy::Amounts) -> f32 {
    let entries = &ego.goal_engine.economic_excess;
    if entries.is_empty() {
        return 0.0;
    }
    let left = (picture.world.rules.economy.resources.iter())
        .filter(|r| r.role == data::ResourceRole::Upkeep)
        .map(|r| picture.balance.net.get(r.id.as_str()) - upkeep.get(r.id.as_str()));
    let bonus = |left: f32| {
        (entries.iter())
            .filter(|e| left >= e.quantity)
            .max_by(|a, b| a.quantity.total_cmp(&b.quantity))
            .map(|e| e.bonus)
    };
    left.map(bonus).sum::<Option<f32>>().unwrap_or(0.0)
}

/// What the computer player's own and its enemies' strength in the region
/// holding `at` make of what a thing there brings
/// (`computer-players#worth-enemy-strength`).
fn enemy_factor(ego: &Ego, picture: &Picture, at: [f32; 2]) -> f32 {
    let Some(region) = picture.region(at) else {
        return 1.0;
    };
    let own = picture.owned[region];
    let enemy = picture.enemy[region] + picture.enemy_static[region];
    strength_factor(&ego.goal_engine.actor_value, own, enemy)
}

/// What a thing brings is multiplied by where its own side has `own`
/// strength and its enemies `enemy`.
pub(super) fn strength_factor(v: &data::sai::ActorValue, own: f32, enemy: f32) -> f32 {
    if own > 0.0 {
        let share = (1.0 - v.enemy_influence_mult * enemy / own).max(v.min_influence_factor);
        libm::powf(share, v.influence_exponent)
    } else if enemy > 0.0 {
        v.min_influence_factor
    } else {
        1.0
    }
}

/// The economic worth of the computer player's own things that need supply
/// within reach of a source weighed at its spot: for one of `side`'s that
/// gives supply, when `side` is the computer player's or an ally's
/// (`computer-players#supplied-buildings-worth`).
fn supplied(ego: &Ego, picture: &Picture, side: u32, one: &One) -> f32 {
    let world = picture.world;
    let player = picture.player;
    let range = (world.rules.supplies.get(one.template)).map_or(0.0, |s| s.range);
    let (Some(at), true) = (one.at, range > 0.0) else {
        return 0.0;
    };
    if side != player && !world.sides.friendly(player, side) {
        return 0.0;
    }
    // Nothing of a settlement counts, nor does it.
    let needs = |&p: &Piece| {
        settlement(world, p).is_none()
            && world
                .economy_of(world.template_of(p.into()))
                .supply_required
    };
    // A source yet to be built counts only what's going without.
    let without = |&p: &Piece| one.standing || !world.supplied(player, position(world, p));
    (near(picture, one, at, range).filter(needs).filter(without))
        .map(|p| worth(ego, picture, player, Parts::ECONOMIC, &whole(picture, p)))
        .sum()
}

/// The computer player's own things within `range` of `at`, but for `one`
/// weighed there (`computer-players#things-near-spot`).
fn near<'a>(
    picture: &'a Picture,
    one: &'a One,
    at: [f32; 2],
    range: f32,
) -> impl Iterator<Item = Piece> + 'a {
    let buildings = (picture.buildings.iter()).map(|&b| Piece::Building(b));
    let organizations = (picture.organizations.iter()).map(|&r| Piece::Organization(r));
    (buildings.chain(organizations))
        .filter(|&p| stands_alone(picture.world, p))
        .filter(|p| !one.own.contains(p))
        .filter(move |&p| crate::distance(position(picture.world, p), at) <= range)
}

/// Where a thing stands as a whole: an organization at its own position,
/// wherever its members are.
fn position(world: &World, piece: Piece) -> [f32; 2] {
    match piece {
        Piece::Organization(r) => world.standing_point(r),
        Piece::Building(b) => world.buildings[b].position,
    }
}

/// One thing's strength, as a computer player values it for `side`: by its
/// template's combat value for one that can move, or one weighed nowhere
/// (`computer-players#mobile-military-worth`), else by what it defends.
fn military(ego: &Ego, picture: &Picture, side: u32, one: &One) -> f32 {
    let v = &ego.goal_engine.actor_value;
    let world = picture.world;
    let at = one.at.and_then(|at| Some((at, picture.region(at)?)));
    let worth = match at {
        Some((at, region)) if !one.mobile => defence(ego, picture, side, one, at, region),
        _ => world.template_value(one.template) * v.military_cv_mult,
    };
    worth * v.military_value_scaling_mult
}

/// What a thing of `side`'s that can't move is worth for what it defends
/// from `at` in `region` (`computer-players#static-military-worth`).
fn defence(ego: &Ego, picture: &Picture, side: u32, one: &One, at: [f32; 2], region: usize) -> f32 {
    let v = &ego.goal_engine.actor_value;
    let world = picture.world;
    let stock = (world.rules.airfields.get(one.template)).map_or(0.0, |a| {
        a.stock.iter().map(|s| world.template_value(s)).sum()
    });
    if world.template_value(one.template) + stock <= 0.0 || one.reach <= 0.0 {
        return 0.0;
    }
    let own = picture.strength_of(side, region);
    let enemy = picture.enemy[region] + picture.enemy_static[region];
    let traffic = picture.departed[region] as f32 * v.military_value_enemy_traffic_value;
    let range = one.reach * v.military_value_radius_mult;
    let covered: Vec<Piece> = near(picture, one, at, range).collect();
    let bottleneck = world.regions.bottleneck(region);
    let markers = (picture.free_markers[region].iter())
        .filter(|&&m| !map::same_spot(m, at))
        .count();
    // With nothing for the ratio to scale, it doesn't matter that it has no
    // value.
    if covered.is_empty() && !bottleneck && markers == 0 {
        return traffic;
    }
    let threat = threat_factor(v, own, enemy, one.standing);
    let mut scaled = match bottleneck {
        true => v.military_value_bottleneck_value,
        false => 0.0,
    };
    scaled += markers as f32 * v.military_value_marker_value;
    for piece in covered {
        scaled += worth(ego, picture, side, Parts::ECONOMIC, &whole(picture, piece));
    }
    traffic + threat * scaled
}

/// What most of a defence's worth is multiplied by where its side has
/// `own` strength and the computer player's enemies `enemy`: [`NO_VALUE`]
/// with neither.
pub(super) fn threat_factor(
    v: &data::sai::ActorValue,
    own: f32,
    enemy: f32,
    standing: bool,
) -> f32 {
    if own <= 0.0 && enemy <= 0.0 {
        return NO_VALUE;
    }
    let most = v.military_value_influence_ratio_max;
    let ratio = match enemy / own {
        q if q < v.military_value_influence_ratio_min => 0.0,
        q if q > most && !standing => 0.0,
        q => q.min(most),
    };
    libm::powf(ratio, v.military_value_influence_ratio_exponent)
}

/// How far a thing of `template` that can't move defends: its garrison's
/// guard zone, else as near as it notices things, `notice`.
fn reach(world: &World, template: &Id, notice: Option<f32>) -> f32 {
    let guards = world.rules.guard_zones.get(template).copied();
    guards.or(notice).unwrap_or(0.0)
}

/// The things a piece is weighed as: a building; or an organization's own
/// template at its centre and each of its members at its own spot, a
/// single unit as just the one.
pub(super) fn things<'w>(picture: &Picture<'w>, piece: Piece) -> Vec<One<'w>> {
    let world = picture.world;
    match piece {
        Piece::Building(b) => {
            let building = &world.buildings[b];
            vec![One {
                standing: building.standing(),
                ..standing(world, b, &building.template)
            }]
        }
        Piece::Organization(r) => {
            let o = &world.organizations[r];
            let unpacks = o.unpacks.as_ref().map(|u| &u.building.template);
            let survivors: Vec<usize> = world.survivors(r).collect();
            let units = &o.units;
            let lone = matches!(&units[..], [u] if world.units[*u].template == o.template);
            let mut out = Vec::new();
            if !lone {
                out.push(One {
                    template: &o.template,
                    unpacks: None,
                    at: Some(world.centre(r)),
                    mobile: true,
                    reach: 0.0,
                    standing: true,
                    settlement: false,
                    own: vec![piece],
                });
            }
            // Only an organization of one truck unpacks, so it's this one.
            for u in survivors {
                out.push(One {
                    unpacks,
                    ..unit(world, u)
                });
            }
            out
        }
    }
}

/// The building at `b` weighed as one of `template` standing there, as it is
/// or as a side remembers it.
pub(super) fn standing<'w>(world: &World, b: usize, template: &'w Id) -> One<'w> {
    let building = &world.buildings[b];
    let mut own = vec![Piece::Building(b)];
    let settlement = world.home_settlement(b).and_then(|s| world.centre_of(s));
    own.extend(settlement.map(Piece::Building));
    One {
        template,
        unpacks: None,
        at: Some(building.position),
        mobile: false,
        reach: reach(world, template, building.fighter.notice),
        standing: true,
        settlement: false,
        own,
    }
}

/// The things a piece that stands in its own right is weighed as: a
/// settlement, which its centre stands for, as itself and each of its parts
/// ([computer-players#settlement-counted-whole]), else as [`things`] has it.
///
/// [computer-players#settlement-counted-whole]: ../../../../docs/spec/computer-players.toml
pub(super) fn whole<'w>(picture: &Picture<'w>, piece: Piece) -> Vec<One<'w>> {
    let world = picture.world;
    let Some(s) = settlement(world, piece) else {
        return things(picture, piece);
    };
    let itself = One {
        template: &world.settlements[s].template,
        unpacks: None,
        at: Some(position(world, piece)),
        mobile: false,
        reach: 0.0,
        standing: true,
        settlement: true,
        own: vec![piece],
    };
    let parts = world.parts_of(s).map(Piece::Building);
    std::iter::once(itself)
        .chain(parts.flat_map(|p| things(picture, p)))
        .collect()
}

/// The settlement `piece` stands for as its centre, by index into
/// [`World::settlements`].
fn settlement(world: &World, piece: Piece) -> Option<usize> {
    match piece {
        Piece::Building(b) => world.settlement_of(b),
        Piece::Organization(_) => None,
    }
}

/// Whether `piece` stands in its own right, or for its settlement, rather
/// than being only a part of one
/// ([computer-players#settlement-counted-whole]).
///
/// [computer-players#settlement-counted-whole]: ../../../../docs/spec/computer-players.toml
pub(super) fn stands_alone(world: &World, piece: Piece) -> bool {
    match piece {
        Piece::Building(b) => {
            world.home_settlement(b).is_none() || world.settlement_of(b).is_some()
        }
        Piece::Organization(_) => true,
    }
}

/// What the mood's `[ActorPriority]` makes of `piece`, one that
/// [stands in its own right](stands_alone).
pub(super) fn whole_priority(ego: &Ego, picture: &Picture, piece: Piece) -> f32 {
    let world = picture.world;
    let template = match settlement(world, piece) {
        Some(s) => &world.settlements[s].template,
        None => world.template_of(piece.into()),
    };
    priority(ego, picture, template, true)
}

/// The unit at `u` weighed on its own, at its spot.
pub(super) fn unit(world: &World, u: usize) -> One<'_> {
    let unit = &world.units[u];
    let notice = unit.fighter.as_ref().and_then(|f| f.notice);
    One {
        template: &unit.template,
        unpacks: None,
        at: Some(unit.position),
        mobile: unit.speed_max > 0.0,
        reach: reach(world, &unit.template, notice),
        standing: true,
        settlement: false,
        own: vec![Piece::Organization(unit.organization)],
    }
}

/// A building of `template` weighed for building, at `at` if it has a
/// spot yet.
pub(super) fn to_build<'a>(world: &World, template: &'a Id, at: Option<[f32; 2]>) -> One<'a> {
    let notice = (world.rules.buildable.get(template)).and_then(|b| b.fighter.notice);
    One {
        template,
        unpacks: None,
        at,
        mobile: false,
        reach: reach(world, template, notice),
        standing: false,
        settlement: world.rules.zones.centres.contains_key(template),
        own: Vec::new(),
    }
}

/// What `templates`' production less upkeep is worth to a side whose
/// economy stands at `balance`.
fn economic(ego: &Ego, world: &World, balance: &crate::Balance, templates: &[&Id]) -> f32 {
    let mut made = crate::economy::Amounts::default();
    for t in templates {
        if let Some(e) = world.rules.economies.get(*t) {
            for (r, a) in e.production.iter() {
                made.set(r.as_str(), made.get(r.as_str()) + a);
            }
            for (r, a) in e.upkeep.iter() {
                made.set(r.as_str(), made.get(r.as_str()) - a);
            }
        }
    }
    made_worth(ego, world, balance, &made)
}

/// What a side whose economy stands at `balance` makes of gaining `made`
/// a minute.
pub(super) fn made_worth(
    ego: &Ego,
    world: &World,
    balance: &crate::Balance,
    made: &crate::economy::Amounts,
) -> f32 {
    let rules = &world.rules.economy;
    let management = &ego.goal_engine.resource_management;
    let mut out = 0.0;
    for (resource, amount) in made.nonzero() {
        let stockpiled = rules.stockpiled().any(|s| s == resource);
        let now = balance.net.get(resource.as_str());
        let need = management.need(resource.as_str(), stockpiled);
        out += need.worth(now, now + amount);
    }
    out
}

/// What a goal's preferences make of one company on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Preference {
    /// What they add.
    pub value: f32,
    /// What they multiply by for this company alone.
    pub multiplier: f32,
    /// The entries, by place, that it matches and that multiply once
    /// for the whole goal however many companies match them.
    pub once: u64,
}

impl Default for Preference {
    fn default() -> Self {
        Preference {
            value: 0.0,
            multiplier: 1.0,
            once: 0,
        }
    }
}

/// What goal kind `kind`'s preferences make of the organization at `r`.
pub(super) fn preference(ego: &Ego, world: &World, kind: &str, r: usize) -> Preference {
    let members: Vec<&Id> = world
        .survivors(r)
        .map(|u| &world.units[u].template)
        .collect();
    preference_of(ego, world, kind, &world.organizations[r].template, &members)
}

/// What goal kind `kind`'s preferences make of the building at `b`, which
/// they match as they would a company with no members.
pub(super) fn building_preference(ego: &Ego, world: &World, kind: &str, b: usize) -> Preference {
    preference_of(ego, world, kind, &world.buildings[b].template, &[])
}

/// What goal kind `kind`'s preferences make of a thing of template `own`
/// with `members`.
fn preference_of(ego: &Ego, world: &World, kind: &str, own: &Id, members: &[&Id]) -> Preference {
    let mut out = Preference::default();
    let Some(weights) = ego.goal_engine.weights(kind) else {
        return out;
    };
    for (i, p) in weights.actor_preference.iter().enumerate() {
        let fits = |t: &Id| matches(world, t, p.actor_ids.as_ref(), p.property_ids.as_ref());
        let own = fits(own);
        let count = members.iter().filter(|t| fits(t)).count();
        if !own && count == 0 {
            continue;
        }
        // The company and each of its members that match.
        let each = own as i32 + count as i32;
        out.value += match p.count_value_once_per_company {
            true => p.value,
            false => p.value * each as f32,
        };
        match (
            p.count_multiplier_once_per_goal,
            p.count_multiplier_once_per_company,
        ) {
            // Past the mask's width an entry counts once per company
            // instead, which no data comes near.
            (true, _) if i < 64 => out.once |= 1 << i,
            (true, _) | (false, true) => out.multiplier *= p.multiplier,
            (false, false) => out.multiplier *= libm::powf(p.multiplier, each as f32),
        }
    }
    out
}

/// What a goal kind's `weights` multiply by once for the whole goal, its
/// companies having matched the entries in `once`.
pub(super) fn goal_multiplier(weights: Option<&GoalPriority>, once: u64) -> f32 {
    let Some(weights) = weights else {
        return 1.0;
    };
    (weights.actor_preference.iter().enumerate())
        .filter(|&(i, _)| i < 64 && once & (1 << i) != 0)
        .map(|(_, p)| p.multiplier)
        .product()
}

/// What travelling `seconds` on average to a goal leaves of its worth.
pub(super) fn travel_factor(ego: &Ego, seconds: f32) -> f32 {
    let t = &ego.goal_engine.travel_time;
    let share = (1.0 - 0.8 * seconds / t.max_travel_time.max(f32::MIN_POSITIVE)).max(0.2);
    libm::powf(share, t.travel_time_exponent)
}

/// How far the organization at `r` is from region `to`, over the regions'
/// travel distances, or `None` when there's no way there. One already
/// `held` to a goal there stays on it: it's as far as the region it can
/// reach nearest there, or no way at all from ground of another kind
/// ([computer-players#travel-distance]).
///
/// [computer-players#travel-distance]: ../../../../docs/spec/computer-players.toml
pub(super) fn distance_to(picture: &Picture, r: usize, to: usize, held: bool) -> Option<f32> {
    let from = picture.region_of(r)?;
    let travel = picture.travel(from);
    if travel[to].is_finite() {
        return Some(travel[to]);
    }
    if !held {
        return None;
    }
    let regions = &picture.world.regions;
    if regions.kind(from) != regions.kind(to) {
        return Some(0.0);
    }
    let gap = |g: usize| crate::distance(picture.centre(g), picture.centre(to));
    (travel.iter().enumerate())
        .filter(|(_, d)| d.is_finite())
        .min_by(|&(a, _), &(b, _)| gap(a).total_cmp(&gap(b)))
        .map(|(_, &d)| d)
}

/// Seconds the organization at `r` takes over `distance`, or `None` for one
/// that can't move ([computer-players#travel-speed]).
///
/// [computer-players#travel-speed]: ../../../../docs/spec/computer-players.toml
pub(super) fn travel_time(world: &World, r: usize, distance: f32) -> Option<f32> {
    let speed = world.unhurried_speed(r);
    (speed > 0.0).then_some(distance / speed)
}
