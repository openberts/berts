//! How one planning think shares its units out among its goals, and
//! which goals it carries out.

use std::collections::{BTreeMap, HashMap, HashSet};

use tgdata::AirJob;

use super::fighting::Told;
use super::money::Purse;
use super::picture::{self, Picture, combat_value};
use super::planner::{Approach, Goal, Key, Member, Planner, STILL_HEADED, Work, weighted};
use super::{air, economy, fighting, giving, liking, route, upgrading};
use crate::{Command, Order, Piece, Refused, Shelled, World};

/// How near an attack's target a unit gives it no direction to come from.
const ON_TARGET: f32 = 0.0001;

/// What the goals of one think come to.
pub(super) struct Chosen {
    pub orders: Vec<Command>,
    /// The goal each unit serves.
    pub serving: HashMap<Member, Key>,
    /// The goals that count as carried out.
    pub carried: Vec<Key>,
    /// What it sent air attacks at, each with how many orders go out up
    /// to its own.
    pub struck: Vec<(Piece, usize)>,
    /// The region blocking the way to an attack, once for each unit kept
    /// off one by it.
    pub blocked: Vec<usize>,
    /// Gifts to allies, sent apart from the orders.
    pub gifts: Vec<Command>,
    /// The requests for money, by the side asking, there was none left for.
    pub unpaid: Vec<(u32, f32)>,
    /// What each goal carried out set its units to.
    pub works: HashMap<Key, Work>,
    /// The region each explore goal carried out chose.
    pub explored: HashMap<Key, usize>,
    /// The units sent to recover, in turn.
    pub recover: Vec<Recovery>,
    /// What each organization has had on its goal once these orders are
    /// given.
    pub told: HashMap<usize, Told>,
    /// The goals reacting may look at again, each with its stored worth.
    pub settled: Vec<(Goal, f32)>,
    pub fights: Fights,
}

/// The strength each of a plan's fights has, as it changes until the next
/// ([computer-players#linked-strength-changes]).
///
/// [computer-players#linked-strength-changes]: ../../../../docs/spec/computer-players.toml
#[derive(Default)]
pub(super) struct Fights(HashMap<Key, Fight>);

struct Fight {
    strength: f32,
    /// The fights a unit on this one counts in, itself included.
    linked: Vec<Key>,
}

impl Fights {
    /// The strength fight `key` has.
    #[cfg(test)]
    pub fn strength(&self, key: &Key) -> Option<f32> {
        self.0.get(key).map(|f| f.strength)
    }

    /// Has every fight that a unit on `key` counts in have `strength` more.
    pub fn count(&mut self, key: &Key, strength: f32) {
        let linked = self.0.get(key).map(|f| f.linked.clone());
        for other in linked.unwrap_or_default() {
            if let Some(fight) = self.0.get_mut(&other) {
                fight.strength += strength;
            }
        }
    }
}

/// An organization sent to recover, whose place is yet to be chosen.
pub(super) struct Recovery {
    pub organization: usize,
    /// The middle of the region of the goal that sends it while it stays on
    /// it, or `None` on its recover goal.
    pub from: Option<[f32; 2]>,
    /// How many of the think's other orders go before its own.
    pub after: usize,
}

/// The units a goal sends to recover before it gives its orders.
#[derive(Default)]
struct SentBack {
    units: Vec<usize>,
    /// Whether that's the whole goal called back, which gives no orders.
    whole: bool,
}

/// Shares the units out among `goals`, highest first, then again among
/// those that come out worth anything, which are carried out.
pub(super) fn choose(planner: &Planner, picture: &Picture, goals: Vec<Goal>) -> Chosen {
    let mut board = Board::new(planner, picture, goals);
    board.settle_all();
    board.share_again();
    board.carry_out()
}

/// The units a goal calls back to recover between plans.
pub(super) struct Recall {
    pub key: Key,
    pub units: Vec<usize>,
    /// Whether that's the whole goal called back.
    pub whole: bool,
    /// The middle of the goal's region.
    pub from: Option<[f32; 2]>,
}

/// What those of the last plan's goals in `looking` still carried out call
/// back, by the rules a plan goes by
/// ([computer-players#recover-while-reacting]).
///
/// [computer-players#recover-while-reacting]: ../../../../docs/spec/computer-players.toml
pub(super) fn recalls(planner: &Planner, picture: &Picture, looking: &HashSet<Key>) -> Vec<Recall> {
    let (mut goals, stored): (Vec<Goal>, _) = planner.settled().iter().cloned().unzip();
    for goal in &mut goals {
        follow(picture, goal);
    }
    let mut board = Board::new(planner, picture, goals);
    // Losses are measured from what the plan stored, and with the strength
    // it left.
    board.stored = stored;
    for (g, goal) in board.goals.iter().enumerate() {
        if let Some(fight) = planner.fights().0.get(&goal.key) {
            board.strength[g] = fight.strength;
        }
    }
    (0..board.goals.len())
        .filter_map(|g| {
            let key = board.goals[g].key.clone();
            if !looking.contains(&key) || !planner.carried_out(&key) {
                return None;
            }
            let place = board.place(g);
            let SentBack { units, whole } = board.sent_back(g, place);
            Some(Recall {
                key,
                units,
                whole,
                from: place.map(|region| picture.centre(region)),
            })
        })
        .collect()
}

/// Puts `goal`, if it's a fight over a thing still there, in the region the
/// thing stands in now ([computer-players#goal-places]).
///
/// [computer-players#goal-places]: ../../../../docs/spec/computer-players.toml
fn follow(picture: &Picture, goal: &mut Goal) {
    if let (Key::AttackThing(piece) | Key::DefendThing(piece), Work::Force { region, .. }) =
        (&goal.key, &mut goal.work)
        && !gone(picture.world, *piece)
        && let Some(now) = picture.region(picture.world.middle(*piece))
    {
        *region = now;
    }
}

/// Whether `piece` no longer exists: one unpacked into its building does.
fn gone(world: &World, piece: Piece) -> bool {
    match piece {
        Piece::Organization(r) => world.gone_for_good(r),
        Piece::Building(b) => world.buildings[b].gone(),
    }
}

/// The point the units of an attack goal in `region` come at, `None` for one
/// on a thing that's gone ([computer-players#attack-congruency],
/// [computer-players#congruency-scope]).
///
/// [computer-players#attack-congruency]: ../../../../docs/spec/computer-players.toml
/// [computer-players#congruency-scope]: ../../../../docs/spec/computer-players.toml
fn target_point(
    picture: &Picture,
    key: &Key,
    approach: Approach,
    region: usize,
) -> Option<[f32; 2]> {
    let world = picture.world;
    match (key, approach) {
        (&Key::AttackThing(piece), _) => (!gone(world, piece)).then(|| world.middle(piece)),
        (_, Approach::Onto(piece)) if !gone(world, piece) => Some(world.middle(piece)),
        _ => Some(picture.centre(region)),
    }
}

/// What each of `goals` is worth as a think starts.
#[cfg(test)]
pub(super) fn stored_at_start(planner: &Planner, picture: &Picture, goals: Vec<Goal>) -> Vec<f32> {
    Board::new(planner, picture, goals).stored
}

/// `goals` in the order settling leaves them in, each with its stored worth
/// and its units, before units are shared again.
#[cfg(test)]
pub(super) fn settled(
    planner: &Planner,
    picture: &Picture,
    goals: Vec<Goal>,
) -> Vec<(Key, f32, Vec<Member>)> {
    let mut board = Board::new(planner, picture, goals);
    board.settle_all();
    (board.order.iter())
        .map(|&g| {
            let key = board.goals[g].key.clone();
            (key, board.stored[g], board.members[g].clone())
        })
        .collect()
}

/// The strength each fight of `goals` has as a think starts.
#[cfg(test)]
pub(super) fn strength_at_start(
    planner: &Planner,
    picture: &Picture,
    goals: Vec<Goal>,
) -> Vec<f32> {
    Board::new(planner, picture, goals).strength
}

/// What goal `g` of `goals` is worth with the units `set` on it.
#[cfg(test)]
pub(super) fn worth_with(
    planner: &Planner,
    picture: &Picture,
    goals: Vec<Goal>,
    g: usize,
    set: &[Member],
) -> f32 {
    Board::new(planner, picture, goals).worth(g, set)
}

/// The goals of one think and the units each holds as they're settled.
struct Board<'a> {
    planner: &'a Planner,
    picture: &'a Picture<'a>,
    goals: Vec<Goal>,
    /// The goals in order, highest first: by priority to start with, then as
    /// settling moves them ([computer-players#settled-goal-reordering]).
    ///
    /// [computer-players#settled-goal-reordering]: ../../../../docs/spec/computer-players.toml
    order: Vec<usize>,
    members: Vec<Vec<Member>>,
    /// The goal holding each unit.
    holder: HashMap<Member, usize>,
    /// The units on the goal they served before the think all through it.
    kept: HashSet<Member>,
    /// Each goal's stored worth: with the units it held at the start of
    /// the think, then with those it ends up with once it's settled, when 0
    /// or less means it isn't carried out.
    stored: Vec<f32>,
    /// For each fight, the steps from its region to every other.
    steps: Vec<Option<Vec<Option<u32>>>>,
    /// For each fight, the others it's linked to.
    linked: Vec<Vec<usize>>,
    /// The strength of the units on each fight and those it's linked to at
    /// the start of the think, as units joining and leaving have changed it
    /// since ([computer-players#linked-strength-changes]).
    ///
    /// [computer-players#linked-strength-changes]: ../../../../docs/spec/computer-players.toml
    strength: Vec<f32>,
    /// Every unit, and each one's place in it.
    all: Vec<Member>,
    slot: HashMap<Member, usize>,
    units: Vec<Facts>,
    /// For each goal that takes any unit it fits, how each unit in `units`
    /// fits it.
    fits: Vec<Vec<Fit>>,
    /// Whether each goal has its place in the queue it needs one in.
    placed: Vec<bool>,
    /// What this think has queued at each building.
    queued: HashMap<usize, usize>,
    /// Which regions hold an enemy building that blocks a way.
    blocking: Vec<bool>,
    /// What blocks each unit's way to each attack it was checked for.
    ways: HashMap<(usize, Member), Option<usize>>,
    /// What blocks the way from region to region, as found so far.
    routes: HashMap<(usize, usize), Option<usize>>,
    blocked: Vec<usize>,
    /// Whether the side has no supply anywhere, which makes its attacks
    /// worth more.
    unsupplied: bool,
    purse: Purse,
}

/// What a think needs to know of one of its units, worked out once.
struct Facts {
    /// What its strength counts for in a fight.
    strength: f32,
    /// How much of that has the property of each element the mood lists,
    /// for forces in general and then for those sent at walls.
    mixed: [Vec<f32>; 2],
    builder: bool,
    region: Option<usize>,
    /// Where it stands.
    at: [f32; 2],
}

