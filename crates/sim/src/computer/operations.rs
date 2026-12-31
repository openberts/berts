//! The general's special operations: one goal using each operation the
//! mood lists, as the side's experience allows, at the best place it finds.

use std::collections::HashMap;

use data::sai::{ActorRequirements, GeneralPower, Tally};
use data::{Id, Operation};
use map::Relation;

use super::liking;
use super::picture::Picture;
use super::planner::{Goal, Key, Planner, Work};
use crate::{Command, Piece, Seen, Target, World};

/// What a ratio of friendly to enemy influence is taken as where there's
/// no enemy influence, per point of friendly.
const NO_ENEMY_RATIO: f32 = 1000.0;

/// What its operations goal keeps from think to think.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// The order its general's operations are weighed in, by id, and where
    /// in it to draw again at the next think.
    order: Vec<Id>,
    redraw_from: Option<usize>,
    /// The game time its side last saw enough of each region.
    explored: Vec<f32>,
}

pub(super) fn goals(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let world = picture.world;
    let player = picture.player;
    let Some(budget) = world.experience(player) else {
        return Vec::new();
    };
    let powers = planner.ego().goal_engine.general_powers.power.clone();
    if powers.is_empty() {
        return Vec::new();
    }
    keep_order(planner, &powers);
    let mut weighing = Weighing {
        planner,
        picture,
        things: things(world),
        engaged: Default::default(),
        worths: HashMap::new(),
    };
    let mut left = budget;
    let mut orders = Vec::new();
    let mut priority = 0.0;
    let mut first_found = None;
    let order = weighing.planner.operations.order.clone();
    for (k, id) in order.iter().enumerate() {
        let Some(power) = powers.iter().find(|p| p.ability_ids.as_ref() == Some(id)) else {
            continue;
        };
        let commander = world.commanders.get(&player);
        let had = commander.and_then(|c| c.operations.iter().position(|op| &op.id == id));
        // One its general doesn't have is never used.
        let Some(i) = had else { continue };
        let cost = commander.expect("had").operations[i].cost;
        if cost > left {
            break;
        }
        left -= cost;
        if let Some((score, at, on)) = weighing.best(power, id) {
            priority += score;
            orders.push(Command::Operate {
                operation: i,
                at,
                on,
            });
            first_found.get_or_insert(k);
        }
    }
    weighing.planner.operations.redraw_from = first_found;
    if priority <= 0.0 {
        return Vec::new();
    }
    vec![Goal {
        key: Key::GeneralPower,
        priority,
        cost: 0.0,
        work: Work::Orders(orders),
    }]
}

/// Keeps the order the listed operations are weighed in: drawn afresh
/// for a list that's changed, and from the first that found a place last
/// think on, if any did.
fn keep_order(planner: &mut Planner, powers: &[GeneralPower]) {
    let listed: Vec<Id> = powers
        .iter()
        .filter_map(|p| p.ability_ids.clone())
        .collect();
    let mut had = planner.operations.order.clone();
    let mut wanted = listed.clone();
    had.sort();
    wanted.sort();
    let from = match had == wanted {
        true => match planner.operations.redraw_from.take() {
            Some(from) => from,
            None => return,
        },
        false => {
            planner.operations.order = listed;
            planner.operations.redraw_from = None;
            0
        }
    };
    let base = |id: &Id| {
        let power = powers.iter().find(|p| p.ability_ids.as_ref() == Some(id));
        power.map_or(0.0, |p| p.priority.base * p.priority.base)
    };
    let mut rest: Vec<Id> =
        (planner.operations.order).split_off(from.min(planner.operations.order.len()));
    while !rest.is_empty() {
        // With no weight among them, each is as likely.
        let i = match rest.iter().map(base).sum::<f32>() > 0.0 {
            true => crate::pick_weighted_index(&rest, base, planner.chance()),
            false => crate::pick_index(planner.chance(), rest.len()),
        };
        let i = i.expect("some left");
        planner.operations.order.push(rest.remove(i));
    }
}

/// Whether an operation's places are weighed by how long since their
/// region was explored.
fn times_exploring(power: &GeneralPower) -> bool {
    let t = &power.priority.time_since_explored;
    t.multiplier != 0.0 || t.minimum > 0.0
}

impl Memory {
    /// Forgets the order its operations are weighed in on a change of mood,
    /// so a whole new one is drawn ([computer-players#mood-change]).
    ///
    /// [computer-players#mood-change]: ../../../../docs/spec/computer-players.toml
    pub(super) fn new_mood(&mut self) {
        self.order.clear();
        self.redraw_from = None;
    }

