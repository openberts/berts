//! The goals that build a side up: recruiting, research, unpacking its
//! trucks, attaching companies to headquarters and putting up buildings.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use data::Id;
use data::sai::{Ego, RecruitRequest, Recruiting};
use map::Obstacle;

use super::delivering::{self, Carried};
use super::fighting::escort_wanted;
use super::flares::{Asks, strongest};
use super::liking;
use super::money::{self, Purse};
use super::picture::Picture;
use super::planner::{Goal, Key, Planner, Work};
use crate::designs::Design;
use crate::economy::Change;
use crate::{Command, Piece, Refused, Researchable, Seen};

/// The combat value one request for fighting strength asks for.
const MILITARY_REQUEST: f32 = 10.0;

/// Where its economy goals last settled on, kept from think to think.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// The region each truck was last sent to unpack in.
    unpacking: HashMap<usize, usize>,
    /// The building each region's construct goal settled on, and where.
    sites: HashMap<usize, (Id, [f32; 2])>,
}

pub(super) fn goals(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    // Its construct goals ask for builders as it recruits.
    let (construct, wanted) = construct(planner, picture);
    let mut out = recruit(planner, picture, &wanted);
    out.extend(research(planner, picture));
    out.extend(unpack(planner, picture));
    out.extend(attach(planner, picture));
    out.extend(construct);
    out
}

/// Something one of its buildings could recruit now.
#[derive(Clone)]
struct Offer<'w> {
    building: usize,
    template: &'w Id,
    organization: Cow<'w, map::Organization>,
    cost: f32,
    combat_value: f32,
    carried: Carried,
    /// The order that recruits it, or for one dropped from the air,
    /// that would recruit it with nowhere to drop it.
    command: Command,
}

impl Offer<'_> {
    /// Its templates, whose properties are its own: the organization's and
    /// its members', but not what it unpacks into.
    fn templates(&self) -> Vec<&Id> {
        let o = &self.organization;
        let mut out = vec![&o.template];
        for m in &o.members {
            if !o.lone() {
                out.push(&m.template);
            }
        }
        out
    }

    /// What it's worth to the side with `parts` weighed: weighed nowhere,
    /// its organization's own template and each of its members, a single
    /// unit as just the one.
    fn worth(&self, ego: &Ego, picture: &Picture, parts: liking::Parts) -> f32 {
        let o = &self.organization;
        let unpacks = o.unpacks.as_ref().map(|u| &u.building.template);
        let mut things = Vec::new();
        if !o.lone() {
            things.push(weighed(&o.template, None, true));
        }
        // Only an organization of one truck unpacks, so it's this one.
        for m in &o.members {
            things.push(weighed(&m.template, unpacks, m.speed > 0.0));
        }
        liking::worth(ego, picture, picture.player, parts, &things)
    }

    /// Whether it's a builder or a truck, rather than for fighting.
    fn works(&self) -> bool {
        self.organization.unpacks.is_some()
            || (self.organization.members.iter())
                .any(|m| m.fighter.as_ref().is_some_and(|f| !f.builds.is_empty()))
    }
}

/// Something of `template` weighed nowhere, before it's recruited.
fn weighed<'a>(template: &'a Id, unpacks: Option<&'a Id>, mobile: bool) -> liking::One<'a> {
    liking::One {
        template,
        unpacks,
        at: None,
        mobile,
        reach: 0.0,
        standing: false,
        settlement: false,
        own: Vec::new(),
    }
}

/// What its recruiting buildings that could queue something now offer.
fn offers<'w>(ego: &Ego, picture: &Picture<'w>) -> Vec<Offer<'w>> {
    let world = picture.world;
    let mut out = Vec::new();
    for b in queueing(ego, picture) {
        // A centre recruits what its settlement lists.
        let settlement = world.settlement_of(b);
        let list = match settlement {
            Some(s) => world.company_list(s),
            None => (world.rules.recruit_lists.get(&world.buildings[b].template))
                .map_or(&[][..], Vec::as_slice),
        };
        for template in list {
            // A settlement recruits at once; other buildings commission,
            // some to have it carried somewhere.
            let (command, carried) = match settlement {
                Some(settlement) => {
                    let recruit = Command::Recruit {
                        settlement,
                        template: template.clone(),
                        design: None,
                        hero: None,
                    };
                    (recruit, Carried::Out)
                }
                None => {
                    let commission = Command::Commission {
                        building: b,
                        template: template.clone(),
                    };
                    (commission, Carried::of(&world.rules, template))
                }
            };
            // It may save up for one, or make room for it: whether it fits
            // the side's limits is weighed once its goals are made.
            match world.check(picture.player, &command) {
                Ok(()) | Err(Refused::Unaffordable | Refused::OverLimit) => {}
                Err(_) => continue,
            }
            let Some(organization) = world.rules.raisable.get(template) else {
                continue;
            };
            out.push(Offer {
                building: b,
                template,
                cost: world.cost(b, organization),
                organization: Cow::Borrowed(organization),
                combat_value: strength_of(world, organization),
                carried,
                command,
            });
        }
    }
    out
}

/// The combat value of `organization`'s members, unhurt.
fn strength_of(world: &crate::World, organization: &map::Organization) -> f32 {
    (organization.members.iter())
        .map(|m| world.template_value(&m.template))
        .sum()
}

/// `offer`, asked for as `asked`, with its company's open slots filled from
/// what the settlement it's recruited at offers, or `None` if one that has
/// to be can't be ([computer-players#recruit-empty-slots]).
///
/// [computer-players#recruit-empty-slots]: ../../../../docs/spec/computer-players.toml
fn filled<'w>(
    planner: &mut Planner,
    ego: &Ego,
    picture: &Picture<'w>,
    offer: &Offer<'w>,
    asked: &Asked,
) -> Option<Offer<'w>> {
    let world = picture.world;
    let blueprint = world.rules.blueprints.get(offer.template);
    let (&Command::Recruit { settlement, .. }, Some(blueprint)) = (&offer.command, blueprint)
    else {
        return Some(offer.clone());
    };
    let least = ego.goal_engine.recruiting.empty_slot_value;
    let layout = blueprint.layout();
    let mut design = Design {
        template: Some(offer.template.clone()),
        units: blueprint.units().to_vec(),
    };
    for slot in 0..layout.kinds.len() {
        if layout.locked[slot] {
            continue;
        }
        let mut best: Option<(f32, Id)> = None;
        for unit in world.candidates(picture.player, settlement, &layout.kinds[slot]) {
            if !(world.unit_offered(picture.player, offer.building, &unit)).1 {
                continue;
            }
            design.units[slot] = Some(unit.clone());
            let recruiting = &ego.goal_engine.recruiting;
            let liked = recruiting.preference(design.units.iter().flatten(), &unit);
            let Some(alone) = alone(world, offer, &unit) else {
                continue;
            };
            let score = candidate(planner, ego, picture, &alone, asked, liked);
            if score > least && best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, unit));
            }
        }
        design.units[slot] = best.map(|(_, unit)| unit);
        if design.units[slot].is_none() && (layout.required[slot] || least < 0.0) {
            return None;
        }
    }
    let organization = world.design(settlement, &design)?;
    Some(Offer {
        cost: world.cost(offer.building, &organization),
        combat_value: strength_of(world, &organization),
        organization: Cow::Owned(organization),
        command: world.recruit_order(settlement, &design)?,
        ..offer.clone()
    })
}

