//! Which companies a computer player's heroes lead: "Heroes" in
//! `docs/spec/computer-players.toml`.

use tgdata::Id;
use tgdata::sai::Ego;

use super::economy;
use super::picture::Picture;
use super::planner::{Goal, Key, Planner, Work};
use crate::{Command, World};

/// Adds to `goals`, weighed already, the one giving a hero a company or a
/// better one, if any does: only one a think does, each weighed against the
/// last ([computer-players#one-hero-a-think]).
///
/// [computer-players#one-hero-a-think]: ../../../../docs/spec/computer-players.toml
pub(super) fn add(planner: &mut Planner, picture: &Picture, goals: &mut Vec<Goal>) {
    let world = picture.world;
    if world.heroes(picture.player).is_empty() {
        return;
    }
    let ego = planner.held_ego();
    let companies = Companies::of(picture);
    let mut found: Option<Goal> = None;
    for pooled in world.heroes(picture.player) {
        let hero = &pooled.hero;
        let least = found.as_ref().map_or(f32::NEG_INFINITY, |g| g.priority);
        let present = (picture.organizations.iter().copied())
            .find(|&r| world.led_by(r).is_some_and(|h| h.hero == *hero));
        let (key, chosen) = match present {
            Some(r) if world.may_detach_hero(picture.player, r).is_ok() => (
                Key::MoveHero(hero.clone()),
                better(&ego, world, &companies, hero, r, least),
            ),
            None if world.hero_available(picture.player, hero) => (
                Key::AttachHero(hero.clone()),
                first(&ego, world, &companies, hero, least),
            ),
            _ => continue,
        };
        let Some((score, organization)) = chosen else {
            continue;
        };
        let priority = planner.weigh_one(&ego, &key, score);
        if priority <= 0.0 {
            continue;
        }
        let order = Command::AttachHero {
            organization,
            hero: hero.clone(),
        };
        found = Some(Goal {
            key,
            priority,
            cost: 0.0,
            work: Work::Order(order),
        });
    }
    goals.extend(found);
    goals.sort_by(|a, b| b.priority.total_cmp(&a.priority));
}

/// The companies of a side no hero leads
/// ([computer-players#hero-candidates]).
///
/// [computer-players#hero-candidates]: ../../../../docs/spec/computer-players.toml
struct Companies {
    /// Those that could take one now.
    ready: Vec<usize>,
    /// The rest.
    waiting: Vec<usize>,
}

impl Companies {
    fn of(picture: &Picture) -> Companies {
        let world = picture.world;
        let (ready, waiting) = (picture.organizations.iter().copied())
            .filter(|&r| world.organizations[r].leader.is_some() && world.led_by(r).is_none())
            .partition(|&r| world.may_change_captain(r).is_ok());
        Companies { ready, waiting }
    }

    /// The one best for `hero` of those that could take one now, scoring
    /// more than `least`.
    fn best(&self, ego: &Ego, world: &World, hero: &Id, least: f32) -> Option<(f32, usize)> {
        (self.ready.iter())
            .map(|&r| (score(ego, world, r, hero), r))
            .filter(|&(score, _)| score > least)
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
    }
}

/// The company for `hero` to lead first, unless it had better wait for one
/// that can't take it now ([computer-players#hero-choice]).
///
/// [computer-players#hero-choice]: ../../../../docs/spec/computer-players.toml
fn first(
    ego: &Ego,
    world: &World,
    companies: &Companies,
    hero: &Id,
    least: f32,
) -> Option<(f32, usize)> {
    let best = companies.best(ego, world, hero, least.max(0.0))?;
    let most = (companies.waiting.iter())
        .map(|&r| strength_score(ego, world, r))
        .fold(f32::NEG_INFINITY, f32::max);
    let patience = ego.goal_engine.heroes.wait_for_out_of_supply_mult;
    (best.0 * patience >= most).then_some(best)
}

/// The company for `hero` to leave the one at `present` for
/// ([computer-players#hero-choice]).
///
/// [computer-players#hero-choice]: ../../../../docs/spec/computer-players.toml
fn better(
    ego: &Ego,
    world: &World,
    companies: &Companies,
    hero: &Id,
    present: usize,
    least: f32,
) -> Option<(f32, usize)> {
    let own = score(ego, world, present, hero) * ego.goal_engine.heroes.move_hero_mult;
    companies.best(ego, world, hero, least.max(own))
}

/// What the company at `r` scores as one for `hero` to lead
/// ([computer-players#hero-company-score]).
///
/// [computer-players#hero-company-score]: ../../../../docs/spec/computer-players.toml
fn score(ego: &Ego, world: &World, r: usize, hero: &Id) -> f32 {
    let organization = &world.organizations[r];
    let blueprint = world.rules.blueprints.get(&organization.template);
    let units = (organization.design.as_deref()).or_else(|| Some(blueprint?.units()));
    // The hero itself is in the captain's slot of a company it leads.
    let led = (blueprint.and_then(|b| b.primary())).filter(|_| world.led_by(r).is_some());
    let others = (units.into_iter().flatten().enumerate())
        .filter(|&(slot, _)| Some(slot) != led)
        .filter_map(|(_, unit)| unit.as_ref());
    strength_score(ego, world, r) + ego.goal_engine.recruiting.preference(others, hero)
}

/// The part of the score of the company at `r` that's the same for any hero.
fn strength_score(ego: &Ego, world: &World, r: usize) -> f32 {
    let h = &ego.goal_engine.heroes;
    h.base_priority + economy::full_strength(world, r) * h.organization_cv_mult
}