/// How a unit fits a goal.
#[derive(Clone, Copy, Default)]
struct Fit {
    serves: bool,
    /// Seconds it takes to get there, unless it can't move or the goal has
    /// no place ([computer-players#goal-places]).
    ///
    /// [computer-players#goal-places]: ../../../../docs/spec/computer-players.toml
    seconds: Option<f32>,
    /// What the goal's preferences make of it.
    preference: liking::Preference,
    /// Its combat value, for a goal whose worth grows with it.
    combat: f32,
    /// Its worth as an explore goal's explorer.
    explorer: f32,
}

impl<'a> Board<'a> {
    fn new(planner: &'a Planner, picture: &'a Picture<'a>, goals: Vec<Goal>) -> Self {
        let n = goals.len();
        let world = picture.world;
        let combat = &planner.ego().goal_engine.combat;
        let steps: Vec<Option<Vec<Option<u32>>>> = (goals.iter())
            .map(|goal| match goal.work {
                Work::Force { region, .. } => Some(world.regions.steps(region)),
                _ => None,
            })
            .collect();
        let linked = linked_goals(planner, picture, &goals);
        let planes = air::planes(picture, &[AirJob::Offensive, AirJob::Recon]);
        let reaches = bombard_reaches(picture);
        let owned: HashSet<Member> = goals.iter().filter_map(|g| g.work.own()).collect();
        let all: Vec<Member> = (picture.organizations.iter())
            .map(|&r| Member::Organization(r))
            .chain(
                (picture.buildings.iter().map(|&b| Member::Building(b)))
                    .filter(|m| reaches.contains_key(m) || owned.contains(m)),
            )
            .chain(
                planes
                    .iter()
                    .map(|&(base, berth)| Member::Plane { base, berth }),
            )
            .collect();
        let units = member_facts(picture, combat, &all);
        let slot = (all.iter().enumerate()).map(|(i, &m)| (m, i)).collect();
        let fits = goal_fits(planner, picture, &goals, &all, &reaches);
        let mut order: Vec<usize> = (0..n).rev().collect();
        order.sort_by(|&a, &b| ranked(goals[b].priority).total_cmp(&ranked(goals[a].priority)));
        let mut board = Board {
            planner,
            picture,
            order,
            members: vec![Vec::new(); n],
            holder: HashMap::new(),
            kept: HashSet::new(),
            stored: vec![0.0; n],
            steps,
            linked,
            strength: vec![0.0; n],
            all,
            slot,
            units,
            fits,
            placed: vec![false; n],
            queued: HashMap::new(),
            blocking: route::blocking(picture),
            ways: HashMap::new(),
            routes: HashMap::new(),
            blocked: Vec::new(),
            unsupplied: !world.supply_somewhere(picture.player),
            purse: Purse::new(planner.ego(), picture),
            goals,
        };
        // Each goal starts the think with the units it held at the end of
        // the last.
        let index: HashMap<Key, usize> = (board.goals.iter().enumerate())
            .map(|(g, goal)| (goal.key.clone(), g))
            .collect();
        // But what a recruit goal disbands is the recruit goal's from the
        // start ([computer-players#disbanding-to-make-room]).
        //
        // [computer-players#disbanding-to-make-room]: ../../../../docs/spec/computer-players.toml
        let disbanding: HashMap<Member, usize> = (board.goals.iter().enumerate())
            .filter(|(_, goal)| matches!(goal.work, Work::Replace { .. }))
            .filter_map(|(g, goal)| Some((goal.work.own()?, g)))
            .collect();
        for m in board.all.clone() {
            if let Some(&g) = disbanding.get(&m) {
                board.holder.insert(m, g);
                board.members[g].push(m);
                continue;
            }
            let held = planner.served(m).and_then(|k| index.get(k));
            if let Some(&g) = held
                && board.serves(g, m)
            {
                board.holder.insert(m, g);
                board.members[g].push(m);
            }
        }
        board.kept = (board.holder.keys().copied())
            .filter(|m| !disbanding.contains_key(m))
            .collect();
        board.strength = (0..n)
            .map(|g| {
                (std::iter::once(&g).chain(&board.linked[g]))
                    .map(|&h| board.strength_of(&board.members[h]))
                    .sum()
            })
            .collect();
        let (counted, off) = board.let_go();
        for g in 0..n {
            let set = &board.members[g];
            board.stored[g] = board.worth_as(g, set, set, board.strength[g] + counted[g]);
        }
        for (strength, off) in board.strength.iter_mut().zip(off) {
            *strength -= off;
        }
        board
    }

    /// What the units of fights gone idle or ended since the last think
    /// leave with each goal: strength its stored worth at the start of this
    /// one still counts, and strength it's short of from then on
    /// ([computer-players#idle-goal-strength]).
    ///
    /// [computer-players#idle-goal-strength]: ../../../../docs/spec/computer-players.toml
    fn let_go(&self) -> (Vec<f32>, Vec<f32>) {
        let (planner, picture) = (self.planner, self.picture);
        let mut counted = vec![0.0; self.goals.len()];
        let mut off = counted.clone();
        let mut idle: BTreeMap<&Key, f32> = BTreeMap::new();
        for &m in &self.all {
            if let Some(key) = planner.served(m)
                && !self.goals.iter().any(|goal| goal.key == *key)
            {
                *idle.entry(key).or_default() += self.strength(m);
            }
        }
        for (key, strength) in idle {
            let near =
                |attack, from| fights_near(planner, picture, &self.goals, attack, from).into_iter();
            match *key {
                Key::Attack(region) | Key::Defend(region) => {
                    let place = planner.place_in_order(key);
                    for g in near(matches!(key, Key::Attack(_)), region) {
                        if planner.place_in_order(&self.goals[g].key) < place {
                            counted[g] += strength;
                        }
                    }
                }
                Key::AttackThing(piece) | Key::DefendThing(piece)
                    if !gone(picture.world, piece) =>
                {
                    let Some(from) = planner.fighting.made_in(key) else {
                        continue;
                    };
                    for g in near(matches!(key, Key::AttackThing(_)), from) {
                        off[g] += strength;
                    }
                }
                _ => {}
            }
        }
        (counted, off)
    }

    /// Whether unit `r` could serve goal `g` at all.
    fn serves(&self, g: usize, r: Member) -> bool {
        match &self.goals[g].work {
            Work::Order(_) | Work::Orders(_) | Work::Gift { .. } => false,
            Work::Recover { organization } | Work::Replace { organization, .. } => {
                Member::Organization(*organization) == r
            }
            work @ (Work::Pack { .. } | Work::GiveThing { .. }) => work.own() == Some(r),
            Work::Force { .. }
            | Work::Sent { .. }
            | Work::Explore { .. }
            | Work::AirAttack { .. }
            | Work::Bombard { .. }
            | Work::Repair { .. } => self.fit(g, r).serves,
        }
    }

    fn fit(&self, g: usize, r: Member) -> Fit {
        self.fits[g][self.slot[&r]]
    }

    fn strength(&self, r: Member) -> f32 {
        self.units[self.slot[&r]].strength
    }

    /// Has goal `g` and the fights it's linked to have `strength` more.
    fn count(&mut self, g: usize, strength: f32) {
        self.strength[g] += strength;
        for &h in &self.linked[g] {
            self.strength[h] += strength;
        }
    }

    /// Puts unit `r`, on no goal, on goal `g`.
    fn join(&mut self, g: usize, r: Member) {
        self.kept.remove(&r);
        self.holder.insert(r, g);
        self.members[g].push(r);
        self.count(g, self.strength(r));
    }

    /// Takes unit `r` off the goal holding it, if any, which it answers.
    fn leave(&mut self, r: Member) -> Option<usize> {
        self.kept.remove(&r);
        let h = self.holder.remove(&r)?;
        self.members[h].retain(|&m| m != r);
        self.count(h, -self.strength(r));
        Some(h)
    }

    /// Goal `g`'s worth carried out by the best one of `set`, each starting
    /// from what `base` makes of how it fits.
    fn best_single(&self, g: usize, set: &[Member], base: impl Fn(&Fit) -> f32) -> f32 {
        let ego = self.planner.ego();
        let weights = ego.goal_engine.weights(self.goals[g].key.kind());
        (set.iter())
            .map(|&r| {
                let fit = self.fit(g, r);
                let travel = liking::travel_factor(ego, fit.seconds.unwrap_or(0.0));
                let p = fit.preference;
                let multiplier = p.multiplier * liking::goal_multiplier(weights, p.once);
                (base(&fit) + p.value) * multiplier * travel
            })
            .fold(0.0, f32::max)
    }

    /// What `worth` to goal `g` comes to with the units `set` on it, by how
    /// it likes them and how far those `travelling` have to go.
    fn liked(&self, g: usize, set: &[Member], travelling: &[Member], worth: f32) -> f32 {
        let ego = self.planner.ego();
        let (mut value, mut multiplier, mut once) = (0.0, 1.0, 0);
        let (mut seconds, mut movers) = (0.0, 0);
        for &r in set {
            let fit = self.fit(g, r);
            value += fit.preference.value;
            multiplier *= fit.preference.multiplier;
            once |= fit.preference.once;
        }
        for &r in travelling {
            let fit = self.fit(g, r);
            seconds += fit.seconds.unwrap_or(0.0);
            movers += fit.seconds.is_some() as usize;
        }
        let weights = ego.goal_engine.weights(self.goals[g].key.kind());
        multiplier *= liking::goal_multiplier(weights, once);
        let travel = liking::travel_factor(ego, seconds / movers.max(1) as f32);
        (worth + value) * multiplier * travel
    }

    /// The combat value of the units `set` as goal `g` counts it.
    fn combat(&self, g: usize, set: &[Member]) -> f32 {
        set.iter().map(|&r| self.fit(g, r).combat).sum()
    }

    /// Whether unit `r` could build or unpack for goal `g`.
    fn works(&self, g: usize, r: Member) -> bool {
        match (&self.goals[g].work, r) {
            (Work::Sent { workers, .. }, Member::Organization(r)) => workers.contains(&r),
            _ => false,
        }
    }

    /// Whether unit `r` could join goal `g` as it stands: nothing escorts a
    /// goal before it has its builder or truck
    /// ([computer-players#escort-units]).
    ///
    /// [computer-players#escort-units]: ../../../../docs/spec/computer-players.toml
    fn could_join(&self, g: usize, r: Member) -> bool {
        let led = || self.members[g].iter().any(|&m| self.works(g, m));
        let escort = matches!(self.goals[g].work, Work::Sent { .. }) && !self.works(g, r);
        self.serves(g, r) && (!escort || led())
    }