    /// The game time its side last saw enough of `region`, the match's start if
    /// never.
    pub(super) fn explored_at(&self, region: usize) -> Option<f32> {
        self.explored.get(region).copied()
    }
}

/// Notes the regions its side itself sees enough of now as explored now,
/// kept whatever the mood for the moods that look at it: those that weigh
/// operations, or places to explore, by it
/// ([computer-players#explore-time-since-scouted]).
///
/// [computer-players#explore-time-since-scouted]: ../../../../docs/spec/computer-players.toml
pub(super) fn watch(planner: &mut Planner, world: &World, player: u32) {
    let timed = (planner.moods().iter()).any(|m| {
        let engine = &m.goal_engine;
        engine.general_powers.power.iter().any(times_exploring)
            || [false, true].into_iter().any(|by_air| {
                super::fighting::explore_settings(m, by_air).use_time_since_last_scouted
            })
    });
    if !timed {
        return;
    }
    let share = planner.explored_share();
    let counts = world.region_tiles_seen(player, Seen::Visible);
    // One never seen counts from the start of the match.
    let explored = &mut planner.operations.explored;
    explored.resize(counts.len(), 0.0);
    for (at, (seen, all)) in explored.iter_mut().zip(counts) {
        if all > 0 && seen as f32 >= share * all as f32 {
            *at = world.time;
        }
    }
}

/// One think's weighing of where to use operations.
struct Weighing<'a> {
    planner: &'a mut Planner,
    picture: &'a Picture<'a>,
    things: Vec<Target>,
    /// Whether each thing is [`fighting`], as it's asked.
    engaged: std::cell::RefCell<HashMap<Target, bool>>,
    /// Each thing's worth, by the side whose income it's reckoned by.
    worths: HashMap<(Target, u32), f32>,
}