/// A single `unit` as `offer`'s building would recruit it.
fn alone<'w>(world: &'w crate::World, offer: &Offer<'w>, unit: &Id) -> Option<Offer<'w>> {
    let (template, raised) = world.rules.raisable.get_key_value(unit)?;
    let organization = map::Organization {
        template: template.clone(),
        members: vec![world.lone_member(unit)?],
        ..raised.clone()
    };
    Some(Offer {
        template,
        cost: world.cost(offer.building, &organization),
        combat_value: strength_of(world, &organization),
        organization: Cow::Owned(organization),
        ..offer.clone()
    })
}

/// Its buildings that could queue something now, as a person would see
/// them: not busy, and with room in their queues for another item.
fn queueing<'a>(ego: &Ego, picture: &'a Picture) -> impl Iterator<Item = usize> + 'a {
    let world = picture.world;
    let most = ego.goal_engine.build_queue_max_items.max(1) as usize;
    (picture.buildings.iter().copied()).filter(move |&b| {
        let building = &world.buildings[b];
        !building.busy() && building.queue.len() < most
    })
}

/// What it's asking a recruit for.
enum Asked<'a> {
    /// What a request of the mood asks, for the thing it was made for.
    Specific(&'a Id),
    Military,
    /// A builder for a building a construct goal wants.
    Builder(&'a Id),
}

impl Asked<'_> {
    /// Whether `offer` answers it.
    fn answered_by(&self, offer: &Offer) -> bool {
        match *self {
            Asked::Specific(thing) => offer.templates().contains(&thing),
            Asked::Military => offer.combat_value > 0.0,
            Asked::Builder(building) => {
                offer.organization.unpacks.is_some()
                    || (offer.organization.members.iter()).any(|m| {
                        m.fighter
                            .as_ref()
                            .is_some_and(|f| f.builds.contains(building))
                    })
            }
        }
    }
}

/// Each think's recruit goals, made afresh from the mood's requests and
/// what its construct goals want built.
fn recruit(planner: &mut Planner, picture: &Picture, wanted: &[Id]) -> Vec<Goal> {
    let ego = planner.held_ego();
    let world = picture.world;
    let recruiting = &ego.goal_engine.recruiting;
    let offers = offers(&ego, picture);
    let listed: Vec<String> = (offers.iter())
        .map(|o| format!("{} {:.0}", o.template, o.combat_value))
        .collect();
    log::debug!("{}: recruits from {listed:?}", picture.player);
    if offers.is_empty() {
        return Vec::new();
    }
    // Whether settlers are candidates ([computer-players#recruit-settlers]).
    //
    // [computer-players#recruit-settlers]: ../../../../docs/spec/computer-players.toml
    let (free, camped) = world.sites_left();
    let settling = (free || recruiting.recruit_settlers_when_all_camped)
        && (free || camped || recruiting.recruit_settlers_when_all_settled);
    let mut requests: Vec<(f32, Asked)> = Vec::new();
    for request in &recruiting.specific_recruit_request {
        // Each thing it answers, once whatever recruits it.
        let mut things: Vec<&Offer> = Vec::new();
        for offer in offers.iter().filter(|o| answers(picture, request, o)) {
            if !things.iter().any(|t| t.template == offer.template) {
                things.push(offer);
            }
        }
        for thing in things {
            let priority = request_priority(&ego, picture, request, thing);
            if priority <= 0.0 && !thing.organization.lone() {
                continue;
            }
            for _ in 0..request.number_to_request {
                requests.push((priority, Asked::Specific(thing.template)));
            }
        }
    }
    for _ in 0..recruiting.num_military_goals {
        requests.push((0.0, Asked::Military));
    }
    requests.extend(wanted.iter().map(|b| (0.0, Asked::Builder(b))));
    requests.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut picked: HashMap<&Id, u32> = HashMap::new();
    let mut military_done = false;
    let mut made: Vec<Made> = Vec::new();
    for (priority, asked) in requests {
        let military = matches!(asked, Asked::Military);
        if military && military_done {
            continue;
        }
        let mut strength = 0.0;
        loop {
            let mut best: Option<(f32, &Offer)> = None;
            for offer in &offers {
                if !settling && money::settles(world, &offer.organization) {
                    continue;
                }
                let most = liking::most_per_think(&ego, world, offer.template);
                let fits = asked.answered_by(offer);
                if !fits || picked.get(offer.template).copied().unwrap_or(0) >= most {
                    continue;
                }
                let score = candidate(planner, &ego, picture, offer, &asked, 0.0);
                if score > 0.0 && best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, offer));
                }
            }
            let Some((_, offer)) = best else {
                break;
            };
            let nth = picked.entry(offer.template).or_default();
            *nth += 1;
            let key = Key::Recruit(offer.template.clone(), *nth);
            let (_, chosen) = (offers.iter())
                .filter(|o| o.template == offer.template)
                .map(|o| {
                    let drawn = draw(recruiting, world, o.building);
                    (drawn + planner.fuzz(recruiting.location_fuzziness), o)
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .expect("it has an offer");
            let Some(chosen) = filled(planner, &ego, picture, chosen, &asked) else {
                break;
            };
            // One with nowhere to be dropped isn't recruited this think.
            let Some((command, risk)) = delivered(planner, picture, &chosen) else {
                break;
            };
            // Its worth is weighed again, with a new random amount.
            let worth = candidate(planner, &ego, picture, &chosen, &asked, 0.0);
            strength += chosen.combat_value;
            made.push(Made {
                goal: Goal {
                    key,
                    priority: (priority + worth) * risk,
                    cost: chosen.cost,
                    work: Work::Order(command),
                },
                offer: chosen,
                military,
            });
            if !military || strength >= MILITARY_REQUEST {
                break;
            }
        }
        if military && strength > 0.0 {
            military_done = true;
        }
    }
    made.sort_by(|a, b| b.goal.priority.total_cmp(&a.goal.priority));
    made.truncate(recruiting.max_goals_per_think as usize);
    within_limits(&ego, picture, &made)
}

/// How much the building at `b` draws it to recruit there: more for each of
/// its settlement's structures, sites included, if it's the centre of one
/// ([computer-players#recruiter-choice]).
///
/// [computer-players#recruiter-choice]: ../../../../docs/spec/computer-players.toml
fn draw(recruiting: &Recruiting, world: &crate::World, b: usize) -> f32 {
    let structures = world.settlement_of(b).map(|s| world.structures_of(s));
    let each = |template: &Id| {
        let own = (recruiting.specific_building_bonus.iter())
            .filter(|s| s.building_ids.as_ref() == Some(template));
        recruiting.building_bonus + own.map(|s| s.bonus).sum::<f32>()
    };
    let structures = structures.into_iter().flatten();
    recruiting.base_value
        + structures
            .map(|i| each(&world.buildings[i].template))
            .sum::<f32>()
}

/// The priority of `request` for the thing `thing` recruits.
fn request_priority(ego: &Ego, picture: &Picture, request: &RecruitRequest, thing: &Offer) -> f32 {
    let property = request.property_ids.as_ref().filter(|p| !is_null(p));
    let n = liking::owned(picture, request.recruit_ids.as_ref(), property);
    let mut priority = request.base_priority
        + thing.worth(ego, picture, liking::Parts::MILITARY) * request.economic_value_multiplier
        - request.repeat_penalty * n as f32;
    if n == 0 {
        priority += request.one_time_bonus;
    }
    if is_hq(picture, thing) && !hq_with_room(picture, thing) {
        priority += request.hq_type_not_available_bonus;
    }
    priority
}

/// A recruit goal made, with what it recruits.
struct Made<'w> {
    goal: Goal,
    offer: Offer<'w>,
    /// Whether it was made for fighting strength.
    military: bool,
}