    /// Whether unit `r` is a builder on construct goal `g`, whose site has
    /// been placed.
    fn building(&self, g: usize, r: Member) -> bool {
        let (Key::Construct(region), Work::Sent { order, .. }) =
            (&self.goals[g].key, &self.goals[g].work)
        else {
            return false;
        };
        // One it was sent to place may have been since.
        self.works(g, r)
            && (!matches!(order, Command::Build { .. })
                || economy::site_placed(self.planner, self.picture, *region))
    }

    /// Goal `g`'s worth with the units `set` on it.
    fn worth(&self, g: usize, set: &[Member]) -> f32 {
        let more = self.strength_of(set) - self.strength_of(&self.members[g]);
        self.worth_as(g, set, set, self.strength[g] + more)
    }

    /// Goal `g`'s worth with the units `set` on it, going by how far those
    /// `travelling` have to go, and for a fight by the strength `on` it.
    fn worth_as(&self, g: usize, set: &[Member], travelling: &[Member], on: f32) -> f32 {
        let goal = &self.goals[g];
        // Whatever's on it, or if nothing is.
        if goal.priority.is_nan() {
            return liking::NO_VALUE;
        }
        let ego = self.planner.ego();
        match &goal.work {
            Work::Order(_) | Work::Orders(_) | Work::Gift { .. } => goal.priority,
            Work::GiveThing { member: None, .. } => goal.priority,
            Work::Pack { .. } | Work::GiveThing { .. } => {
                self.best_single(g, set, |_| goal.priority)
            }
            Work::Recover { .. } => self.best_single(g, set, |_| 0.0),
            // With what it disbands or without
            // ([computer-players#own-thing-lost]).
            //
            // [computer-players#own-thing-lost]: ../../../../docs/spec/computer-players.toml
            Work::Replace { .. } => goal.priority,
            // [computer-players#construct-in-progress] adds the bonus before
            // the escorts' curve, preferences and travel.
            //
            // [computer-players#construct-in-progress]: ../../../../docs/spec/computer-players.toml
            Work::Sent {
                workers,
                busy,
                bonus,
                strength,
                ..
            } => {
                let on = |of: &[usize]| organizations(set).filter(|(_, r)| of.contains(r)).count();
                let working = on(workers);
                if working == 0 {
                    return 0.0;
                }
                let factor = match goal.key {
                    // Its builders count again once the goal holds them.
                    Key::Construct(_) => {
                        let most = ego.goal_engine.construction.construct_max_multiplier;
                        let held = self.holder.values().filter(|&&h| h == g).count();
                        builder_factor(most, held + working)
                    }
                    _ => 1.0,
                };
                let bonus = if on(busy) > 0 { *bonus } else { 0.0 };
                let mix = strength.map_or(1.0, |_| self.mix(set, false));
                let curve = strength.map_or(1.0, |s| s.factor(self.combat(g, set), mix));
                self.liked(g, set, travelling, (goal.priority * factor + bonus) * curve)
            }
            // Its worth grows with the strength of its bombarders
            // ([computer-players#bombard-worth]).
            //
            // [computer-players#bombard-worth]: ../../../../docs/spec/computer-players.toml
            Work::Bombard { .. } if set.is_empty() => 0.0,
            Work::Bombard { .. } => {
                let balancing = ego.goal_engine.combat.bombardement.balancing_constant;
                let shells = self.combat(g, set) / balancing.max(f32::MIN_POSITIVE);
                self.liked(g, set, travelling, goal.priority * shells)
            }
            // An explore goal is worth what its explorer is to it, nothing
            // with none ([computer-players#explore-worth]).
            //
            // [computer-players#explore-worth]: ../../../../docs/spec/computer-players.toml
            Work::Explore { .. } => self.best_single(g, set, |fit| fit.explorer),
            // [computer-players#air-attack-worth].
            //
            // [computer-players#air-attack-worth]: ../../../../docs/spec/computer-players.toml
            Work::AirAttack { .. } if set.is_empty() => 0.0,
            Work::AirAttack { .. } => {
                let air = &ego.goal_engine.combat.air_attacks;
                let each = air.extra_planes_multiplier_per_plane;
                let factor = nearing(air.extra_planes_multiplier_max, each, set.len());
                self.liked(g, set, travelling, goal.priority * factor)
            }
            Work::Repair { .. } if set.is_empty() => 0.0,
            Work::Repair { .. } => {
                let most = ego.goal_engine.construction.construct_max_multiplier;
                self.liked(
                    g,
                    set,
                    travelling,
                    goal.priority * builder_factor(most, set.len()),
                )
            }
            Work::Force {
                strength,
                attack,
                walled,
                region,
                approach,
                ..
            } => {
                // An attack with no units holds the bonus in full, which
                // keeps far units off it ([computer-players#supply-bonus-holds-units-off]).
                //
                // [computer-players#supply-bonus-holds-units-off]: ../../../../docs/spec/computer-players.toml
                let bonus = match *attack && self.unsupplied && goal.priority > 0.0 {
                    true => ego.goal_engine.offensive_cv.no_primary_supply_bonus,
                    false => 0.0,
                };
                let congruency = (attack
                    .then(|| target_point(self.picture, &goal.key, *approach, *region)))
                .flatten()
                .map_or(1.0, |to| self.congruency(set, to));
                let curve = strength.factor(on, self.mix(set, *walled));
                self.liked(
                    g,
                    set,
                    travelling,
                    goal.priority * curve * congruency + bonus,
                )
            }
        }
    }

    /// What an attack on `to` by the units `set` is multiplied by: less the
    /// more sides they'd come at it from ([computer-players#attack-congruency]).
    ///
    /// [computer-players#attack-congruency]: ../../../../docs/spec/computer-players.toml
    fn congruency(&self, set: &[Member], to: [f32; 2]) -> f32 {
        let combat = &self.planner.ego().goal_engine.combat;
        let least = combat.congruency_min_multiplier;
        let mut sum = [0.0f32; 2];
        for &r in set {
            let at = self.units[self.slot[&r]].at;
            let (dx, dy) = (to[0] - at[0], to[1] - at[1]);
            let far = libm::hypotf(dx, dy);
            if far > ON_TARGET {
                sum[0] += dx / far;
                sum[1] += dy / far;
            }
        }
        let together = libm::hypotf(sum[0], sum[1]) / set.len().max(1) as f32;
        least + (1.0 - least) * libm::powf(together, combat.congruency_power)
    }

    /// What a goal's own strength is multiplied by for how mixed the units
    /// `set` on it are, by the mood's list for settlements that may be
    /// `walled` or its general one ([computer-players#mixed-forces]).
    ///
    /// [computer-players#mixed-forces]: ../../../../docs/spec/computer-players.toml
    fn mix(&self, set: &[Member], walled: bool) -> f32 {
        let combat = &self.planner.ego().goal_engine.combat;
        let arms = combined_arms(combat)[walled as usize];
        let all = self.strength_of(set);
        let shares = arms.element.iter().enumerate().map(|(i, e)| {
            let with: f32 = (set.iter())
                .map(|r| self.units[self.slot[r]].mixed[walled as usize][i])
                .sum();
            let share = if all > 0.0 { with / all } else { 0.0 };
            match share >= e.max_percent {
                true => e.max_multiplier,
                false => 1.0 + (e.max_multiplier - 1.0) * share / e.max_percent,
            }
        });
        arms.base_multiplier * shares.product::<f32>()
    }

    /// The strength of the units `set` in a fight.
    fn strength_of(&self, set: &[Member]) -> f32 {
        set.iter().map(|&r| self.strength(r)).sum()
    }

    /// How far goal `g`, and the fights it's linked to, are worth more than
    /// their stored worth, each with its units as `change` leaves them and
    /// `strength` more on it ([computer-players#goal-worth]).
    ///
    /// [computer-players#goal-worth]: ../../../../docs/spec/computer-players.toml
    fn above_stored(&self, g: usize, strength: f32, change: impl Fn(&mut Vec<Member>)) -> f32 {
        (std::iter::once(g).chain(self.linked[g].iter().copied()))
            .map(|k| {
                let mut set = self.members[k].clone();
                change(&mut set);
                self.worth_as(k, &set, &set, self.strength[k] + strength) - self.stored[k]
            })
            .sum()
    }

    /// What unit `r` gains goal `g` over its stored worth, across the fights
    /// it's linked to. One on a linked fight already counts again
    /// ([computer-players#linked-unit-counted-again]).
    ///
    /// [computer-players#linked-unit-counted-again]: ../../../../docs/spec/computer-players.toml
    fn gain(&self, g: usize, r: Member) -> f32 {
        self.above_stored(g, self.strength(r), |set| {
            if !set.contains(&r) {
                set.push(r);
            }
        })
    }

    /// What taking unit `r` from goal `h` loses it from its stored worth,
    /// across the fights it's linked to.
    ///
    /// A recruit goal's loss of what it disbands is its priority, though
    /// it's worth as much without ([computer-players#own-thing-lost]).
    ///
    /// [computer-players#own-thing-lost]: ../../../../docs/spec/computer-players.toml
    fn loss(&self, h: usize, r: Member) -> f32 {
        if matches!(self.goals[h].work, Work::Replace { .. }) {
            return self.goals[h].priority;
        }
        -self.above_stored(h, -self.strength(r), |set| set.retain(|&m| m != r))
    }

    /// Whether no other goal can take unit `r` from goal `h`: it has locked
    /// on to it, it's its recover goal ([computer-players#recover-worth]),
    /// or it's building there ([computer-players#escorts-kept]).
    ///
    /// [computer-players#recover-worth]: ../../../../docs/spec/computer-players.toml
    /// [computer-players#escorts-kept]: ../../../../docs/spec/computer-players.toml
    fn held_to(&self, h: usize, r: Member) -> bool {
        matches!(self.goals[h].work, Work::Recover { .. })
            || self.locked(h, r)
            || self.building(h, r)
    }

    /// Whether goal `h`, which holds unit `r`, is an attack it has locked on
    /// to: one that has given it orders and is near enough
    /// ([computer-players#attack-commit-distance]).
    ///
    /// [computer-players#attack-commit-distance]: ../../../../docs/spec/computer-players.toml
    fn locked(&self, h: usize, r: Member) -> bool {
        let Work::Force { attack: true, .. } = self.goals[h].work else {
            return false;
        };
        let Member::Organization(organization) = r else {
            return false;
        };
        if !matches!(self.had(organization), Some(Told::Orders | Told::Target(_))) {
            return false;
        }
        let unit = &self.units[self.slot[&r]];
        if unit.builder {
            return false;
        }
        let commit = self.planner.ego().goal_engine.combat.attack_commit_distance;
        let steps = self.steps[h].as_ref();
        (unit.region.zip(steps)).is_some_and(|(at, steps)| steps[at].is_some_and(|s| s <= commit))
    }