impl Weighing<'_> {
    fn world(&self) -> &World {
        self.picture.world
    }

    fn health(&self, t: Target) -> f32 {
        self.world().health_share(t).unwrap_or(1.0)
    }

    /// A thing's worth, reckoned for `side`'s economy.
    fn worth(&mut self, t: Target, side: u32) -> f32 {
        if let Some(&w) = self.worths.get(&(t, side)) {
            return w;
        }
        let picture = self.picture;
        let things = match t {
            Target::Unit(u) => vec![liking::unit(picture.world, u)],
            Target::Building(b) => liking::things(picture, crate::Piece::Building(b)),
        };
        let ego = self.planner.ego();
        let w = liking::worth(ego, picture, side, liking::Parts::OPERATION, &things);
        self.worths.insert((t, side), w);
        w
    }

    /// Whether a thing passes `req`, judged from the computer player's
    /// side. A test naming no side leaves out only things of no side.
    fn passes(&self, req: &ActorRequirements, t: Target) -> bool {
        let world = self.world();
        let owner = world.owner(t);
        let relation = world.sides.relation(self.picture.player, owner);
        let friendly = crate::friendly(relation);
        let sided = req.must_be_friendly || req.must_be_enemy || req.must_be_owned;
        if !sided && world.sides.player(owner).is_none() {
            return false;
        }
        if (req.must_be_friendly && !friendly)
            || (req.must_be_enemy && relation != Relation::Enemy)
            || (req.must_be_owned && owner != self.picture.player)
        {
            return false;
        }
        if self.health(t) > req.max_percent_health + f32::EPSILON {
            return false;
        }
        if req.must_be_engaged || req.must_not_be_engaged {
            let mut known = self.engaged.borrow_mut();
            let engaged = *known.entry(t).or_insert_with(|| fighting(world, t));
            if (req.must_be_engaged && !engaged) || (req.must_not_be_engaged && engaged) {
                return false;
            }
        }
        let template = world.target_template(t);
        req.required_property.is_empty()
            || (req.required_property.iter())
                .filter_map(|p| p.ids.as_ref())
                .any(|p| liking::has(world, template, p))
    }

    /// Whether its side sees or remembers a thing; its own and its allies'
    /// it always does.
    fn known(&self, t: Target) -> bool {
        let picture = self.picture;
        if !picture.enemy_of(self.world().owner(t)) {
            return true;
        }
        match t {
            Target::Unit(u) => picture.seen_units[u],
            Target::Building(b) => (picture.known.iter()).any(|k| k.piece == Piece::Building(b)),
        }
    }

    /// The best place to use operation `id` by `power`, scored: where, and
    /// the thing it's given on, if any.
    fn best(&mut self, power: &GeneralPower, id: &Id) -> Option<(f32, [f32; 2], Option<Piece>)> {
        let world = self.picture.world;
        let location = &power.location;
        let kind = location
            .kind
            .as_ref()
            .map(|k| k.as_str().to_ascii_uppercase());
        let operation = world.rules.operations.get(id);
        let area = match operation {
            Some(Operation::Enchant(e)) => e.area,
            Some(Operation::Strike(s)) => s.area,
            _ => 0.0,
        };
        let mut candidates: Vec<([f32; 2], Option<Target>)> = Vec::new();
        match kind.as_deref() {
            Some("FOG") => {
                let centres =
                    (world.regions.main_island().iter()).map(|&g| (self.picture.centre(g), None));
                candidates.extend(centres);
            }
            Some(near @ ("ON_ACTOR" | "NEAR_ACTOR")) => {
                let req = &location.actor_requirements;
                // Things are tried only from the sides it names.
                if !(req.must_be_friendly || req.must_be_enemy || req.must_be_owned) {
                    return None;
                }
                let from: Vec<Target> = (self.things.iter().copied())
                    .filter(|&t| self.passes(&location.actor_requirements, t))
                    .filter(|&t| self.known(t))
                    .collect();
                for t in from {
                    let here = world.position(t);
                    if near == "ON_ACTOR" {
                        candidates.push((here, Some(t)));
                        continue;
                    }
                    for _ in 0..location.placement.num_candidates {
                        let angle = self.planner.chance() * std::f32::consts::TAU;
                        let off = self.planner.chance() * reach(location.placement.radius);
                        let spot = crate::at_angle(here, angle, off);
                        let spot = match operation {
                            Some(Operation::Summon(summon)) => world.summon_spot(summon, spot),
                            _ => Some(spot),
                        };
                        if let Some(spot) = spot.filter(|&s| world.on_map(s)) {
                            candidates.push((spot, None));
                        }
                    }
                }
            }
            _ => return None,
        }
        let fog = kind.as_deref() == Some("FOG");
        let mut best: Option<(f32, [f32; 2], Option<Piece>)> = None;
        for (at, on) in candidates {
            let Some(score) = self.score(power, at, on, area, fog) else {
                continue;
            };
            if best.is_none_or(|(b, _, _)| score > b) {
                best = Some((score, at, on.map(|t| world.piece(t))));
            }
        }
        best.filter(|&(score, _, _)| score > 0.0)
    }

    /// What using `power` at `at`, on the thing `on` for one given on a
    /// thing, scores; none where a factor rules it out.
    fn score(
        &mut self,
        power: &GeneralPower,
        at: [f32; 2],
        on: Option<Target>,
        area: f32,
        fog: bool,
    ) -> Option<f32> {
        let p = &power.priority;
        let mut score = p.base;
        if !fog {
            score += self.tally(&p.cv, at, on, area, false)?;
            score += self.tally(&p.actor_value, at, on, area, true)?;
        }
        let picture = self.picture;
        let region = picture.region(at);
        let of = |v: &[f32]| region.map_or(0.0, |g| v[g]);
        let enemy = of(&picture.enemy) + of(&picture.enemy_static);
        let e = &p.enemy_influence;
        let v = match enemy > 0.0 {
            true => libm::powf(enemy, e.exponent),
            false => 0.0,
        };
        score += capped(v * e.multiplier, e.maximum, e.minimum)?;
        let r = &p.influence_ratio;
        let friendly = match r.count_owned_only {
            true => of(&picture.owned),
            false => of(&picture.friendly) + of(&picture.friendly_static),
        };
        let ratio = match enemy > 0.0 {
            true => friendly / enemy,
            false => friendly * NO_ENEMY_RATIO,
        };
        let v = match ratio {
            0.0 => 0.0,
            ratio if ratio > 1.0 => libm::powf(ratio, r.exponent_over_one),
            ratio => libm::powf(ratio, r.exponent_under_one),
        };
        score += capped(v * r.multiplier, r.maximum, r.minimum)?;
        let t = &p.time_since_explored;
        let explored = region.and_then(|g| self.planner.operations.explored.get(g));
        let since = explored.map_or(0.0, |&at| picture.world.time - at);
        score += capped(since * t.multiplier, t.maximum, t.minimum)?;
        let g = &p.economy_generated;
        let mut made = crate::economy::Amounts::default();
        for resource in &g.resource {
            if let Some(id) = &resource.ids {
                made.set(id.as_str(), made.get(id.as_str()) + resource.amount);
            }
        }
        let ego = self.planner.ego();
        let made = liking::made_worth(ego, picture.world, &picture.balance, &made);
        score += capped(made * g.multiplier, -1.0, g.minimum)?;
        if score < p.minimum {
            return None;
        }
        Some(score + self.planner.chance() * p.fuzzy_factor.max(0.0))
    }

    /// What a factor adding up things comes to at `at`: the thing `on`
    /// alone for one given on a thing, else those within `area` of `at`
    /// from the sides it considers. Each counts its combat value, or its
    /// worth, × its multiplier.
    fn tally(
        &mut self,
        tally: &Tally,
        at: [f32; 2],
        on: Option<Target>,
        area: f32,
        worth: bool,
    ) -> Option<f32> {
        let player = self.picture.player;
        // Nothing counts for anything.
        if tally.multiplier == 0.0 && tally.category.iter().all(|c| c.multiplier == 0.0) {
            return capped(0.0, tally.maximum, tally.minimum);
        }
        let counted: Vec<Target> = match on {
            Some(t) => vec![t],
            None => {
                let world = self.world();
                (self.things.iter().copied())
                    .filter(|&t| crate::within(world.position(t), at, area))
                    .filter(|&t| {
                        let owner = world.owner(t);
                        let relation = world.sides.relation(player, owner);
                        (tally.consider_owned && owner == player)
                            || (tally.consider_friendly && crate::friendly(relation))
                            || (tally.consider_enemy && relation == Relation::Enemy)
                    })
                    .collect()
            }
        };
        let mut sum = 0.0;
        for t in counted {
            // The last category it matches wins.
            let category = (tally.category.iter()).rev().find(|c| self.passes(c, t));
            let multiplier = category.map_or(tally.multiplier, |c| c.multiplier);
            if multiplier == 0.0 {
                continue;
            }
            let value = match worth {
                // A target's worth is reckoned for the computer player,
                // anything else's for its own side.
                true => {
                    let side = if on.is_some() {
                        player
                    } else {
                        self.world().owner(t)
                    };
                    self.worth(t, side)
                }
                false => self.world().current_target_value(t),
            };
            sum += value * multiplier;
        }
        capped(sum, tally.maximum, tally.minimum)
    }
}