/// The goals of `made`, best first, that fit the side's limits along with
/// those kept before them, or that make room by disbanding something
/// ([computer-players#max-goals-per-think]).
///
/// [computer-players#max-goals-per-think]: ../../../../docs/spec/computer-players.toml
fn within_limits(ego: &Ego, picture: &Picture, made: &[Made]) -> Vec<Goal> {
    let world = picture.world;
    let after = |changes: &[Change]| world.preview_all(picture.player, changes).1;
    let mut kept: Vec<Change> = Vec::new();
    let mut held: Vec<usize> = Vec::new();
    let settled = world.sites_left() == (false, false);
    let mut wants_settlers =
        !(picture.organizations.iter()).any(|&r| money::are_settlers(world, r));
    let mut out = Vec::new();
    for Made {
        goal,
        offer,
        military,
    } in made
    {
        let mut goal = goal.clone();
        let recruit =
            Change::Commission(crate::Target::Building(offer.building), &offer.organization);
        let needs = world.commission_ledger(&offer.organization).upkeep;
        let before = after(&kept);
        if before.lacks_room(&needs).is_none() {
            kept.push(recruit);
            out.push(goal);
            continue;
        }
        // Only a goal for fighting strength makes room, or one for its
        // side's first settlers, whatever they replace
        // ([computer-players#disbanding-for-settlers]).
        //
        // [computer-players#disbanding-for-settlers]: ../../../../docs/spec/computer-players.toml
        let first = !military && wants_settlers && money::settles(world, &offer.organization);
        if !military && !first {
            continue;
        }
        let most = match first {
            true => f32::INFINITY,
            false => ego.goal_engine.recruiting.replace_company_cv_mult * offer.combat_value,
        };
        let replaced = (picture.organizations.iter().copied())
            .filter(|r| !held.contains(r) && replaceable(picture, *r, settled))
            .map(|r| (full_strength(world, r), r))
            .filter(|&(value, _)| value <= most)
            .filter(|&(_, r)| {
                let mut with = kept.clone();
                with.push(Change::Disband(r));
                // What it frees counts, not whether the recruit then fits.
                (before.limits.iter().zip(&after(&with).limits)).all(|(before, after)| {
                    let needed = needs.get(before.consumed.as_str());
                    needed <= 0.0 || after.room() - before.room() >= needed
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((_, r)) = replaced else {
            continue;
        };
        wants_settlers &= !first;
        held.push(r);
        kept.extend([Change::Disband(r), recruit]);
        let Work::Order(command) = goal.work else {
            unreachable!("a recruit goal gives an order");
        };
        goal.work = Work::Replace {
            organization: r,
            recruit: command,
        };
        out.push(goal);
    }
    out
}

/// How strong the organization at `r` is with every place filled and
/// unhurt, a hero counting as the unit its template names for the place
/// ([computer-players#disbanding-to-make-room]).
///
/// [computer-players#disbanding-to-make-room]: ../../../../docs/spec/computer-players.toml
pub(super) fn full_strength(world: &crate::World, r: usize) -> f32 {
    let o = &world.organizations[r];
    let named = || {
        let template = world.rules.raisable.get(&o.template)?;
        template.members.get(template.primary?)
    };
    (o.units.iter())
        .map(|&u| {
            let unit = &world.units[u];
            match named().filter(|_| world.is_hero(&unit.template)) {
                Some(captain) => world.template_value(&captain.template),
                None if unit.alive() => world.unit_value(u),
                None => world.template_value(&unit.template),
            }
        })
        .sum()
}

/// Whether the organization at `r` is one it would disband to make room:
/// it can be disbanded now, and doesn't build, mend or recruit, nor will
/// once its places are filled. Settlers go like any other once every site
/// is `settled`.
fn replaceable(picture: &Picture, r: usize, settled: bool) -> bool {
    let world = picture.world;
    let o = &world.organizations[r];
    let spare = settled && money::are_settlers(world, r);
    let works = o.unpacks.is_some()
        || (world.rules.recruit_lists).contains_key(&o.template)
        || !spare
            && (o.units.iter())
                .filter_map(|&u| world.units[u].fighter.as_ref())
                .any(|f| !f.builds.is_empty() || !f.repairs.is_empty());
    let disband = Command::Disband { organization: r };
    !works && world.check(picture.player, &disband).is_ok()
}

/// The order recruiting `offer` and what its priority is multiplied by
/// for the risk where it lands; none when it has nowhere to be dropped.
fn delivered(planner: &mut Planner, picture: &Picture, offer: &Offer) -> Option<(Command, f32)> {
    let world = picture.world;
    let recruiter = world.buildings[offer.building].position;
    match offer.carried {
        Carried::Out => Some((offer.command.clone(), 1.0)),
        Carried::Air => {
            let to = delivering::drop_at(planner, picture, offer.template, recruiter);
            let player = picture.player;
            log::debug!("{player}: drops {} at {to:?}", offer.template);
            let to = to?;
            let order = Command::Deliver {
                building: offer.building,
                template: offer.template.clone(),
                to,
            };
            Some((order, 1.0))
        }
        // Commissioned, as boats aren't yet sailed, but weighed as landed.
        Carried::Boat => {
            let r = &planner.ego().goal_engine.recruiting;
            let landing = delivering::landing(picture, recruiter, r);
            let harmless = offer.organization.unpacks.is_some() || offer.combat_value <= 0.0;
            let risky = landing.is_some_and(|l| delivering::risky(picture, l, r));
            let risk = match harmless && risky {
                true => r.non_combat_landing_high_risk_multiplier,
                false => 1.0,
            };
            Some((offer.command.clone(), risk))
        }
    }
}

/// Whether `offer` is what `request` asks for.
fn answers(picture: &Picture, request: &RecruitRequest, offer: &Offer) -> bool {
    let world = picture.world;
    let named = request.recruit_ids.as_ref() == Some(offer.template);
    let property = request.property_ids.as_ref().filter(|p| !is_null(p));
    named || property.is_some_and(|p| offer.templates().iter().any(|t| liking::has(world, t, p)))
}

fn is_null(id: &Id) -> bool {
    *id == "null"
}

/// Whether recruiting `offer` gives the side a headquarters.
fn is_hq(picture: &Picture, offer: &Offer) -> bool {
    let rules = &picture.world.rules;
    (rules.logistics.get(&offer.organization.template)).is_some_and(|l| l.attachments.is_some())
}

/// Whether the side has a headquarters of `offer`'s kind with room.
fn hq_with_room(picture: &Picture, offer: &Offer) -> bool {
    let world = picture.world;
    let building = offer
        .organization
        .unpacks
        .as_ref()
        .map(|u| &u.building.template);
    (world.hqs().iter())
        .filter(|h| h.owner == picture.player && Some(&h.building) == building)
        .any(|h| world.free_places(h) > 0)
}

/// What recruiting `offer` is worth as an answer to `asked`, with `liked`
/// for how it suits what it's to go with
/// ([computer-players#recruit-regiment-worth]).
///
/// [computer-players#recruit-regiment-worth]: ../../../../docs/spec/computer-players.toml
fn candidate(
    planner: &mut Planner,
    ego: &Ego,
    picture: &Picture,
    offer: &Offer,
    asked: &Asked,
    liked: f32,
) -> f32 {
    let r = &ego.goal_engine.recruiting;
    let world = picture.world;
    let o = &offer.organization;
    let military = matches!(asked, Asked::Military);
    let learnt = |kind: &Id| (planner.learning).recruit_factor(kind, world.time, &ego.learning);
    // What's learnt of a lone unit scales all it's worth, but a regiment's
    // only what each member brings.
    let (mut score, whole) = match &o.members[..] {
        [m] if o.lone() => {
            let worth = member_worth(ego, picture, o, m, military);
            (liked + worth, learnt(&m.template))
        }
        members => {
            let own = liking::priority(ego, picture, &o.template, false);
            let worths = (members.iter())
                .map(|m| member_worth(ego, picture, o, m, military) * learnt(&m.template));
            (liked + own + worths.sum::<f32>(), 1.0)
        }
    };
    // The economy's preview counts ammo and oil the side would run short
    // of at what buying them costs.
    let now = picture.money_rate();
    let (_, after) = world.preview(
        picture.player,
        Change::Commission(crate::Target::Building(offer.building), o),
    );
    let after = after.net.get(crate::economy::money(&world.rules.economy));
    if after < r.insufficient_income_level {
        score -= r.insufficient_income_penalty;
    } else if after < now {
        score -= r.decreased_income_penalty;
    }
    match asked {
        Asked::Military if offer.works() => score -= r.mismatching_builder_penalty,
        Asked::Builder(_) => score += r.matching_builder_bonus,
        _ => {}
    }
    if score > 0.0 {
        let upkeep = world.commission_ledger(o).upkeep;
        score += liking::excess(ego, picture, &upkeep);
        score += planner.fuzz(r.candidate_fuzziness);
    }
    score * whole
}

/// What the member `m` of `organization`, or a lone unit, is worth to
/// recruit before anything's learnt of its kind: for fighting strength when
/// `military`.
fn member_worth(
    ego: &Ego,
    picture: &Picture,
    organization: &map::Organization,
    m: &map::Member,
    military: bool,
) -> f32 {
    let r = &ego.goal_engine.recruiting;
    let world = picture.world;
    let (cv_mult, ratio_mult) = match military {
        true => (r.core_cv_multiplier, r.core_cv_ratio_multiplier),
        false => (r.support_cv_multiplier, r.support_cv_ratio_multiplier),
    };
    let cv = world.template_value(&m.template);
    let cost: f32 = (world.economy_of(&m.template).cost.iter())
        .map(|(_, amount)| amount)
        .sum();
    // Only an organization of one packed building unpacks, so it's this one.
    let unpacks = organization.unpacks.as_ref();
    let one = weighed(
        &m.template,
        unpacks.map(|u| &u.building.template),
        m.speed > 0.0,
    );
    let brings = liking::worth(
        ego,
        picture,
        picture.player,
        liking::Parts::ECONOMIC,
        &[one],
    );
    cv * cv_mult
        + cv / cost.max(1.0) * ratio_mult
        + brings * r.economic_value_multiplier
        + liking::priority(ego, picture, &m.template, false)
}

/// A goal for each technology its research buildings could start now.
fn research(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let ego = planner.ego();
    let world = picture.world;
    let mut out: Vec<Goal> = Vec::new();
    for b in queueing(ego, picture) {
        for item in world.research_list(b) {
            if world.researchable(picture.player, b, item) != Researchable::Ready {
                continue;
            }
            let key = Key::Research(item.technology.clone());
            if out.iter().any(|g| g.key == key) {
                continue;
            }
            out.push(Goal {
                key,
                priority: ego.goal_engine.research.priority(&item.technology),
                cost: world.research_cost(item),
                work: Work::Order(Command::Research {
                    building: b,
                    technology: item.technology.clone(),
                }),
            });
        }
    }
    out
}

/// A goal for each packed building, to drive it somewhere useful and
/// unpack it there.
fn unpack(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let world = picture.world;
    let u = planner.ego().goal_engine.unpacking.clone();
    let guarded = world.guard_zones(picture.player);
    let mut out = Vec::new();
    for &r in &picture.organizations {
        let o = &world.organizations[r];
        let Some(unpacks) = &o.unpacks else {
            continue;
        };
        // What's left of a regiment that lost its truck can't unpack.
        if world.truck(r).is_none() {
            continue;
        }
        let from = world.centre(r);
        let Some(here) = picture.region(from) else {
            continue;
        };
        let island = world.regions.regions[here].island;
        let steps = world.regions.steps(here);
        let mut candidates: Vec<usize> = (steps.iter().enumerate())
            .filter(|(_, s)| s.is_some_and(|s| s <= u.adjacent_region_depth))
            .map(|(i, _)| i)
            .collect();
        let on_island: Vec<usize> = (0..world.regions.regions.len())
            .filter(|&i| island.is_some() && world.regions.regions[i].island == island)
            .collect();
        for _ in 0..u.num_random_regions {
            if on_island.is_empty() {
                break;
            }
            let picked = *crate::pick(&on_island, planner.chance()).expect("not empty");
            if !candidates.contains(&picked) {
                candidates.push(picked);
            }
        }
        let before = planner.economy.unpacking.get(&r).copied();
        candidates.extend(before.filter(|b| !candidates.contains(b)));
        let template = &unpacks.building.template;
        let needs_supply = world.economy_of(template).supply_required;
        let step = placement_step(&unpacks.room);
        let facing = crate::packing::unpack_facing(map::UNPACKED_FACING);
        let fits = |at| {
            (!needs_supply || world.supplied(picture.player, at))
                && unguarded(&guarded, &Obstacle::new(at, facing, unpacks.room))
                && world.room_to_unpack(unpacks, at, map::UNPACKED_FACING)
        };
        let mut best: Option<(f32, usize, [f32; 2])> = None;
        for region in candidates {
            let Some(at) = find_spot(planner, world, region, step, fits) else {
                continue;
            };
            let mut score = u.base_priority
                - picture.enemy[region] * u.enemy_dynamic_influence_mult
                - picture.enemy_static[region] * u.enemy_static_influence_mult;
            score += friendly_bonus(&u, picture, at);
            let travel = crate::distance(from, at) * u.travel_distance_mult;
            score -= libm::powf(travel, u.travel_distance_exponent);
            score += planner.fuzz(u.fuzzy_factor);
            if before == Some(region) {
                score += u.inertia;
            }
            if best.is_none_or(|(b, ..)| score > b) {
                best = Some((score, region, at));
            }
        }
        let Some((priority, region, at)) = best else {
            continue;
        };
        planner.economy.unpacking.insert(r, region);
        out.push(Goal {
            key: Key::Unpack(r),
            priority: priority.max(0.001),
            cost: 0.0,
            work: Work::Sent {
                workers: vec![r],
                region,
                // To this think's spot, even if it's on its way to another
                // (`computer-players#unpack-region`).
                order: Command::Unpack {
                    organization: r,
                    at,
                    facing: map::UNPACKED_FACING,
                },
                busy: Vec::new(),
                bonus: 0.0,
                strength: escort_wanted(planner.ego(), picture, region),
            },
        });
    }
    out
}

/// What a truck's own buildings near `at` add to unpacking there: those
/// whose region's centre is in reach too, the further the more
/// (`computer-players#unpack-goal`).
fn friendly_bonus(u: &data::sai::Unpacking, picture: &Picture, at: [f32; 2]) -> f32 {
    let world = picture.world;
    let near = |p| crate::distance(p, at) < u.max_distance;
    let nearby: f32 = (picture.buildings.iter())
        .map(|&b| world.buildings[b].position)
        .filter(|&p| {
            near(p)
                && (world.regions.at(p))
                    .and_then(|i| world.regions.regions.get(i))
                    .is_some_and(|region| near(region.centre))
        })
        .map(|p| {
            u.max_friendly_building_bonus_per_building
                * libm::powf(crate::distance(p, at) / u.max_distance, u.distance_exponent)
        })
        .sum();
    nearby.min(u.max_friendly_building_bonus)
}

/// Whether `placed` keeps clear of every guard zone in `zones`, as where
/// each is and how far it reaches (`computer-players#spot-test`).
fn unguarded(zones: &[([f32; 2], f32)], placed: &Obstacle) -> bool {
    !zones.iter().any(|&(at, radius)| {
        let zone = Obstacle::new(at, placed.facing, data::Shape::Circle { radius });
        placed.overlaps(&zone)
    })
}

/// How far apart the points tried for something whose placement shape is
/// `shape` are: its radius, or its smaller half-side, and at least a tile.
pub(super) fn placement_step(shape: &data::Shape) -> f32 {
    let size = match *shape {
        data::Shape::Circle { radius } => radius,
        data::Shape::Rect { width, height } => width.min(height) / 2.0,
        data::Shape::Point => 0.0,
    };
    size.max(map::pathing::CELL_SIZE)
}

/// A spot in `region` where `fits`: the first that does of points in
/// rings round its centre, `step` apart, from a ring and angle drawn at
/// random, trying twice (`computer-players#spot-rings`).
pub(super) fn find_spot(
    planner: &mut Planner,
    world: &crate::World,
    region: usize,
    step: f32,
    fits: impl Fn([f32; 2]) -> bool,
) -> Option<[f32; 2]> {
    let centre = world.regions.regions.get(region)?.centre;
    let width = world.pathing.widest_patch() as f32;
    // The centre is one of them.
    let rings = ((0.75 * width / step).ceil() as usize).max(1);
    for _ in 0..2 {
        let first = crate::pick_index(planner.chance(), rings).expect("one or more");
        let angle = planner.chance() * std::f32::consts::TAU;
        for k in (first..rings).chain(0..first) {
            let points = (6 * k).max(1);
            for i in 0..points {
                let a = angle + i as f32 / points as f32 * std::f32::consts::TAU;
                let radius = k as f32 * step;
                let at = crate::at_angle(centre, a, radius);
                if world.regions.at(at) == Some(region) && fits(at) {
                    return Some(at);
                }
            }
        }
    }
    None
}

/// A goal for each detached company that isn't fighting, to attach it to
/// its side's first headquarters with room, however far
/// ([computer-players#attach-goal]).
///
/// [computer-players#attach-goal]: ../../../../docs/spec/computer-players.toml
fn attach(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let ego = planner.ego();
    let world = picture.world;
    let a = &ego.goal_engine.attach;
    let mut out = Vec::new();
    for r in world.detached(picture.player) {
        if !world.computer_may_order(r) {
            continue;
        }
        if !a.attach_when_engaged && !world.organizations[r].engaged.is_empty() {
            continue;
        }
        let Some(hq) = world.first_to_take(r) else {
            continue;
        };
        let template = &world.organizations[r].template;
        let priority =
            world.full_value(r) * a.cv_multiplier + liking::priority(ego, picture, template, true);
        out.push(Goal {
            key: Key::Attach(r),
            priority,
            cost: 0.0,
            // It leaves the company on whatever goal it serves.
            work: Work::Order(Command::AttachTo {
                organization: r,
                hq,
            }),
        });
    }
    out
}

/// A goal for each region where it builds: the building weighed heaviest
/// at the spot it finds there that a builder of its own can put up, for any
/// of the builders that can; and the builders it asks for.
fn construct(planner: &mut Planner, picture: &Picture) -> (Vec<Goal>, Vec<Id>) {
    let ego = planner.held_ego();
    let c = &ego.goal_engine.construction;
    let world = picture.world;
    let has: Vec<usize> = (picture.organizations.iter().copied())
        .filter(|&r| world.organizations[r].unpacks.is_none() && !world.buildable(r).is_empty())
        .collect();
    let buildable = buildable(&ego, picture, &has);
    let cities = city_zones(world);
    let weigh = |template: &Id, at: [f32; 2]| {
        building_worth(&ego, picture, template, at)
            + defence_bonus(&ego, picture, &cities, template, at)
    };
    // The regions it builds in, supplied or not, since supply is the spot's
    // to meet: all of them, or those holding a building it builds to defend.
    let mut by_region: BTreeSet<usize> = Default::default();
    if c.construct_in_all_regions {
        by_region.extend(0..world.regions.regions.len());
    }
    by_region.extend(
        (0..world.buildings.len())
            .filter(|&b| to_defend(c, picture, b))
            .filter_map(|b| picture.region(world.buildings[b].position)),
    );
    let explored = explored(picture);
    by_region.retain(|&region| explored[region]);
    let purse = Purse::new(&ego, picture);
    let can_build = |template: &Id| has.iter().any(|&r| world.buildable(r).contains(template));
    let guarded = world.guard_zones(picture.player);
    let (mut out, mut wanted) = (Vec::new(), Vec::new());
    for region in by_region {
        let able = |template: &Id| -> Vec<usize> {
            (has.iter().copied())
                .filter(|&r| world.buildable(r).contains(template))
                .collect()
        };
        let strength = escort_wanted(&ego, picture, region);
        // A site of the building it settled on, still going up at its
        // spot, keeps the choice and is worked on rather than built again.
        let kept = (planner.economy.sites.get(&region))
            .and_then(|(template, at)| Some((template.clone(), site_at(picture, template, *at)?)));
        // While what it last settled on is out of reach it's idle, and a
        // centre can count on the reserve only once its site's going up
        // ([computer-players#idle-for-money],
        // [computer-players#settlement-reserved-resources]).
        //
        // [computer-players#idle-for-money]: ../../../../docs/spec/computer-players.toml
        // [computer-players#settlement-reserved-resources]: ../../../../docs/spec/computer-players.toml
        if let Some((template, _)) = planner.economy.sites.get(&region) {
            let settles = kept.is_some() && world.rules.zones.centres.contains_key(template);
            if !purse.reaches(world.site_cost(template), settles) {
                continue;
            }
        }
        if let Some((template, b)) = kept {
            let piece = Piece::Building(b);
            let priority = weigh(&template, world.buildings[b].position);
            let mut workers = able(&template);
            workers.retain(|&r| world.mend_target(r, piece).is_some());
            let Some(&organization) = workers.first() else {
                continue;
            };
            let busy = (workers.iter().copied())
                .filter(|&r| world.organizations[r].task.mending == Some(piece))
                .collect();
            out.push(Goal {
                key: Key::Construct(region),
                priority,
                // Though it's been paid for
                // ([computer-players#construct-goal-cost]).
                //
                // [computer-players#construct-goal-cost]: ../../../../docs/spec/computer-players.toml
                cost: world.site_cost(&template),
                work: Work::Sent {
                    workers,
                    region,
                    order: Command::Repair {
                        organization,
                        piece,
                    },
                    busy,
                    // computer-players#construct-in-progress
                    bonus: c.construct_in_progress_bonus,
                    strength,
                },
            });
            continue;
        }
        // Each building weighed at the spot it finds for it here: the
        // heaviest of all, and the heaviest its own builders can build.
        let mut best: Option<(f32, &Id)> = None;
        let mut own: Option<(f32, &Id, [f32; 2])> = None;
        for template in &buildable {
            let Some(at) = spot_for(planner, picture, &guarded, region, template) else {
                continue;
            };
            let weight = weigh(template, at);
            // Nor is one whose worth has no value built.
            if weight <= 0.0 || weight.is_nan() {
                continue;
            }
            if best.is_none_or(|(b, _)| weight > b) {
                best = Some((weight, template));
            }
            if can_build(template) && own.is_none_or(|(b, ..)| weight > b) {
                own = Some((weight, template, at));
            }
        }
        // The best of all needing a builder it hasn't got asks for one.
        if let Some((_, template)) = best
            && own.is_none_or(|(_, t, _)| t != template)
        {
            wanted.push(template.clone());
        }
        let Some((weight, template, at)) = own else {
            continue;
        };
        let workers = able(template);
        let organization = workers[0];
        planner.economy.sites.insert(region, (template.clone(), at));
        // Build flares on places in the region raise whichever it builds,
        // until its site stands, but for one that has to stand on something
        // ([computer-players#construct-flare-on-thing]).
        //
        // [computer-players#construct-flare-on-thing]: ../../../../docs/spec/computer-players.toml
        let anywhere = !world.rules.zones.required.contains_key(template);
        let flared = (planner.flares.heeded().iter())
            .filter(|f| f.asks == Asks::Build && f.on.is_none() && f.region == Some(region))
            .filter(|_| anywhere);
        out.push(Goal {
            key: Key::Construct(region),
            priority: weight + strongest(flared),
            cost: world.site_cost(template),
            work: Work::Sent {
                workers,
                region,
                order: Command::Build {
                    organization,
                    template: template.clone(),
                    at,
                    facing: map::UNPACKED_FACING,
                },
                busy: Vec::new(),
                bonus: 0.0,
                strength,
            },
        });
    }
    (out, wanted)
}

/// Which regions its side has itself explored any ground of
/// ([computer-players#construct-goal]).
///
/// [computer-players#construct-goal]: ../../../../docs/spec/computer-players.toml
fn explored(picture: &Picture) -> Vec<bool> {
    let world = picture.world;
    let own = [picture.player];
    let mut out = vec![false; world.regions.regions.len()];
    let side = world.pathing.side as i32;
    for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
        let at = crate::Tile { x, y }.centre();
        if world.seen_with(&own, at) != Seen::Unexplored
            && let Some(region) = world.regions.at(at)
        {
            out[region] = true;
        }
    }
    out
}

/// A spot in `region` for a building of `template`, with room for it, clear
/// of the enemy guard zones `guarded`, and in its side's supply where it
/// has to be: for one that has to stand on something, the first free one
/// of those ([computer-players#required-object-ids]).
///
/// [computer-players#required-object-ids]: ../../../../docs/spec/computer-players.toml
fn spot_for(
    planner: &mut Planner,
    picture: &Picture,
    guarded: &[([f32; 2], f32)],
    region: usize,
    template: &Id,
) -> Option<[f32; 2]> {
    let world = picture.world;
    let c = &planner.ego().goal_engine.construction;
    let needs_supply = c.construct_in_supply_only || world.economy_of(template).supply_required;
    let shape = (world.rules.buildable.get(template))
        .and_then(|b| b.obstacle.as_ref())
        .map_or(data::Shape::Point, |o| o.shape);
    let placed = shape.padded(world.rules.building_padding);
    let facing = crate::packing::unpack_facing(map::UNPACKED_FACING);
    let allowed = |at: [f32; 2]| {
        (!needs_supply || world.supplied(picture.player, at))
            && unguarded(guarded, &Obstacle::new(at, facing, placed))
    };
    let fits = |at: [f32; 2]| {
        allowed(at) && world.room_to_build(picture.player, template, at, map::UNPACKED_FACING)
    };
    if let Some(needed) = world.rules.zones.required.get(template) {
        let allies = world.sharing_sight(picture.player);
        return (world.free_markers(needed))
            .filter(|&p| world.prop_seen_with(&allies, p) != Seen::Unexplored)
            .map(|p| world.props[p].position)
            .filter(|&at| world.regions.at(at) == Some(region) && allowed(at))
            .find(|&at| {
                let facing = map::UNPACKED_FACING;
                let clear = world.clear_site(picture.player, template, at, facing, &[]);
                clear.is_some()
            });
    }
    find_spot(planner, world, region, placement_step(&placed), fits)
}

/// Every building its side could build now: what its builders `has` can
/// build, and what those its buildings offer now could, less those the map
/// bars or whose requirements aren't met
/// (`computer-players#num-military-goals`).
fn buildable(ego: &Ego, picture: &Picture, has: &[usize]) -> Vec<Id> {
    let world = picture.world;
    let mut all: Vec<Id> = Vec::new();
    let offers = offers(ego, picture);
    let offered = (offers.iter())
        .flat_map(|o| o.organization.members.iter())
        .flat_map(|m| m.fighter.iter().flat_map(|f| f.builds.iter().cloned()));
    for template in has.iter().flat_map(|&r| world.buildable(r)).chain(offered) {
        if !all.contains(&template)
            && !world.barred(picture.player, &template)
            && world.meets_requirements(picture.player, &template)
        {
            all.push(template);
        }
    }
    all
}

/// What a building of `template` at `at` is worth to it to build.
fn building_worth(ego: &Ego, picture: &Picture, template: &Id, at: [f32; 2]) -> f32 {
    let one = liking::to_build(picture.world, template, Some(at));
    // How far off it is counts only for one that has to stand on something
    // ([computer-players#worth-uses]).
    //
    // [computer-players#worth-uses]: ../../../../docs/spec/computer-players.toml
    let parts = liking::Parts {
        distance: picture.world.rules.zones.required.contains_key(template),
        ..liking::Parts::KEPT
    };
    liking::worth(ego, picture, picture.player, parts, &[one])
        + liking::priority(ego, picture, template, false)
        + liking::excess(ego, picture, &picture.world.economy_of(template).upkeep)
}

/// Whether the building at `b` gives its region something to defend
/// ([computer-players#construct-region-things]).
///
/// [computer-players#construct-region-things]: ../../../../docs/spec/computer-players.toml
fn to_defend(c: &data::sai::Construction, picture: &Picture, b: usize) -> bool {
    let world = picture.world;
    let building = &world.buildings[b];
    if building.owner != picture.player || building.gone() || world.stood_as(b).is_some() {
        return false;
    }
    let template = &building.template;
    let recruits = world.rules.recruit_lists.contains_key(template);
    let researches = world.rules.research_lists.contains_key(template);
    let works = building.standing() && !building.busy();
    (c.construct_to_defend_cities && building.zone.is_some())
        || (works && c.construct_to_defend_recruiters && recruits)
        || (works && c.construct_to_defend_research && researches)
}

/// Each city centre standing, with its zone.
pub(super) fn city_zones(world: &crate::World) -> Vec<(usize, std::sync::Arc<map::Zone>)> {
    (world.buildings.iter().enumerate())
        .filter(|(_, b)| !b.gone())
        .filter_map(|(c, b)| Some((c, world.pathing.zone(b.position, b.zone?))))
        .collect()
}

/// What a building of `template` at `at` gains as a defence: in its own
/// side's supply, and in a city's zone, less the more of its side's and
/// allies' buildings already defend that city
/// (`computer-players#defence-bonuses`).
pub(super) fn defence_bonus(
    ego: &Ego,
    picture: &Picture,
    cities: &[(usize, std::sync::Arc<map::Zone>)],
    template: &Id,
    at: [f32; 2],
) -> f32 {
    let world = picture.world;
    if !defends(world, template) {
        return 0.0;
    }
    let c = &ego.goal_engine.construction;
    let player = picture.player;
    let mut bonus = 0.0;
    // An ally's supply doesn't count here.
    let supplied = (world.buildings.iter())
        .any(|b| b.owner == player && b.supply.zone.as_ref().is_some_and(|z| z.holds(at)));
    if supplied {
        bonus += c.construct_supply_defense_bonus;
    }
    if let Some((city, zone)) = cities.iter().find(|(_, z)| z.holds(at)) {
        let defenders = (world.occupying(*city, zone, |_| true))
            .filter(|&(t, _)| match t {
                crate::Target::Building(b) => {
                    let building = &world.buildings[b];
                    world.sides.friendly(player, building.owner)
                        && !building.constructing
                        && world
                            .regiment_of(crate::targets::Thing::Building(b))
                            .is_none()
                }
                crate::Target::Unit(_) => false,
            })
            .count();
        let n = 1.0 + defenders as f32;
        bonus += c.construct_city_defense_max_bonus
            * libm::powf(1.0 / n, c.construct_city_defense_exponent);
    }
    bonus
}

/// Whether a building of `template` is a defence: it has strength of its
/// own or in the aircraft it keeps, or defends itself
/// (`computer-players#defence-buildings`).
fn defends(world: &crate::World, template: &Id) -> bool {
    let rules = &world.rules;
    let stocked = (rules.airfields.get(template))
        .is_some_and(|a| a.stock.iter().any(|s| world.template_value(s) > 0.0));
    world.template_value(template) > 0.0
        || stocked
        || (rules.buildable.get(template)).is_some_and(|b| b.fighter.notice.is_some())
}

/// Its site of a building of `template` at `at`, if one stands there.
fn site_at(picture: &Picture, template: &Id, at: [f32; 2]) -> Option<usize> {
    let world = picture.world;
    (picture.buildings.iter().copied())
        .find(|&b| world.buildings[b].constructing && stands_at(world, b, template, at))
}

/// Whether the building it settled on for `region` has been placed at its
/// spot, still going up or not.
pub(super) fn site_placed(planner: &Planner, picture: &Picture, region: usize) -> bool {
    (planner.economy.sites.get(&region)).is_some_and(|(template, at)| {
        (picture.buildings.iter()).any(|&b| stands_at(picture.world, b, template, *at))
    })
}

/// Whether the building at `b` is one of `template` placed at `at`.
fn stands_at(world: &crate::World, b: usize, template: &Id, at: [f32; 2]) -> bool {
    let building = &world.buildings[b];
    building.template == *template
        && crate::within(building.position, at, map::pathing::CELL_SIZE / 2.0)
}

#[cfg(test)]
mod tests {
    use data::Id;
    use data::sai::{ActorPriority, Ego};

    use super::{Asked, Offer};
    use crate::computer::tests::{mood, planner};
    use crate::testing::{self, kind};
    use crate::{Planner, World};

    /// A liking of `value` for whatever has `property`, less `penalty` for
    /// each owned.
    fn liking(property: &str, value: f32, penalty: f32) -> ActorPriority {
        ActorPriority {
            property_ids: Some(Id::from(property)),
            value,
            repeat_penalty: penalty,
            ..Default::default()
        }
    }

    /// A mood that weighs recruits by their combat value and `likings`
    /// alone.
    fn weighs(likings: Vec<ActorPriority>) -> Ego {
        let mut ego = mood();
        let r = &mut ego.goal_engine.recruiting;
        (r.support_cv_multiplier, r.support_cv_ratio_multiplier) = (1.0, 0.0);
        (r.economic_value_multiplier, r.decreased_income_penalty) = (0.0, 0.0);
        ego.goal_engine.actor_priority = likings;
        ego
    }

    /// `organization` as building 0 offers it.
    fn offer<'w>(w: &World, organization: &'w map::Organization) -> Offer<'w> {
        let template = &organization.template;
        Offer {
            building: 0,
            template,
            cost: w.cost(0, organization),
            combat_value: super::strength_of(w, organization),
            organization: std::borrow::Cow::Borrowed(organization),
            carried: super::Carried::Out,
            command: testing::commission(0, template.as_str()),
        }
    }

    /// What `p` makes of recruiting `organization` at building 0.
    fn weighed(p: &mut Planner, w: &World, organization: &map::Organization) -> f32 {
        let ego = p.held_ego();
        let picture = super::Picture::new(w, 1, &mut Vec::new());
        let asked = Asked::Specific(&organization.template);
        super::candidate(p, &ego, &picture, &offer(w, organization), &asked, 0.0)
    }

    // computer-players#spot-rings
    #[test]
    fn spots_are_tried_in_rings_a_step_apart_counting_the_centre() {
        let mut w = testing::open_ground();
        let centre = [40.0, 40.0];
        let region = map::Region {
            centre,
            neighbours: Vec::new(),
            island: None,
        };
        let regions = map::Regions::laid_out(&w.pathing, vec![region]);
        w.regions = std::sync::Arc::new(regions);
        let reach = 0.75 * w.pathing.widest_patch() as f32;
        for step in [2.0, 4.0, reach * 2.0] {
            let tried = std::cell::RefCell::new(std::collections::BTreeMap::new());
            let found = super::find_spot(&mut planner(vec![mood()]), &w, 0, step, |at| {
                let ring = crate::distance(at, centre) / step;
                assert!((ring - ring.round()).abs() < 0.01, "{ring}");
                *tried.borrow_mut().entry(ring.round() as usize).or_insert(0) += 1;
                false
            });
            assert_eq!(found, None);
            // All of them are tried twice over.
            let rings = (reach / step).ceil() as usize;
            let expected = (0..rings).map(|k| (k, 2 * (6 * k).max(1)));
            assert_eq!(tried.into_inner(), expected.collect(), "{step}");
        }
    }

    // computer-players#recruit-regiment-worth, computer-players#owned-count
    #[test]
    fn a_recruits_liking_adds_up_its_own_and_each_members() {
        let mut w = testing::economy();
        let company = testing::raised_company(&mut w, 1);
        w.rules
            .kinds
            .insert("company".into(), kind(&["engineer", "crew"]));
        w.rules.kinds.insert("soldier".into(), kind(&["engineer"]));
        let ego = |p| weighs(vec![liking(p, 600.0, 10000.0)]);
        let weighed = |w: &World, p| weighed(&mut planner(vec![ego(p)]), w, &company);
        // The company and its three soldiers.
        assert_eq!(weighed(&w, "engineer"), 4.0 * 600.0);
        assert_eq!(weighed(&w, "crew"), 600.0);
        // One owned counts for itself and each of its soldiers too.
        let r = w.add_organization(&company);
        assert_eq!(weighed(&w, "engineer"), 4.0 * (600.0 - 4.0 * 10000.0));
        assert_eq!(weighed(&w, "crew"), 600.0 - 10000.0);
        // Those lost don't.
        let lost = w.organizations[r].units[0];
        w.kill(lost);
        assert_eq!(weighed(&w, "engineer"), 4.0 * (600.0 - 3.0 * 10000.0));
    }

    // computer-players#recruit-regiment-worth, computer-players#learning-recruit-applied
    #[test]
    fn whats_learnt_scales_only_the_members_it_was_learnt_of() {
        let mut w = testing::economy();
        let mut company = testing::raised_company(&mut w, 1);
        company.members.truncate(2);
        company.members[1].template = "medic".into();
        // Neither has combat value, so what's learnt can't go by it.
        w.rules.kinds.insert("company".into(), kind(&["crew"]));
        w.rules.kinds.insert("soldier".into(), kind(&["rifle"]));
        w.rules.kinds.insert("medic".into(), kind(&["aid"]));
        let ego = weighs(vec![
            liking("crew", 700.0, 0.0),
            liking("rifle", 100.0, 0.0),
            liking("aid", 100.0, 0.0),
        ]);
        let mut p = planner(vec![ego]);
        assert_eq!(weighed(&mut p, &w, &company), 900.0);
        p.learning.note_loss("soldier", w.time);
        assert_eq!(weighed(&mut p, &w, &company), 700.0 + 50.0 + 100.0);
        // A member worth less than nothing pulls the rest down.
        let mut ego = weighs(vec![liking("crew", 700.0, 0.0), liking("aid", -100.0, 0.0)]);
        ego.goal_engine.recruiting.decreased_income_penalty = 20.0;
        ego.goal_engine.recruiting.insufficient_income_level = f32::MAX;
        ego.goal_engine.recruiting.insufficient_income_penalty = 30.0;
        assert_eq!(weighed(&mut planner(vec![ego]), &w, &company), 570.0);
    }

    // computer-players#owned-count
    #[test]
    fn what_a_truck_unpacks_into_counts_by_kind_alone() {
        let mut w = testing::economy();
        w.rules.kinds.insert("truck".into(), kind(&["hq"]));
        w.rules
            .kinds
            .insert("depot".into(), kind(&["hq", "stands"]));
        testing::owned_truck(&mut w, 1, [30.0, 30.0]);
        let owned = |w: &World, kind: Option<&str>, property: Option<&str>| {
            let picture = super::Picture::new(w, 1, &mut Vec::new());
            let id = |s: Option<&str>| s.map(Id::from);
            super::liking::owned(&picture, id(kind).as_ref(), id(property).as_ref())
        };
        assert_eq!(owned(&w, Some("truck"), None), 1);
        assert_eq!(owned(&w, Some("depot"), None), 1);
        assert_eq!(owned(&w, None, Some("hq")), 1);
        assert_eq!(owned(&w, None, Some("stands")), 0);
        assert_eq!(owned(&w, None, None), 0);
        // Nor does a building count as its truck by property.
        w.rules.kinds.insert("house".into(), kind(&["stands"]));
        w.rules.packing.insert("house".into(), testing::packs());
        assert_eq!(owned(&w, Some("truck"), None), 2);
        assert_eq!(owned(&w, None, Some("hq")), 1);
    }

    // computer-players#thing-worth
    #[test]
    fn a_regiments_truck_or_what_it_unpacks_into_counts_once() {
        let ego = mood();
        let parts = super::liking::Parts::ECONOMIC;
        // What a truck bringing 12 money is worth in a regiment and alone,
        // to recruit and once owned, unpacking into a depot bringing `depot`.
        let worths = |depot: f32| {
            ["regiment_hq", "truck"].map(|template| {
                let mut w = testing::economy();
                let brings = data::Economy {
                    production: testing::amounts(&[("money", depot)]),
                    ..Default::default()
                };
                w.rules.economies.insert("depot".into(), brings);
                let mut hq = testing::truck();
                hq.template = template.into();
                hq.owner = 1;
                hq.place([30.0, 30.0], [0.0, 1.0]);
                let r = w.add_organization(&hq);
                let picture = super::Picture::new(&w, 1, &mut Vec::new());
                let owned = super::liking::things(&picture, crate::Piece::Organization(r));
                let owned = super::liking::worth(&ego, &picture, 1, parts, &owned);
                (offer(&w, &hq).worth(&ego, &picture, parts), owned)
            })
        };
        let [poor, even, rich] = [0.0, 12.0, 50.0].map(worths);
        for [regiment, lone] in [poor, even, rich] {
            assert_eq!(regiment, lone);
            assert_eq!(regiment.0, regiment.1);
        }
        // The better of the two, whichever that is.
        assert!(poor[0].0 > 0.0);
        assert!(rich[0].0 > poor[0].0);
    }

    // computer-players#owned-count
    #[test]
    fn a_regiment_still_counts_once_its_truck_has_unpacked() {
        let mut w = testing::economy();
        w.rules.kinds.insert("house".into(), kind(&["hq"]));
        let own = Id::from("regiment_hq_unpacked");
        let hq = Id::from("hq");
        w.rules.kinds.insert(own.clone(), kind(&["hq"]));
        let r = testing::stored_hq(&mut w);
        w.rules
            .kinds
            .insert(w.organizations[r].template.clone(), kind(&["hq"]));
        let picture = super::Picture::new(&w, 1, &mut Vec::new());
        assert_eq!(super::liking::owned(&picture, None, Some(&hq)), 2);
    }

    #[test]
    fn a_defence_gains_in_its_own_supply_and_less_in_a_city_already_defended() {
        let mut w = crate::construction::tests::engineers();
        let at = [20.0, 20.0];
        let bonus = |w: &crate::World, template: &str| {
            let picture = super::Picture::new(w, 1, &mut Vec::new());
            let cities = super::city_zones(w);
            let ego = data::sai::Ego::default();
            super::defence_bonus(&ego, &picture, &cities, &Id::from(template), at)
        };
        let bunker = w.rules.buildable.get_mut(&Id::from("bunker")).unwrap();
        bunker.fighter.notice = Some(5.0);
        assert_eq!(bonus(&w, "bunker"), 0.0);
        // Its enemy's supply is no help.
        let zone = |w: &crate::World| Some(w.pathing.zone(at, 10.0));
        w.add_buildings(&[testing::building(20, 2, [60.0, 60.0])]);
        let theirs = w.buildings.len() - 1;
        w.buildings[theirs].supply.zone = zone(&w);
        assert_eq!(bonus(&w, "bunker"), 0.0);
        w.buildings[theirs].owner = 1;
        assert_eq!(bonus(&w, "bunker"), 400.0);
        // A building that isn't a defence gains nothing.
        assert_eq!(bonus(&w, "house"), 0.0);
        // Anyone's city adds, less for each armed building of its side's
        // already there.
        let mut centre = testing::building(21, 2, at);
        centre.zone = Some(10.0);
        w.add_buildings(&[centre]);
        assert_eq!(bonus(&w, "bunker"), 600.0);
        testing::rate(&mut w, "tower", 50.0);
        w.add_buildings(&[testing::building_of("tower", 22, 1, [24.0, 20.0])]);
        assert_eq!(bonus(&w, "bunker"), 500.0);
    }

    #[test]
    fn a_truck_counts_its_buildings_whose_region_centre_is_in_reach() {
        let mut w = testing::economy();
        let side = w.pathing.size();
        let centre = |x: f32| map::Region {
            centre: [x, side / 2.0],
            neighbours: Vec::new(),
            island: None,
        };
        let regions = vec![centre(side / 4.0), centre(side * 3.0 / 4.0)];
        w.regions = std::sync::Arc::new(map::Regions::laid_out(&w.pathing, regions));
        let u = data::sai::Unpacking::default();
        let bonus = |w: &crate::World, at| {
            let picture = super::Picture::new(w, 1, &mut Vec::new());
            super::friendly_bonus(&u, &picture, at)
        };
        // Just inside the left half, 20 from a spot in the right half.
        let near = [side / 2.0 - 1.0, side / 2.0];
        w.buildings[0].position = near;
        let at = [near[0] + 20.0, near[1]];
        // Its region's centre is too far from the spot.
        assert_eq!(bonus(&w, at), 0.0);
        // In reach of a spot in its own half, the further the more.
        let at = [near[0] - 15.0, near[1]];
        assert_eq!(bonus(&w, at), 100.0);
    }
}