    /// Whether unit `r`'s way to goal `g` is clear: always, but for an
    /// attack, whose way it checks once a think.
    fn way_clear(&mut self, g: usize, r: Member) -> bool {
        let Work::Force {
            region,
            attack: true,
            ..
        } = self.goals[g].work
        else {
            return true;
        };
        if let Some(blocker) = self.ways.get(&(g, r)) {
            return blocker.is_none();
        }
        let depth = (self.planner.ego().goal_engine.internal_flares).occluded_target_search_depth;
        let regions = &self.picture.world.regions;
        let blocker = (self.units[self.slot[&r]].region).and_then(|from| {
            *(self.routes.entry((from, region)))
                .or_insert_with(|| route::blocker(regions, &self.blocking, from, region, depth))
        });
        self.ways.insert((g, r), blocker);
        self.blocked.extend(blocker);
        blocker.is_none()
    }

    /// Whether goal `g` wants more units than it has.
    fn wants_more(&self, g: usize) -> bool {
        match &self.goals[g].work {
            Work::Order(_) | Work::Orders(_) | Work::Gift { .. } => false,
            work @ (Work::Pack { .. } | Work::GiveThing { .. }) => {
                work.own().is_some() && self.members[g].is_empty()
            }
            Work::Sent { strength, .. } => {
                let members = &self.members[g];
                !members.iter().any(|&r| self.works(g, r))
                    || strength.is_some_and(|s| s.short(self.combat(g, members)))
            }
            Work::Recover { .. }
            | Work::Replace { .. }
            | Work::Explore { .. }
            | Work::AirAttack { .. }
            | Work::Bombard { .. }
            | Work::Repair { .. } => self.members[g].is_empty(),
            Work::Force { strength, .. } => strength.short(self.strength[g]),
        }
    }

    /// Moves unit `r` to goal `g` from the goal holding it, if any, which
    /// keeps its place and its stored worth
    /// ([computer-players#unit-lost-after-last-turn]).
    ///
    /// [computer-players#unit-lost-after-last-turn]: ../../../../docs/spec/computer-players.toml
    fn take(&mut self, g: usize, r: Member) {
        self.leave(r);
        self.join(g, r);
    }

    /// Moves unit `r` to goal `g`, which is about it alone, from the goal
    /// holding it. That one is weighed again at once, but keeps its place in
    /// the order ([computer-players#unit-specific-goals]).
    ///
    /// [computer-players#unit-specific-goals]: ../../../../docs/spec/computer-players.toml
    fn take_own(&mut self, g: usize, r: Member) {
        let left = self.leave(r);
        self.join(g, r);
        let Some(h) = left else { return };
        let worth = self.worth(h, &self.members[h]);
        self.stored[h] = worth;
        if worth <= 0.0 {
            self.release(h);
            self.unplace(h);
        }
    }

    /// Gives up goal `g`'s place in a queue, once it's no longer carried out.
    fn unplace(&mut self, g: usize) {
        if !std::mem::take(&mut self.placed[g]) {
            return;
        }
        if let Some(b) = queue_at(&self.goals[g]) {
            *self.queued.entry(b).or_default() -= 1;
        }
    }

    fn release(&mut self, g: usize) {
        for r in self.members[g].clone() {
            self.leave(r);
        }
    }

    /// Fills goal `g` with units: free ones first, then those of goals
    /// ranked below it from the lowest up, then those of goals ranked above
    /// it from the nearest up while it gains more than they lose.
    fn fill(&mut self, g: usize) {
        // It takes its one unit only when it's worth something with it,
        // then by its priority ([computer-players#unit-specific-goals]).
        //
        // [computer-players#unit-specific-goals]: ../../../../docs/spec/computer-players.toml
        if let Work::Recover { organization } = self.goals[g].work {
            let r = Member::Organization(organization);
            let take = self.worth(g, &[r]) > 0.0
                && match self.holder.get(&r) {
                    None => true,
                    Some(&h) if h == g || self.building(h, r) => false,
                    Some(&h) => self.goals[g].priority > self.loss(h, r),
                };
            if take {
                self.take_own(g, r);
            }
            return;
        }
        if let Some(r) = self.goals[g].work.own() {
            let take = self.worth(g, &[r]) > 0.0
                && match self.holder.get(&r) {
                    None => true,
                    Some(&h) if h == g || self.held_to(h, r) => false,
                    Some(&h) => self.goals[g].priority > self.loss(h, r),
                };
            if take {
                self.take_own(g, r);
            }
            return;
        }
        // Nothing to look for when nothing could serve it.
        if !self.wants_more(g) || !self.all.iter().any(|&m| self.serves(g, m)) {
            return;
        }
        let mut free: Vec<Member> = (self.all.iter().copied())
            .filter(|r| !self.holder.contains_key(r) && self.serves(g, *r))
            .collect();
        // Escorts can't join before there's someone to escort.
        free.sort_by_key(|&r| !self.works(g, r));
        self.take_any(g, free);
        // Both from the lowest up.
        let order = self.order.clone();
        let mut above = order.rsplit(|&h| h == g);
        let below = above.next().unwrap_or_default().iter().rev().copied();
        let above = above.next().unwrap_or_default().iter().rev().copied();
        for h in below {
            if !self.wants_more(g) {
                return;
            }
            let mut theirs: Vec<Member> = (self.members[h].iter().copied())
                .filter(|&r| self.serves(g, r) && !self.held_to(h, r))
                .collect();
            theirs.sort_by_key(|&r| !self.works(g, r));
            self.take_any(g, theirs);
        }
        for h in above {
            for r in self.members[h].clone() {
                if !self.wants_more(g) {
                    return;
                }
                if !self.could_join(g, r) || self.held_to(h, r) {
                    continue;
                }
                // Nor when either has no value.
                let worthwhile = self.gain(g, r) > self.loss(h, r);
                if !worthwhile {
                    break;
                }
                if !self.way_clear(g, r) {
                    continue;
                }
                self.take(g, r);
            }
        }
    }

    /// Takes units from `candidates` that gain goal `g` anything, while it
    /// wants more.
    fn take_any(&mut self, g: usize, candidates: Vec<Member>) {
        for r in candidates {
            if !self.wants_more(g) {
                return;
            }
            if self.gain(g, r) > 0.0 && self.way_clear(g, r) {
                self.take(g, r);
            }
        }
    }

    /// Settles each goal in turn, highest-ranked first, setting aside what
    /// those worth carrying out cost ([computer-players#goal-payment]). One
    /// that comes out below goals still to come has another turn after them
    /// ([computer-players#another-turn]).
    ///
    /// [computer-players#goal-payment]: ../../../../docs/spec/computer-players.toml
    /// [computer-players#another-turn]: ../../../../docs/spec/computer-players.toml
    fn settle_all(&mut self) {
        let world = self.picture.world;
        let engine = &self.planner.ego().goal_engine;
        let mut left = self.purse.stockpile + self.purse.income;
        let most_queued = engine.build_queue_max_items.max(1) as usize;
        // Those before `at` have had their last turn.
        let mut at = 0;
        while let Some(&g) = self.order.get(at) {
            self.fill(g);
            let mut worth = self.worth(g, &self.members[g]);
            let goal = &self.goals[g];
            if worth > 0.0 && !self.placed[g] {
                let queue = queue_at(goal);
                let full = queue.is_some_and(|b| {
                    let had = world.buildings[b].queue.len();
                    had + self.queued.get(&b).copied().unwrap_or(0) >= most_queued
                });
                if full || self.refused(goal) {
                    worth = 0.0;
                }
            }
            if worth > 0.0 && goal.cost > 0.0 {
                // One settled again is counted again
                // ([computer-players#cost-counted-twice]).
                //
                // [computer-players#cost-counted-twice]: ../../../../docs/spec/computer-players.toml
                if self.purse.needed(world, goal) > left {
                    worth = 0.0;
                } else {
                    left -= goal.cost;
                }
            }
            if worth > 0.0 && !self.placed[g] {
                self.placed[g] = true;
                if let Some(b) = queue_at(goal) {
                    *self.queued.entry(b).or_default() += 1;
                }
            }
            self.stored[g] = worth;
            if worth <= 0.0 {
                self.release(g);
                self.unplace(g);
            }
            let drops = self.carried(g) && reorder(&mut self.order, at, &self.stored);
            if !drops {
                at += 1;
            }
        }
    }

    /// Whether the match would refuse what `goal` orders, so that it isn't
    /// carried out. Being short of money only refuses one that can't save up,
    /// which one that disbands something to make room can't
    /// ([computer-players#disbanding-to-make-room]).
    ///
    /// [computer-players#disbanding-to-make-room]: ../../../../docs/spec/computer-players.toml
    fn refused(&self, goal: &Goal) -> bool {
        let (world, player) = (self.picture.world, self.picture.player);
        match &goal.work {
            Work::Order(command) => match world.check(player, command) {
                // Money is looked at before room to land.
                Err(Refused::Unaffordable) => {
                    goal.cost <= 0.0
                        || matches!(command, Command::Deliver { template, to, .. }
                            if !world.room_to_land(player, template, *to))
                }
                checked => checked.is_err(),
            },
            Work::Replace { recruit, .. } => {
                !with_room(world, player, recruit)
                    || self.purse.needed(world, goal) > self.purse.stockpile
            }
            Work::Pack { building } => {
                let pack = Command::Pack {
                    building: *building,
                };
                world.check(player, &pack).is_err()
            }
            _ => false,
        }
    }

    /// Whether goal `g`, once settled, is carried out.
    fn carried(&self, g: usize) -> bool {
        ranked(self.stored[g]) > 0.0
    }

    /// Gives each goal carried out another turn at the units, highest worth
    /// first: at the free ones, then at those of each goal below it
    /// ([computer-players#units-shared-again]). Their costs needn't
    /// be looked at again, since settling found them affordable together.
    ///
    /// [computer-players#units-shared-again]: ../../../../docs/spec/computer-players.toml
    fn share_again(&mut self) {
        let order = self.all_carried();
        for (i, &g) in order.iter().enumerate() {
            if !self.carried(g) {
                continue;
            }
            if self.goals[g].work.own().is_some() {
                self.hand_over(g, &order);
                continue;
            }
            if !self.shares(g) {
                continue;
            }
            self.take_free(g);
            for &h in &order[i + 1..] {
                if !self.carried(g) {
                    break;
                }
                if self.carried(h) && self.shares(h) {
                    self.trade(g, h);
                    self.drop_worthless(g);
                    self.drop_worthless(h);
                }
            }
        }
    }

    /// The goals carried out, in the order settling left them in.
    fn all_carried(&self) -> Vec<usize> {
        (self.order.iter().copied())
            .filter(|&g| self.carried(g))
            .collect()
    }

