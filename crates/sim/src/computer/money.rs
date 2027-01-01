//! What a computer player can spend: "Money" in
//! `docs/spec/computer-players.toml`.

use data::sai::Ego;

use super::picture::Picture;
use super::planner::{Goal, Work, settlements_held};
use crate::{Command, Piece, World};

/// What its side has to spend at one planning think.
#[derive(Debug, Clone, Copy)]
pub(super) struct Purse {
    pub stockpile: f32,
    /// The income a goal can count on besides.
    pub income: f32,
    /// What only settling may spend
    /// ([computer-players#settlement-reserved-resources]).
    ///
    /// [computer-players#settlement-reserved-resources]: ../../../../docs/spec/computer-players.toml
    pub reserved: f32,
}

impl Purse {
    pub fn new(ego: &Ego, picture: &Picture) -> Purse {
        let world = picture.world;
        let r = &ego.goal_engine.resource_management;
        let reserves = r.settlement_reserved_resources_amt > 0.0
            && world.time <= r.settlement_reserved_resources_time
            && settlements_held(world, picture.player)
                < r.settlement_reserved_resources_max_settlements
            && matches!(world.sites_left(), (true, _) | (_, true));
        Purse {
            stockpile: world.stockpile(picture.player),
            income: picture.money_rate().max(0.0) * r.saving_time_limit / 60.0,
            reserved: match reserves {
                true => r.settlement_reserved_resources_amt,
                false => 0.0,
            },
        }
    }

    /// The money there has to be for `goal` to be paid for.
    pub fn needed(&self, world: &World, goal: &Goal) -> f32 {
        match goal.cost > 0.0 && !settling(world, goal) {
            true => goal.cost + self.reserved,
            false => goal.cost,
        }
    }

    /// Whether something at `cost`, which can use the reserve if it
    /// `settles`, is within reach, income and all, as a think opens
    /// ([computer-players#idle-for-money]).
    ///
    /// [computer-players#idle-for-money]: ../../../../docs/spec/computer-players.toml
    pub fn reaches(&self, cost: f32, settles: bool) -> bool {
        let held = if settles { 0.0 } else { self.reserved };
        cost <= 0.0 || cost + held <= self.stockpile + self.income
    }
}

/// Whether `goal` builds a settlement's centre, its site placed or not, or
/// recruits settlers.
fn settling(world: &World, goal: &Goal) -> bool {
    let recruits = match &goal.work {
        Work::Sent {
            order: Command::Build { template, .. },
            ..
        } => return world.rules.zones.centres.contains_key(template),
        Work::Sent {
            order:
                Command::Repair {
                    piece: Piece::Building(b),
                    ..
                },
            ..
        } => {
            let template = &world.buildings[*b].template;
            return world.rules.zones.centres.contains_key(template);
        }
        Work::Order(recruit) | Work::Replace { recruit, .. } => match recruit {
            Command::Recruit { template, .. }
            | Command::Commission { template, .. }
            | Command::Deliver { template, .. } => world.rules.raisable.get(template),
            _ => None,
        },
        _ => None,
    };
    recruits.is_some_and(|o| settles(world, o))
}

/// Whether `organization` are settlers: some member builds settlement
/// centres ([computer-players#recruit-settlers]).
///
/// [computer-players#recruit-settlers]: ../../../../docs/spec/computer-players.toml
pub(super) fn settles(world: &World, organization: &map::Organization) -> bool {
    (organization.members.iter())
        .filter_map(|m| m.fighter.as_ref())
        .any(|f| builds_centres(world, &f.builds))
}

/// Whether the organization at `r` are settlers, arrived or not.
pub(super) fn are_settlers(world: &World, r: usize) -> bool {
    (world.organizations[r].units.iter())
        .filter_map(|&u| world.units[u].fighter.as_ref())
        .any(|f| builds_centres(world, &f.builds))
}

fn builds_centres(world: &World, builds: &[data::Id]) -> bool {
    (builds.iter()).any(|t| world.rules.zones.centres.contains_key(t))
}
