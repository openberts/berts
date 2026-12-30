//! What a computer player upgrades its buildings into: "Upgrading" in
//! `docs/spec/computer-players.toml`.

use std::collections::HashSet;

use tgdata::Id;
use tgdata::sai::Ego;

use super::flares::mend_on;
use super::liking::{self, Parts};
use super::money::Purse;
use super::picture::Picture;
use super::planner::{Goal, Key, Planner, Work};
use super::structures;
use crate::{Command, Piece, World};

/// A goal for each upgrade each of its buildings could have now
/// ([computer-players#upgrade-goal]).
///
/// [computer-players#upgrade-goal]: ../../../../docs/spec/computer-players.toml
pub(super) fn goals(planner: &mut Planner, picture: &Picture) -> Vec<Goal> {
    let ego = planner.held_ego();
    let (world, player) = (picture.world, picture.player);
    let purse = Purse::new(&ego, picture);
    let mut out = Vec::new();
    for &b in &picture.buildings {
        for template in world.upgrades_offered(b).0 {
            let cost = world.site_cost(template);
            let orderable = world.may_upgrade(player, b, template).is_ok()
                && !world.barred(player, template)
                && world.meets_requirements(player, template);
            if !orderable || !purse.reaches(cost) {
                continue;
            }
            let priority =
                gain(&ego, picture, b, template) + template_bonus(planner, world, b, template);
            // Nor is one whose worth has no value made.
            if priority <= 0.0 || priority.is_nan() {
                continue;
            }
            out.push(Goal {
                key: Key::Upgrade(b, template.clone()),
                priority: priority + mend_on(planner.flares.heeded(), Piece::Building(b)),
                cost,
                work: Work::Order(Command::Upgrade {
                    building: b,
                    template: template.clone(),
                }),
            });
        }
    }
    out
}

/// What the building at `b` becoming one of `template` gains, whatever its
/// settlement follows ([computer-players#upgrade-priority]).
///
/// [computer-players#upgrade-priority]: ../../../../docs/spec/computer-players.toml
fn gain(ego: &Ego, picture: &Picture, b: usize, template: &Id) -> f32 {
    let (world, player) = (picture.world, picture.player);
    let building = &world.buildings[b];
    let old = liking::things(picture, Piece::Building(b));
    // It's weighed as standing in the old one's place.
    let new = liking::One {
        standing: true,
        settlement: false,
        own: old[0].own.clone(),
        ..liking::to_build(world, template, Some(building.position))
    };
    let without = world.ledger(player).without(&world.building_ledger(b));
    let balance = without.balance(&world.rules.economy);
    let worth = |one: &[liking::One]| liking::worth(ego, picture, player, Parts::KEPT, one);
    let gained = picture.as_though(balance, || worth(&[new]) - worth(&old));
    let liked = |template: &Id, existing| liking::priority(ego, picture, &[template], existing);
    gained + liked(template, false) - liked(&building.template, true)
        + liking::excess(ego, picture, &world.economy_of(template).upkeep)
}

/// What the template its settlement follows adds to the building at `b`
/// becoming one of `template`.
fn template_bonus(planner: &Planner, world: &World, b: usize, template: &Id) -> f32 {
    let Some(s) = world.home_settlement(b) else {
        return 0.0;
    };
    let room = planner.structures.room(world, s);
    if let Some(room) = room.filter(|_| world.settlement_of(b).is_some()) {
        return room.upgrade;
    }
    let follows = planner.structures.followed(world.settlements[s].id);
    follows.map_or(0.0, |t| {
        structures::bonus(&world.rules.zones, t, &structures::had(world, s), template)
    })
}

/// The settlements that needed room and have had it made as a think's
/// orders are given ([computer-players#room-made-once]).
///
/// [computer-players#room-made-once]: ../../../../docs/spec/computer-players.toml
#[derive(Default)]
pub(super) struct Made(HashSet<usize>);

impl Made {
    /// Whether goal `key`, worth `worth`, is only for making room that's been
    /// made; noting that it makes it if not.
    pub fn already(&mut self, planner: &Planner, world: &World, key: &Key, worth: f32) -> bool {
        let (Key::Upgrade(b, _) | Key::Destroy(Piece::Building(b))) = *key else {
            return false;
        };
        let Some(s) = world.home_settlement(b) else {
            return false;
        };
        let Some(room) = planner.structures.room(world, s) else {
            return false;
        };
        let added = match key {
            Key::Destroy(_) => planner.structures.clearing(world, b),
            _ if world.settlement_of(b).is_some() => room.upgrade,
            _ => 0.0,
        };
        let weights = planner.ego().goal_engine.weights(key.kind());
        let added = added * weights.map_or(1.0, |w| w.multiplier);
        let made = self.0.contains(&s);
        if made && worth - added <= 0.0 {
            return true;
        }
        self.0.insert(s);
        false
    }
}