    /// Whether goal `g` shares units with others, rather than using none or
    /// one particular one.
    fn shares(&self, g: usize) -> bool {
        matches!(
            self.goals[g].work,
            Work::Force { .. }
                | Work::Sent { .. }
                | Work::Explore { .. }
                | Work::AirAttack { .. }
                | Work::Bombard { .. }
                | Work::Repair { .. }
        )
    }

    /// Whether goal `g` can use unit `r` as it stands: an explore goal has no
    /// use for a second explorer ([computer-players#units-not-traded]).
    ///
    /// [computer-players#units-not-traded]: ../../../../docs/spec/computer-players.toml
    fn usable(&self, g: usize, r: Member) -> bool {
        let explores = matches!(self.goals[g].work, Work::Explore { .. });
        self.serves(g, r) && !(explores && !self.members[g].is_empty())
    }

    /// Has goal `g` take every free unit it gains by, all measured against
    /// the worth its turn found it with.
    fn take_free(&mut self, g: usize) {
        let mut took = false;
        for r in self.all.clone() {
            if !self.holder.contains_key(&r)
                && self.usable(g, r)
                && self.gain(g, r) > 0.0
                && self.way_clear(g, r)
            {
                self.join(g, r);
                took = true;
            }
        }
        if took {
            self.weigh_again(g);
            self.drop_worthless(g);
        }
    }

    /// Has goals `g` and `h` trade units, trying each of `g`'s once, then
    /// each of `h`'s ([computer-players#unit-trades]).
    ///
    /// [computer-players#unit-trades]: ../../../../docs/spec/computer-players.toml
    fn trade(&mut self, g: usize, h: usize) {
        for (from, to) in [(g, h), (h, g)] {
            // From the last to join it to the first.
            for r in self.members[from].clone().into_iter().rev() {
                if self.held_to(from, r) || !self.usable(to, r) {
                    continue;
                }
                let gain = self.gain(to, r);
                if gain > 0.0 && gain > self.loss(from, r) && self.way_clear(to, r) {
                    self.leave(r);
                } else if let Some(other) = self.best_swap(from, r, to) {
                    self.leave(r);
                    self.leave(other);
                    self.join(from, other);
                } else {
                    continue;
                }
                // Weighed before `r` joins, which may count here too
                // ([computer-players#worth-while-sharing]).
                //
                // [computer-players#worth-while-sharing]: ../../../../docs/spec/computer-players.toml
                self.weigh_again(from);
                self.join(to, r);
                self.weigh_again(to);
            }
        }
    }

    /// The unit of goal `to` that it's best to swap for unit `r` of goal
    /// `from`, if any swap makes the two goals' worths together greater.
    fn best_swap(&mut self, from: usize, r: Member, to: usize) -> Option<Member> {
        let mut best: Option<(f32, Member)> = None;
        for other in self.members[to].clone().into_iter().rev() {
            if self.held_to(to, other) || !self.usable(from, other) {
                continue;
            }
            let more = self.swapped(from, r, to, other);
            let better = more > best.map_or(0.0, |(most, _)| most);
            if better && self.way_clear(to, r) && self.way_clear(from, other) {
                best = Some((more, other));
            }
        }
        best.map(|(_, other)| other)
    }

    /// How far goals `a` and `b` would together be worth more than their
    /// stored worths with `a`'s unit `r` swapped for `b`'s unit `s`. How far
    /// the one coming has to go isn't counted
    /// ([computer-players#swap-travel-time]).
    ///
    /// [computer-players#swap-travel-time]: ../../../../docs/spec/computer-players.toml
    fn swapped(&mut self, a: usize, r: Member, b: usize, s: Member) -> f32 {
        let put = |board: &mut Self, g: usize, out: Member, into: Member| {
            for m in &mut board.members[g] {
                if *m == out {
                    *m = into;
                }
            }
        };
        put(self, a, r, s);
        put(self, b, s, r);
        let more = [(a, r, s), (b, s, r)].map(|(g, leaving, coming)| {
            let set = &self.members[g];
            // Whatever links the two ([computer-players#unit-trades]).
            //
            // [computer-players#unit-trades]: ../../../../docs/spec/computer-players.toml
            let on = self.strength[g] + self.strength(coming) - self.strength(leaving);
            let mut travelling = set.clone();
            if self.fit(g, leaving).seconds.is_some() {
                travelling.retain(|&m| m != coming);
            }
            self.worth_as(g, set, &travelling, on) - self.stored[g]
        });
        put(self, a, s, r);
        put(self, b, r, s);
        more[0] + more[1]
    }

    /// Hands what goal `g` is about over to the first goal of `order` that
    /// gains more by it than `g`'s priority, in place of `g`
    /// ([computer-players#own-thing-handed-over]).
    ///
    /// [computer-players#own-thing-handed-over]: ../../../../docs/spec/computer-players.toml
    fn hand_over(&mut self, g: usize, order: &[usize]) {
        let Some(&r) = self.members[g].first() else {
            return;
        };
        for &h in order {
            let about = self.goals[h].work.own() == Some(r);
            if h == g || !self.carried(h) || !(about || self.shares(h) && self.usable(h, r)) {
                continue;
            }
            let gain = match about {
                true => self.worth(h, &[r]),
                false => self.gain(h, r),
            };
            if gain > 0.0 && gain > self.goals[g].priority && self.way_clear(h, r) {
                self.leave(r);
                self.join(h, r);
                self.weigh_again(h);
                self.stored[g] = 0.0;
                self.drop_worthless(g);
                return;
            }
        }
    }

    /// Sets goal `g`'s worth again by the units now on it.
    fn weigh_again(&mut self, g: usize) {
        self.stored[g] = self.worth(g, &self.members[g]);
    }

    /// Lets goal `g`'s units go if it's no longer worth carrying out.
    fn drop_worthless(&mut self, g: usize) {
        if !self.carried(g) {
            self.release(g);
            self.unplace(g);
        }
    }

    /// What organization `r` has had on the goal that holds it, nothing if
    /// it was put on it this think.
    fn had(&self, r: usize) -> Option<&Told> {
        let kept = self.kept.contains(&Member::Organization(r));
        self.planner.fighting.had(r).filter(|_| kept)
    }

    /// The priority of organization `r`'s recover goal as goal `g` goes by
    /// it ([computer-players#recover-priority-compared]).
    ///
    /// [computer-players#recover-priority-compared]: ../../../../docs/spec/computer-players.toml
    fn recover_priority(&self, g: usize, r: usize) -> f32 {
        let key = Key::Recover(r);
        if !self.goals[g].key.unmarks() {
            return (self.goals.iter())
                .find(|goal| goal.key == key)
                .map_or(0.0, |goal| goal.priority);
        }
        let marked = matches!(self.had(r), Some(Told::Recover(_)));
        let priority = fighting::recover_priority(self.planner, self.picture, r, marked);
        if priority <= 0.0 {
            return 0.0;
        }
        match weighted(self.planner.ego(), key.kind(), priority) {
            p if p > 0.0 => p + self.planner.random(&key),
            _ => 0.0,
        }
    }

    /// The region goal `g`'s place is in, but for an explore goal's, chosen
    /// as it's carried out.
    fn place(&self, g: usize) -> Option<usize> {
        match self.goals[g].work {
            Work::Force { region, .. } | Work::Sent { region, .. } => Some(region),
            Work::Repair { at, .. } => self.picture.region(at),
            _ => None,
        }
    }

    /// The units goal `g`, whose place is `region`, sends to recover before
    /// it gives its orders ([computer-players#recover-before-defence],
    /// [computer-players#recover-whole-goal]).
    ///
    /// [computer-players#recover-before-defence]: ../../../../docs/spec/computer-players.toml
    /// [computer-players#recover-whole-goal]: ../../../../docs/spec/computer-players.toml
    fn sent_back(&mut self, g: usize, region: Option<usize>) -> SentBack {
        let (picture, world) = (self.picture, self.picture.world);
        let key = self.goals[g].key.clone();
        let sends = matches!(
            key,
            Key::Defend(_) | Key::DefendThing(_) | Key::Explore(_) | Key::Repair(_)
        );
        if !sends && !key.unmarks() {
            return SentBack::default();
        }
        let on: Vec<(Member, usize)> = organizations(&self.members[g]).collect();
        let mut held = false;
        let mut units = Vec::new();
        for &(m, r) in &on {
            if self.building(g, m) || self.locked(g, m) {
                held = true;
                continue;
            }
            let priority = self.recover_priority(g, r);
            if priority <= 0.0 || !fighting::can_recover(self.planner, world, picture.player, r) {
                continue;
            }
            let sent = match self.had(r) {
                None | Some(Told::Recover(_)) => true,
                // Its order there again straight after would undo it.
                Some(Told::Orders) if matches!(key, Key::Defend(_)) => false,
                Some(_) => {
                    priority
                        > match key {
                            Key::Explore(_) | Key::Repair(_) => self.worth(g, &self.members[g]),
                            _ => self.loss(g, m),
                        }
                }
            };
            if sent {
                units.push(r);
            }
        }
        if units.is_empty() || held || !key.unmarks() {
            return SentBack {
                units,
                whole: false,
            };
        }
        let able = |r: usize| fighting::recovers(world, r);
        let left: f32 = (on.iter())
            .filter(|&&(_, r)| able(r) && !units.contains(&r))
            .map(|&(_, r)| combat_value(world, Piece::Organization(r)))
            .sum();
        let enemy = region.map_or(0.0, |at| picture.enemy[at] + picture.enemy_static[at]);
        let advantage = (self.planner.ego().goal_engine.offensive_cv).cv_advantage_target;
        let whole = left < enemy * advantage;
        if whole {
            units = on.iter().map(|&(_, r)| r).filter(|&r| able(r)).collect();
        }
        SentBack { units, whole }
    }

    /// What each organization on goal `g` has had on it, once it has sent
    /// `back` those units and given the rest its orders.
    fn told(&self, g: usize, back: &SentBack) -> Vec<(usize, Told)> {
        let world = self.picture.world;
        let key = &self.goals[g].key;
        let told = |r: usize| {
            let had = self.had(r).cloned();
            let sent = back.units.contains(&r) || matches!(key, Key::Recover(_));
            match (had, key) {
                (None, _) if sent => Some(fighting::recovering(world, r)),
                (had, _) if sent || back.whole => had,
                (None, Key::Defend(_)) => Some(Told::Orders),
                (_, key) if key.unmarks() => Some(Told::Orders),
                (had, _) => had,
            }
        };
        organizations(&self.members[g])
            .filter_map(|(_, r)| Some((r, told(r)?)))
            .collect()
    }