/// Whether a thing is itself attacking or being attacked
/// ([computer-players#thing-fighting]): an attack on a regiment isn't one
/// on its members, but a unit in no regiment is attacked as itself.
///
/// [computer-players#thing-fighting]: ../../../../docs/spec/computer-players.toml
fn fighting(world: &World, t: Target) -> bool {
    match t {
        Target::Unit(u) => {
            let r = world.units[u].organization;
            world.unit_engaged(u) || world.lone(r) && world.engaged_by_enemy(r)
        }
        Target::Building(b) => {
            let piece = Piece::Building(b);
            (world.remaining_organizations())
                .any(|e| world.organizations[e].engaged.contains(&piece))
                || world.defenders_aim_at(|aimed| aimed == t)
        }
    }
}

/// `v` held to `maximum` when that's 0 or more; none when it's below
/// `minimum`.
fn capped(v: f32, maximum: f32, minimum: f32) -> Option<f32> {
    let v = match maximum >= 0.0 {
        true => v.min(maximum),
        false => v,
    };
    (v >= minimum).then_some(v)
}

/// Every thing on the map that counts: living units but those out of a
/// base's stock ([computer-players#things-one-by-one]), and buildings
/// standing.
///
/// [computer-players#things-one-by-one]: ../../../../docs/spec/computer-players.toml
fn things(world: &World) -> Vec<Target> {
    let units = (0..world.units.len())
        .filter(|&u| world.units[u].alive() && !world.out_of_stock(world.units[u].organization))
        .map(Target::Unit);
    let buildings = (0..world.buildings.len())
        .filter(|&b| world.buildings[b].standing())
        .map(Target::Building);
    units.chain(buildings).collect()
}

/// How far from a thing a spot near it may be drawn, given the
/// placement's `radius`: a negative one, the template's default, reaches a
/// tile, on the far side of the direction drawn
/// ([computer-players#location-type]).
///
/// [computer-players#location-type]: ../../../../docs/spec/computer-players.toml
fn reach(radius: f32) -> f32 {
    match radius < 0.0 {
        true => -map::pathing::CELL_SIZE,
        false => radius,
    }
}