    /// The orders that carry out goal `g`, an explore goal's at `explore`,
    /// those the match would take, and what it sends an air attack on, if
    /// it does. Those it sends `back` to recover are given theirs apart.
    fn orders_for(
        &self,
        g: usize,
        explore: Option<usize>,
        back: &SentBack,
    ) -> (Vec<Command>, Option<Piece>) {
        if back.whole {
            return (Vec::new(), None);
        }
        let (picture, goal) = (self.picture, &self.goals[g]);
        let world = picture.world;
        let mut given: Vec<Command> = Vec::new();
        let mut sent_at = None;
        let holds_own = (goal.work.own()).is_some_and(|m| self.members[g].contains(&m));
        match &goal.work {
            Work::Order(command) => given.push(command.clone()),
            Work::Orders(commands) => given.extend(commands.iter().cloned()),
            // Neither this nor a recruit goal acts on its thing once
            // another goal has it ([computer-players#own-thing-lost]).
            //
            // [computer-players#own-thing-lost]: ../../../../docs/spec/computer-players.toml
            Work::Pack { building } => {
                if holds_own {
                    given.push(Command::Pack {
                        building: *building,
                    });
                }
            }
            // Sent apart, a gift once what's left for it is known.
            Work::Gift { .. } | Work::Recover { .. } | Work::GiveThing { .. } => {}
            Work::Sent { order, busy, .. } => {
                let going: Vec<usize> = (organizations(&self.members[g]).map(|(_, r)| r))
                    .filter(|r| !back.units.contains(r))
                    .collect();
                // Those all at it already needn't be told again, unless a
                // recover order held for one goes out first.
                let goes_on = |r: &usize| busy.contains(r) && !self.planner.fighting.holds(*r);
                if !going.iter().all(goes_on) {
                    given.extend(going.iter().filter_map(|&r| order.to_organization(r)));
                }
                // As a group, those that can't take it move there instead,
                // so long as one can.
                if given.iter().any(|c| world.check(picture.player, c).is_ok()) {
                    given.retain(|c| world.stand_in(picture.player, c.clone()).is_some());
                } else {
                    given.clear();
                }
                return (as_one(given), None);
            }
            Work::Replace {
                organization,
                recruit,
            } => {
                let disband = Command::Disband {
                    organization: *organization,
                };
                // The recruit may only fit once the other's gone.
                if holds_own
                    && world.check(picture.player, &disband).is_ok()
                    && with_room(world, picture.player, recruit)
                {
                    given.extend([disband, recruit.clone()]);
                }
                return (as_one(given), None);
            }
            Work::Force { .. } | Work::Bombard { .. } | Work::Repair { .. } => {
                for (_, r) in organizations(&self.members[g]) {
                    // A region's defence orders neither one marked as
                    // retreating nor one reacting gave a target.
                    let otherwise = matches!(goal.key, Key::Defend(_))
                        && matches!(self.had(r), Some(Told::Recover(_) | Told::Target(_)));
                    if otherwise || back.units.contains(&r) {
                        continue;
                    }
                    given.extend(unit_orders(
                        self.planner,
                        world,
                        &goal.key,
                        &goal.work,
                        r,
                        None,
                    ));
                }
            }
            Work::Explore { .. } => {
                let to = &picture.centre(explore.expect("an explore goal's region"));
                // A plane's airfield sends recon while the plane is home and
                // the recon group ready ([computer-players#air-recon-orders]).
                //
                // [computer-players#air-recon-orders]: ../../../../docs/spec/computer-players.toml
                for &m in &self.members[g] {
                    let Member::Plane { base, berth } = m else {
                        continue;
                    };
                    if !air::plane_out(world, base, berth)
                        && world.planes_ready(base, AirJob::Recon)
                    {
                        given.push(Command::AirRecon { base, at: *to });
                    }
                }
                for (_, r) in organizations(&self.members[g]) {
                    if back.units.contains(&r) {
                        continue;
                    }
                    let to = Some(*to);
                    given.extend(unit_orders(
                        self.planner,
                        world,
                        &goal.key,
                        &goal.work,
                        r,
                        to,
                    ));
                }
            }
            Work::AirAttack { target, at, seen } => {
                // It waits to strike again whether or not the airfield
                // sends anything, but not with no planes to send, as a goal
                // with no value may have.
                sent_at = (!self.members[g].is_empty()).then_some(*target);
                for &m in &self.members[g] {
                    let Member::Plane { base, .. } = m else {
                        continue;
                    };
                    if !world.airbase(base).escort {
                        given.push(Command::Escort { base, on: true });
                    }
                    given.push(Command::AirAttack {
                        base,
                        at: *at,
                        on: seen.then_some(*target),
                    });
                }
            }
        }
        // Orders the match would refuse, such as to a unit routing, are
        // left out.
        given.retain(|c| world.check(picture.player, c).is_ok());
        (as_one(given), sent_at)
    }

    /// The orders of the goals carried out, highest worth first
    /// ([computer-players#orders-by-goal]), but for those that can't be paid
    /// for yet ([computer-players#unpaid-goal]).
    ///
    /// [computer-players#orders-by-goal]: ../../../../docs/spec/computer-players.toml
    /// [computer-players#unpaid-goal]: ../../../../docs/spec/computer-players.toml
    fn carry_out(mut self) -> Chosen {
        let picture = self.picture;
        let mut order = self.all_carried();
        order.sort_by(|&a, &b| ranked(self.stored[b]).total_cmp(&ranked(self.stored[a])));
        let mut orders = Vec::new();
        let mut serving = HashMap::new();
        let mut carried = Vec::new();
        let mut struck = Vec::new();
        let mut gifts = Vec::new();
        let mut unpaid = Vec::new();
        let mut explored = HashMap::new();
        let mut works = HashMap::new();
        let mut recover = Vec::new();
        let mut told = HashMap::new();
        let mut made = upgrading::Made::default();
        let mut left = self.purse.stockpile;
        // Whether it's saving for a goal, so pays for none below it.
        let mut saving = false;
        for g in order {
            let goal = &self.goals[g];
            let mut counts = true;
            if let Work::Gift {
                to,
                amount,
                requested,
            } = goal.work
            {
                let gift = giving::gift(to, amount, left);
                // team-commands#no-goal-inertia: only a request held over
                // counts as carried out.
                counts = requested && gift.is_none();
                if counts {
                    unpaid.push((to, amount));
                }
                gifts.extend(gift);
            }
            // team-commands#computer-gives-building: what can't be given
            // now is tried again next think.
            if let Work::GiveThing {
                to,
                piece: Piece::Building(building),
                ..
            } = goal.work
            {
                let give = Command::GiveBuilding { to, building };
                gifts.extend((picture.world.check(picture.player, &give).is_ok()).then_some(give));
            }
            // An explore goal finding nowhere gives no orders, lets its
            // explorer go and doesn't count as carried out
            // ([computer-players#explore-no-region]).
            //
            // [computer-players#explore-no-region]: ../../../../docs/spec/computer-players.toml
            let explore = match &goal.work {
                Work::Explore { by_air, places, .. } => {
                    let world = picture.world;
                    let explorer = (self.members[g].iter()).find_map(|&m| match m {
                        Member::Organization(r) => Some(world.centre(r)),
                        Member::Plane { base, berth } => Some(air::plane_at(world, base, berth)),
                        Member::Building(_) => None,
                    });
                    let key = &goal.key;
                    let region = fighting::explore_region(
                        self.planner,
                        picture,
                        key,
                        *by_air,
                        places,
                        explorer,
                    );
                    let Some(region) = region else { continue };
                    explored.insert(key.clone(), region);
                    Some(region)
                }
                _ => None,
            };
            for &r in &self.members[g] {
                serving.insert(r, goal.key.clone());
            }
            if goal.cost > 0.0 {
                let needed = self.purse.needed(picture.world, goal);
                // One out of reach even with income is passed over, the
                // goals below it still paid for
                // ([computer-players#saving-for-goal]).
                //
                // [computer-players#saving-for-goal]: ../../../../docs/spec/computer-players.toml
                saving |= needed > left && needed <= left + self.purse.income;
                if saving || needed > left {
                    log::debug!(
                        "{}: {:?} waits for {:.0}, with {left:.0} left",
                        picture.player,
                        goal.key,
                        goal.cost
                    );
                    // Its units go on as they were.
                    let had = organizations(&self.members[g])
                        .filter_map(|(_, r)| Some((r, self.had(r)?.clone())));
                    told.extend(had);
                    carried.push(goal.key.clone());
                    works.insert(goal.key.clone(), goal.work.clone());
                    continue;
                }
                left -= goal.cost;
            }
            let place = self.place(g).or(explore);
            let back = self.sent_back(g, place);
            let from = place.map(|region| picture.centre(region));
            let goal = &self.goals[g];
            recover.extend(back.units.iter().map(|&organization| Recovery {
                organization,
                from,
                after: orders.len(),
            }));
            if let Work::Recover { organization } = goal.work {
                recover.push(Recovery {
                    organization,
                    from: None,
                    after: orders.len(),
                });
            }
            told.extend(self.told(g, &back));
            let (mut given, sent_at) = self.orders_for(g, explore, &back);
            if !given.is_empty()
                && made.already(self.planner, picture.world, &goal.key, self.stored[g])
            {
                given.clear();
            }
            log::debug!(
                "{}: {} {:?} at {:.0}, costing {:.0}, units {:?}, {} orders, recovering {:?}",
                picture.player,
                goal.key.kind(),
                goal.key,
                self.stored[g],
                goal.cost,
                self.members[g],
                given.len(),
                back.units
            );
            if counts {
                carried.push(goal.key.clone());
            }
            works.insert(goal.key.clone(), goal.work.clone());
            orders.extend(given);
            struck.extend(sent_at.map(|p| (p, orders.len())));
        }
        let fights = (self.goals.iter().enumerate())
            .filter(|(_, goal)| matches!(goal.work, Work::Force { .. }))
            .map(|(g, goal)| {
                let linked = std::iter::once(&g).chain(&self.linked[g]);
                let fight = Fight {
                    strength: self.strength[g],
                    linked: linked.map(|&h| self.goals[h].key.clone()).collect(),
                };
                (goal.key.clone(), fight)
            })
            .collect();
        let settled = (self.goals.into_iter().zip(self.stored))
            .filter(|(goal, _)| goal.key.unmarks())
            .collect();
        Chosen {
            orders,
            serving,
            carried,
            struck,
            blocked: self.blocked,
            gifts,
            unpaid,
            works,
            explored,
            recover,
            told,
            settled,
            fights: Fights(fights),
        }
    }
}

/// Moves the goal at `at` in `order`, just settled, to suit its worth in
/// `stored`, and answers whether that's down, below goals still to come
/// ([computer-players#settled-goal-reordering]).
///
/// [computer-players#settled-goal-reordering]: ../../../../docs/spec/computer-players.toml
pub(super) fn reorder(order: &mut [usize], at: usize, stored: &[f32]) -> bool {
    let worth = |g: usize| ranked(stored[g]);
    let own = worth(order[at]);
    let above = order[..at].iter().rev();
    let up = above.take_while(|&&h| worth(h) < own).count();
    if up > 0 {
        order[at - up..=at].rotate_right(1);
        return false;
    }
    let below = order[at + 1..].iter();
    let down = below.take_while(|&&h| worth(h) > own).count();
    order[at..=at + down].rotate_left(1);
    down > 0
}

/// Where a goal of `worth` stands in the order: one with no value below
/// all the rest carried out, which can take its units while it gains none
/// ([computer-players#worth-without-value]).
///
/// [computer-players#worth-without-value]: ../../../../docs/spec/computer-players.toml
fn ranked(worth: f32) -> f32 {
    match worth.is_nan() {
        true => f32::MIN_POSITIVE,
        false => worth,
    }
}

/// `orders` as a group's, if they're to several regiments, as a person would
/// give them with Group Behavior on.
fn as_one(orders: Vec<Command>) -> Vec<Command> {
    let mut ordered: Vec<usize> = orders.iter().filter_map(crate::commands::ordered).collect();
    ordered.sort_unstable();
    ordered.dedup();
    if ordered.len() < 2 {
        return orders;
    }
    vec![Command::Group {
        orders,
        selection: None,
    }]
}

/// Whether the match would take `recruit` from `player` once there's room
/// for it under the side's limits.
fn with_room(world: &crate::World, player: u32, recruit: &Command) -> bool {
    matches!(
        world.check(player, recruit),
        Ok(()) | Err(Refused::OverLimit)
    )
}

/// The building a goal queues something at.
fn queue_at(goal: &Goal) -> Option<usize> {
    match &goal.work {
        Work::Order(
            Command::Commission { building, .. }
            | Command::Deliver { building, .. }
            | Command::Research { building, .. },
        )
        | Work::Replace {
            recruit: Command::Commission { building, .. } | Command::Deliver { building, .. },
            ..
        } => Some(*building),
        _ => None,
    }
}

/// The orders goal `key`, set to `work`, gives the organization at `r`
/// among its units, an explore goal's sending it to `explore` or else
/// stopping it.
pub(super) fn unit_orders(
    planner: &Planner,
    world: &crate::World,
    key: &Key,
    work: &Work,
    r: usize,
    explore: Option<[f32; 2]>,
) -> Vec<Command> {
    let organization = &world.organizations[r];
    // What it's already doing needn't be ordered again, unless a recover
    // order held for it goes out first.
    let goes_on = !planner.fighting.holds(r);
    let served = goes_on && planner.served(Member::Organization(r)) == Some(key);
    let order = match work {
        Work::Force { to, approach, .. } => {
            let order = approach.order(r, *to);
            // On its way in a group, it moves to its place before it guards.
            let grouped = world.group_order(r) == Some(&order);
            let guard = organization.task.guard;
            let headed = match *approach {
                Approach::Onto(piece) => {
                    organization.order == Order::Pursue(piece)
                        || organization.task.follow == Some(piece)
                }
                Approach::Guard => {
                    let near = |g: crate::Guard| crate::within(g.post, *to, STILL_HEADED);
                    grouped || guard.is_some_and(|g| g.of.is_none() && near(g))
                }
                Approach::GuardPiece(piece) => grouped || guard.and_then(|g| g.of) == Some(piece),
                Approach::Move => crate::within(world.destination(r), *to, STILL_HEADED),
            };
            (!(headed && served)).then_some(order)
        }
        // Given even to one already exploring there, which starts over from
        // the region's centre ([computer-players#explore-orders]).
        //
        // [computer-players#explore-orders]: ../../../../docs/spec/computer-players.toml
        Work::Explore { .. } => Some(match explore {
            Some(to) => Command::Explore {
                organization: r,
                to,
            },
            None => Command::Stop { organization: r },
        }),
        Work::Bombard { target } => {
            // A building out of sight is shelled where it stood by the order
            // itself.
            let target = Shelled::Thing(*target);
            // A building on it would refuse the order, as it refuses a
            // person's, so it's left unordered and only holds the goal
            // ([computer-players#building-bombard-refused]).
            //
            // [computer-players#building-bombard-refused]: ../../../../docs/spec/computer-players.toml
            let already = organization.task.bombard;
            (!(goes_on && already.is_some_and(|b| b.target == target))).then_some(
                Command::Bombard {
                    organization: r,
                    target,
                },
            )
        }
        Work::Repair { piece, .. } => (!goes_on || organization.task.mending != Some(*piece))
            .then_some(Command::Repair {
                organization: r,
                piece: *piece,
            }),
        _ => None,
    };
    order.into_iter().collect()
}

/// What `n` builders, as [computer-players#builder-factor] counts them,
/// multiply a goal's worth by: 1 for one, nearing `most` with each more.
///
/// [computer-players#builder-factor]: ../../../../docs/spec/computer-players.toml
fn builder_factor(most: f32, n: usize) -> f32 {
    nearing(most, 0.5, n)
}

/// 1 for an `n` of one, each more leaving `share` of what's left of the way
/// to `most`.
fn nearing(most: f32, share: f32, n: usize) -> f32 {
    most - (most - 1.0) * libm::powf(share, n as f32 - 1.0)
}

/// The organizations among `members`, each with it as a member.
fn organizations(members: &[Member]) -> impl Iterator<Item = (Member, usize)> + '_ {
    members.iter().filter_map(|&m| match m {
        Member::Organization(r) => Some((m, r)),
        Member::Building(_) | Member::Plane { .. } => None,
    })
}

/// How unit `m` fits fight `goal` in `region`.
fn fight_fit(planner: &Planner, picture: &Picture, goal: &Goal, region: usize, m: Member) -> Fit {
    let Member::Organization(r) = m else {
        return Fit::default();
    };
    let held = planner.served(m) == Some(&goal.key);
    let distance = liking::distance_to(picture, r, region, held);
    let preference = liking::preference(planner.ego(), picture.world, goal.key.kind(), r);
    Fit {
        serves: picture.fights(r) && distance.is_some(),
        seconds: distance.and_then(|d| liking::travel_time(picture.world, r, d)),
        preference,
        combat: 0.0,
        explorer: 0.0,
    }
}

/// How unit `m` fits explore `goal`, which has no place yet, so travel
/// doesn't count ([computer-players#explorer-choice]): any organization
/// that isn't standing as a building, a lone unit too, though that refuses
/// the order ([commands#lone-unit-commands]); or for an air recon goal a
/// plane its recon group flies ([computer-players#air-recon-explorers]). A
/// plane that's out stays with the goal it's on.
///
/// [computer-players#explorer-choice]: ../../../../docs/spec/computer-players.toml
/// [computer-players#air-recon-explorers]: ../../../../docs/spec/computer-players.toml
/// [commands#lone-unit-commands]: ../../../../docs/spec/commands.toml
fn explore_fit(planner: &Planner, picture: &Picture, goal: &Goal, by_air: bool, m: Member) -> Fit {
    let world = picture.world;
    let kept = planner.served(m) == Some(&goal.key);
    let (serves, scout, preference) = match (m, by_air) {
        (Member::Organization(r), false) => (
            !picture::fixed(world, r),
            [
                world.unhurried_speed(r),
                world.organization_sight(r),
                world.full_value(r),
            ],
            liking::preference(planner.ego(), world, goal.key.kind(), r),
        ),
        (Member::Plane { base, berth }, true) => (
            air::flies(world, base, berth, AirJob::Recon)
                && (kept || !air::plane_out(world, base, berth)),
            air::plane_scout(world, base, berth),
            liking::Preference::default(),
        ),
        _ => return Fit::default(),
    };
    let kind = fighting::explore_settings(planner.ego(), by_air);
    Fit {
        serves,
        seconds: None,
        preference,
        combat: 0.0,
        explorer: explorer_worth(kind, goal.priority, kept, scout),
    }
}

/// What an explorer with `scout`'s speed, sight radius and combat value is
/// worth to an explore goal of `priority`, `kept` from last think: nothing
/// when it can't move or see ([computer-players#explore-worth]).
///
/// [computer-players#explore-worth]: ../../../../docs/spec/computer-players.toml
fn explorer_worth(kind: &tgdata::sai::Explore, priority: f32, kept: bool, scout: [f32; 3]) -> f32 {
    let [speed, sight, combat] = scout;
    if speed <= 0.0 || sight <= 0.0 {
        return 0.0;
    }
    let term = |x: f32, mult: f32, exp: f32| libm::powf(x * mult, exp);
    let cv = term(combat, kind.cv_mult, kind.cv_exp);
    let inertia = if kept { kind.unit_inertia } else { 0.0 };
    priority
        + inertia
        + term(speed, kind.move_rate_mult, kind.move_rate_exp)
        + term(sight, kind.sight_mult, kind.sight_exp)
        + if kind.subtract_cv { -cv } else { cv }
}

/// How unit `m` fits air attack `goal`: a plane its attack group flies,
/// however far it has to go ([computer-players#air-attack-worth]). A plane
/// that's out stays with the goal it's on
/// ([computer-players#airfield-attack-group]).
///
/// [computer-players#air-attack-worth]: ../../../../docs/spec/computer-players.toml
/// [computer-players#airfield-attack-group]: ../../../../docs/spec/computer-players.toml
fn air_fit(planner: &Planner, picture: &Picture, goal: &Goal, m: Member) -> Fit {
    let Member::Plane { base, berth } = m else {
        return Fit::default();
    };
    let world = picture.world;
    if !air::flies(world, base, berth, AirJob::Offensive) {
        return Fit::default();
    }
    let kept = planner.served(m) == Some(&goal.key);
    Fit {
        serves: kept || !air::plane_out(world, base, berth),
        seconds: None,
        preference: liking::Preference::default(),
        combat: 0.0,
        explorer: 0.0,
    }
}

/// For each goal, the others its fight is linked to: the fights over
/// regions, on the same side of an attack, near enough its own region or
/// the one its thing stood in when the goal was made. Nothing is linked to
/// a fight over a thing ([computer-players#linked-goals]).
///
/// [computer-players#linked-goals]: ../../../../docs/spec/computer-players.toml
fn linked_goals(planner: &Planner, picture: &Picture, goals: &[Goal]) -> Vec<Vec<usize>> {
    (0..goals.len())
        .map(|g| {
            let Work::Force { region, attack, .. } = goals[g].work else {
                return Vec::new();
            };
            let from = planner.fighting.made_in(&goals[g].key).unwrap_or(region);
            let mut near = fights_near(planner, picture, goals, attack, from);
            near.retain(|&h| h != g);
            near
        })
        .collect()
}