#[cfg(test)]
mod tests {
    use super::{capped, fighting, reach, things};
    use crate::airfields::tests::fleet;
    use crate::testing::{at_war, battle, building, engage, soldier};
    use crate::{Command, Piece, Target, World};

    /// A regiment each of players 1 and 2, of a man each, and player 2's
    /// house.
    fn regiments() -> World {
        let men = vec![soldier(Vec::new()), soldier(Vec::new())];
        let mut w = battle(&[1, 2], men, at_war());
        w.add_buildings(&[building(9, 2, [50.0, 10.0])]);
        w
    }

    #[test]
    fn a_member_fights_for_as_long_as_it_takes_part_in_its_regiments_engagement() {
        // `computer-players#thing-fighting`, `combat#engaged-unit-state`
        let mut w = regiments();
        let man = Target::Unit(0);
        assert!(!fighting(&w, man));
        // Its regiment's engaged, but it's yet to join in.
        w.organizations[0].engaged = vec![Piece::Organization(1)];
        assert!(!fighting(&w, man));
        engage(&mut w, 0, vec![Piece::Organization(1)]);
        assert!(w.units[0].target.is_none());
        assert!(fighting(&w, man));
        // One walking back to its regiment has no part in it.
        w.go_back(0);
        assert!(!fighting(&w, man));
    }

    #[test]
    fn an_attack_on_a_regiment_isnt_one_on_its_members() {
        // `computer-players#thing-fighting`
        let mut w = regiments();
        let man = Target::Unit(1);
        engage(&mut w, 0, vec![Piece::Organization(1)]);
        w.buildings[0].aimed = vec![Some(man)];
        assert!(w.fighting(1));
        assert!(!fighting(&w, man));
        // Answering fire on its own, it's attacking.
        w.units[1].target = Some(Target::Unit(0));
        assert!(fighting(&w, man));
    }

    #[test]
    fn a_lone_unit_is_attacked_as_itself() {
        // `computer-players#thing-fighting`
        let mut w = regiments();
        w.organizations[1].template = w.units[1].template.clone();
        let man = Target::Unit(1);
        assert!(w.lone(1) && !fighting(&w, man));
        engage(&mut w, 0, vec![Piece::Organization(1)]);
        assert!(fighting(&w, man));
        w.organizations[0].engaged.clear();
        assert!(!fighting(&w, man));
        w.buildings[0].aimed = vec![Some(man)];
        assert!(fighting(&w, man));
    }

    #[test]
    fn a_building_fights_only_while_a_regiment_is_engaged_with_it() {
        // `computer-players#thing-fighting`
        let mut w = regiments();
        let house = Target::Building(0);
        // Whatever its own weapons are on.
        w.buildings[0].target = Some(Target::Unit(0));
        w.buildings[0].aimed = vec![Some(Target::Unit(0))];
        assert!(!fighting(&w, house));
        engage(&mut w, 0, vec![Piece::Building(0)]);
        assert!(fighting(&w, house));
    }

    #[test]
    fn a_plane_out_of_a_carriers_stock_isnt_looked_at() {
        // `computer-players#things-one-by-one`
        let (mut w, carrier) = fleet();
        let strike = Command::AirAttack {
            base: Target::Unit(carrier),
            at: [80.0, 50.0],
            on: Some(Piece::Building(2)),
        };
        w.apply(1, strike).unwrap();
        let plane = w.sorties[0].plane.unwrap();
        let seen = things(&w);
        assert!(seen.contains(&Target::Unit(carrier)));
        assert!(!seen.contains(&Target::Unit(plane)));
    }

    #[test]
    fn spots_near_a_thing_reach_a_tile_behind_unless_given_a_radius() {
        let default = data::sai::Placement::default().radius;
        assert_eq!(reach(default), -map::pathing::CELL_SIZE);
        assert_eq!(reach(10.0), 10.0);
        assert_eq!(reach(0.0), 0.0);
    }

    #[test]
    fn a_factor_is_capped_before_its_minimum_is_tested() {
        assert_eq!(capped(150.0, 100.0, 120.0), None);
        assert_eq!(capped(150.0, 100.0, 0.0), Some(100.0));
        // A negative maximum is none.
        assert_eq!(capped(150.0, -1.0, 0.0), Some(150.0));
        assert_eq!(capped(50.0, -1.0, 60.0), None);
    }
}