/// Which of `goals` are fights over regions, on that side of an `attack`,
/// near enough region `from` to be linked to one there.
fn fights_near(
    planner: &Planner,
    picture: &Picture,
    goals: &[Goal],
    attack: bool,
    from: usize,
) -> Vec<usize> {
    let most = (planner.ego().goal_engine.combat).linked_region_distance;
    let steps = picture.world.regions.steps(from);
    let near = |goal: &Goal| {
        let over = match goal.key {
            Key::Attack(at) if attack => at,
            Key::Defend(at) if !attack => at,
            _ => return false,
        };
        goal.priority > 0.0 && steps[over].is_some_and(|s| s <= most)
    };
    (0..goals.len()).filter(|&h| near(&goals[h])).collect()
}

/// The mood's lists of what mixes of units add, in general and at walls.
fn combined_arms(combat: &tgdata::sai::Combat) -> [&tgdata::sai::CombinedArms; 2] {
    [&combat.combined_arms_general, &combat.combined_arms_walls]
}

/// What the strength of the organization at `r` counts for in a fight,
/// little if it's a builder.
pub(super) fn strength(world: &World, combat: &tgdata::sai::Combat, r: usize) -> f32 {
    combat_value(world, Piece::Organization(r)) * builder_share(world, combat, r)
}

/// The share of its strength the organization at `r` counts for in a fight.
fn builder_share(world: &World, combat: &tgdata::sai::Combat, r: usize) -> f32 {
    match world.buildable(r).is_empty() {
        true => 1.0,
        false => combat.penalty_to_builder_cv,
    }
}

/// How much of the strength of the organization at `r` is of members with
/// the property of each of `arms`' elements.
fn mixed(
    world: &World,
    combat: &tgdata::sai::Combat,
    arms: &tgdata::sai::CombinedArms,
    r: usize,
) -> Vec<f32> {
    let share = builder_share(world, combat, r);
    (arms.element.iter())
        .map(|e| {
            let of = |u: &usize| {
                (e.property.as_ref())
                    .is_some_and(|p| liking::has(world, &world.units[*u].template, p))
            };
            let value = |u| world.current_target_value(crate::Target::Unit(u));
            world.survivors(r).filter(of).map(value).sum::<f32>() * share
        })
        .collect()
}

/// What each of `all` brings to a goal.
fn member_facts(picture: &Picture, combat: &tgdata::sai::Combat, all: &[Member]) -> Vec<Facts> {
    let world = picture.world;
    let none = || combined_arms(combat).map(|arms| vec![0.0; arms.element.len()]);
    (all.iter())
        .map(|&m| match m {
            Member::Organization(r) => Facts {
                strength: strength(world, combat, r),
                mixed: combined_arms(combat).map(|arms| mixed(world, combat, arms, r)),
                builder: !world.buildable(r).is_empty(),
                region: picture.region_of(r),
                at: world.centre(r),
            },
            Member::Plane { base, berth } => Facts {
                strength: 0.0,
                mixed: none(),
                builder: false,
                region: picture.region(air::plane_at(world, base, berth)),
                at: air::plane_at(world, base, berth),
            },
            Member::Building(b) => Facts {
                strength: 0.0,
                mixed: none(),
                builder: false,
                region: picture.region(world.buildings[b].position),
                at: world.buildings[b].position,
            },
        })
        .collect()
}

/// How well each of `all` fits each goal.
fn goal_fits(
    planner: &Planner,
    picture: &Picture,
    goals: &[Goal],
    all: &[Member],
    reaches: &HashMap<Member, f32>,
) -> Vec<Vec<Fit>> {
    (goals.iter())
        .map(|goal| match &goal.work {
            Work::Force { region, .. } => (all.iter())
                .map(|&m| fight_fit(planner, picture, goal, *region, m))
                .collect(),
            Work::Explore { by_air, .. } => (all.iter())
                .map(|&m| explore_fit(planner, picture, goal, *by_air, m))
                .collect(),
            Work::AirAttack { .. } => (all.iter())
                .map(|&m| air_fit(planner, picture, goal, m))
                .collect(),
            Work::Bombard { target, .. } => (all.iter())
                .map(|&m| bombard_fit(planner, picture, goal, *target, reaches, m))
                .collect(),
            Work::Repair { piece, at } => (all.iter())
                .map(|&m| repair_fit(planner, picture, goal, *piece, *at, m))
                .collect(),
            Work::Recover { organization } => (all.iter())
                .map(|&m| recover_fit(planner, picture, goal, *organization, m))
                .collect(),
            Work::Sent {
                workers, region, ..
            } => (all.iter())
                .map(|&m| sent_fit(planner, picture, goal, (workers, *region), m))
                .collect(),
            work @ (Work::Pack { .. } | Work::GiveThing { .. }) => (all.iter())
                .map(|&m| match work.own() == Some(m) {
                    true => own_fit(planner, picture, goal, m),
                    false => Fit::default(),
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// How unit `m` fits `goal`, which concerns it alone and has no place.
fn own_fit(planner: &Planner, picture: &Picture, goal: &Goal, m: Member) -> Fit {
    let (ego, world, kind) = (planner.ego(), picture.world, goal.key.kind());
    let preference = match m {
        Member::Organization(r) => liking::preference(ego, world, kind, r),
        Member::Building(b) => liking::building_preference(ego, world, kind, b),
        Member::Plane { .. } => return Fit::default(),
    };
    Fit {
        serves: true,
        preference,
        ..Fit::default()
    }
}

/// How unit `m` fits `goal`, which sends `workers` to `region`: as one of
/// them or their escort, by how long it takes to get there.
fn sent_fit(
    planner: &Planner,
    picture: &Picture,
    goal: &Goal,
    (workers, region): (&[usize], usize),
    m: Member,
) -> Fit {
    let Member::Organization(r) = m else {
        return Fit::default();
    };
    if !workers.contains(&r) && !picture.escorts(r) {
        return Fit::default();
    }
    let world = picture.world;
    let held = planner.served(m) == Some(&goal.key);
    let Some(distance) = liking::distance_to(picture, r, region, held) else {
        return Fit::default();
    };
    Fit {
        serves: true,
        seconds: liking::travel_time(world, r, distance),
        preference: liking::preference(planner.ego(), world, goal.key.kind(), r),
        combat: combat_value(world, Piece::Organization(r)),
        explorer: 0.0,
    }
}

/// How unit `m` fits recover `goal`, which takes the organization at `sent`
/// alone.
fn recover_fit(planner: &Planner, picture: &Picture, goal: &Goal, sent: usize, m: Member) -> Fit {
    if m != Member::Organization(sent) {
        return Fit::default();
    }
    let world = picture.world;
    let distance = (planner.fighting.recovering_at(sent))
        .and_then(|at| picture.region(at))
        .and_then(|region| liking::distance_to(picture, sent, region, true));
    Fit {
        serves: true,
        seconds: distance.and_then(|d| liking::travel_time(world, sent, d)),
        preference: liking::preference(planner.ego(), world, goal.key.kind(), sent),
        combat: 0.0,
        explorer: 0.0,
    }
}

/// How unit `m` fits repair `goal` on `piece`, at `at`: a builder that can
/// repair it, by how long it takes to get there.
fn repair_fit(
    planner: &Planner,
    picture: &Picture,
    goal: &Goal,
    piece: Piece,
    at: [f32; 2],
    m: Member,
) -> Fit {
    let Member::Organization(r) = m else {
        return Fit::default();
    };
    let world = picture.world;
    let o = &world.organizations[r];
    if o.unpacks.is_some() || world.mend_target(r, piece).is_none() {
        return Fit::default();
    }
    let held = planner.served(m) == Some(&goal.key);
    let distance = match picture.region(at) {
        Some(region) => liking::distance_to(picture, r, region, held),
        None => Some(0.0),
    };
    let Some(distance) = distance else {
        return Fit::default();
    };
    let preference = liking::preference(planner.ego(), world, goal.key.kind(), r);
    Fit {
        serves: true,
        seconds: liking::travel_time(world, r, distance),
        preference,
        combat: 0.0,
        explorer: 0.0,
    }
}

/// How far each of its side's bombarders reaches, centre to centre
/// ([computer-players#bombarder-reach]).
///
/// [computer-players#bombarder-reach]: ../../../../docs/spec/computer-players.toml
fn bombard_reaches(picture: &Picture) -> HashMap<Member, f32> {
    let world = picture.world;
    let organizations = (picture.organizations.iter())
        .filter_map(|&r| Some((Member::Organization(r), world.first_bombard_range(r)?)));
    let buildings = (picture.buildings.iter())
        .filter_map(|&b| Some((Member::Building(b), building_bombard_reach(world, b)?)));
    organizations.chain(buildings).collect()
}

/// How far the building at `b` reaches to bombard, centre to centre: its
/// first bombarding weapon's range, none when that's 0, as a weapon that
/// fires only on its own counts.
pub(super) fn building_bombard_reach(world: &crate::World, b: usize) -> Option<f32> {
    let t = crate::Target::Building(b);
    let weapon = (world.weapons(t).iter()).find(|w| w.bombard)?;
    if weapon.defends {
        return None;
    }
    let projectile = weapon.projectile.is_some() || weapon.flight.is_some();
    let range = crate::value::boosted_range(weapon.range, projectile, true, &world.effect(t));
    (range > 0.0).then_some(range)
}

/// How unit `m` fits bombard `goal` on `piece`: a bombarder in reach of
/// where that really is, or already on the goal, however far the target
/// has gone since ([computer-players#bombarders]).
///
/// [computer-players#bombarders]: ../../../../docs/spec/computer-players.toml
fn bombard_fit(
    planner: &Planner,
    picture: &Picture,
    goal: &Goal,
    piece: Piece,
    reaches: &HashMap<Member, f32>,
    m: Member,
) -> Fit {
    let (ego, world, kind) = (planner.ego(), picture.world, goal.key.kind());
    let Some(&reach) = reaches.get(&m) else {
        return Fit::default();
    };
    let (own, preference) = match m {
        Member::Organization(r) => (
            Piece::Organization(r),
            liking::preference(ego, world, kind, r),
        ),
        Member::Building(b) => (
            Piece::Building(b),
            liking::building_preference(ego, world, kind, b),
        ),
        Member::Plane { .. } => return Fit::default(),
    };
    let position = |piece| match piece {
        Piece::Organization(r) => world.standing_point(r),
        Piece::Building(b) => world.buildings[b].position,
    };
    let held = planner.served(m) == Some(&goal.key);
    if !held && !crate::within(position(own), position(piece), reach) {
        return Fit::default();
    }
    Fit {
        serves: true,
        seconds: None,
        preference,
        combat: combat_value(world, own),
        explorer: 0.0,
    }
}
