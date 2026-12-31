//! How the computer players one machine runs share its time: their
//! thinks held apart in game time, so they don't all think on one frame,
//! and each think's orders sent out over real time.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::ComputerPlayer;
use crate::{Command, World};

/// The orders one think gives, and how they're spaced out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Batch {
    pub orders: Vec<Command>,
    /// Seconds of real time before the first goes.
    pub wait: f32,
    /// Seconds of real time each waits after the one before, at most,
    /// and all of them together.
    pub step: f32,
    pub most: f32,
}

impl Batch {
    /// `orders`, all to go at once.
    pub fn at_once(orders: Vec<Command>) -> Batch {
        Batch {
            orders,
            ..Batch::default()
        }
    }

    /// Seconds of real time after the think the `k`th of its orders goes.
    fn after(&self, k: usize) -> f32 {
        let n = self.orders.len().max(1) as f32;
        self.wait + k as f32 * self.step.min(self.most / n)
    }
}

/// When the thinks of one kind, of all the computer players on a machine,
/// come (computer-players#think-gap):
/// each player's next is put on one schedule, which holds them apart.
#[derive(Debug, Default)]
pub struct Gap {
    /// The game time the last of them came at.
    last: Option<f32>,
    /// Each player's next, by player: the game time it comes at and the
    /// game time the player last asked at.
    next: BTreeMap<u32, (f32, f32)>,
    /// The game time asked at now, and the one before.
    now: f32,
    before: f32,
}

impl Gap {
    /// Whether `player`'s think may come at `now`: its first comes at once,
    /// short of another of the kind on the same step, and the rest when
    /// the schedule says. One not on the schedule, having missed a step,
    /// is put back on it at `due`, as it is, so that a player thinking
    /// alone keeps its own schedule.
    pub fn may(&mut self, player: u32, due: f32, now: f32, first: bool) -> bool {
        if now != self.now {
            (self.before, self.now) = (self.now, now);
        }
        // One that's stopped asking, being gone or switched off, holds no
        // one back.
        let before = self.before;
        self.next.retain(|_, &mut (_, asked)| asked >= before);
        if first {
            return self.last != Some(now);
        }
        let (at, asked) = self.next.entry(player).or_insert((due, now));
        *asked = now;
        now >= *at
    }

    /// Notes that `player`'s think came at `now`, and puts its next on the
    /// schedule at `next`, every think of the kind at least `every` seconds
    /// apart.
    pub fn came(&mut self, player: u32, now: f32, next: f32, every: f32) {
        self.last = Some(now);
        self.put(player, next, now, every);
    }

    /// Brings `player`'s next think as soon as the schedule allows, unless
    /// it comes by then already.
    pub fn hurry(&mut self, player: u32, now: f32, every: f32) {
        if !self
            .next
            .get(&player)
            .is_some_and(|&(at, _)| at <= now + every)
        {
            self.put(player, now, now, every);
        }
    }

    /// Puts `player`'s next at `at`, then holds every think waiting at
    /// least `every` seconds after `now` and after the one before it.
    fn put(&mut self, player: u32, at: f32, now: f32, every: f32) {
        self.next.insert(player, (at, now));
        let mut order: Vec<(f32, u32)> = (self.next.iter()).map(|(&p, &(at, _))| (at, p)).collect();
        // On a tie, one already waiting stays ahead of the one put.
        let key = |p: &u32| (*p == player, *p);
        order.sort_by(|(a, p), (b, q)| a.total_cmp(b).then(key(p).cmp(&key(q))));
        let mut soonest = now + every;
        for (at, p) in order {
            let at = at.max(soonest);
            if let Some(next) = self.next.get_mut(&p) {
                next.0 = at;
            }
            soonest = at + every;
        }
    }
}

/// The thinks of each kind, and the refreshes of every computer player's
/// picture of strength, which come all at once.
#[derive(Debug, Default)]
pub struct Turns {
    pub plans: Gap,
    pub reactions: Gap,
    /// The game time the next refresh is due at, once there's been one.
    next_refresh: Option<f32>,
    refreshes: u64,
    /// The orders of the player about to think that have gone out since it
    /// was last asked to.
    pub(super) sent: Vec<Command>,
    /// Lines for this machine's message log, which go to no other.
    lines: Vec<String>,
    no_mood: NoMood,
}

/// Whether the line for a computer player finding no mood that fits has
/// been posted on this machine, which it is once until the program
/// restarts (computer-players#no-mood-line).
#[derive(Debug, Clone, Copy)]
pub(super) struct NoMood(pub &'static AtomicBool);

impl Default for NoMood {
    fn default() -> NoMood {
        static POSTED: AtomicBool = AtomicBool::new(false);
        NoMood(&POSTED)
    }
}

/// Who a refresh of strength is in [`Turns::plans`], which holds it apart
/// from plans like one of them.
const REFRESH: u32 = u32::MAX;

impl Turns {
    /// How many refreshes of strength there have been by game time `now`:
    /// the first at once, the rest `every` seconds after the one before,
    /// held apart from plans like a plan by `gap`.
    // computer-players#strength-refresh, computer-players#think-gap
    pub fn refreshes(&mut self, now: f32, every: f32, gap: f32) -> u64 {
        match self.next_refresh {
            // Its first doesn't hold back the first plans on its step.
            None => self.plans.put(REFRESH, now + every, now, gap),
            Some(due) if self.plans.may(REFRESH, due, now, false) => {
                self.plans.came(REFRESH, now, now + every, gap);
            }
            Some(_) => return self.refreshes,
        }
        self.next_refresh = Some(now + every);
        self.refreshes += 1;
        self.refreshes
    }

    /// Tells this machine that the computer player called `name` found no
    /// mood whose filters hold, unless one has before.
    // computer-players#no-mood-line
    pub(super) fn found_no_mood(&mut self, name: &str) {
        if !self.no_mood.0.swap(true, Ordering::Relaxed) {
            self.lines.push(format!(
                "No ego matches game state for SAI profile ({name}).  Message will not repeat."
            ));
        }
    }

    /// Ones that go by `no_mood` for whether the no-mood line's been
    /// posted.
    #[cfg(test)]
    pub(super) fn with_no_mood(no_mood: &'static AtomicBool) -> Turns {
        Turns {
            no_mood: NoMood(no_mood),
            ..Turns::default()
        }
    }

    #[cfg(test)]
    pub(super) fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }
}

/// An order waiting to go.
#[derive(Debug)]
struct Waiting {
    at: Instant,
    player: u32,
    command: Command,
}

/// The computer players' time on one machine.
#[derive(Debug, Default)]
pub struct Pacing {
    turns: Turns,
    /// In the order they were given.
    waiting: Vec<Waiting>,
    /// Those that have gone out, each with its player, until that player is
    /// next asked to think.
    sent: Vec<(u32, Command)>,
}

impl Pacing {
    /// Has `computer` think for side `player` about `world`, at `now` in
    /// real time, its orders waiting to go.
    pub fn think(
        &mut self,
        computer: &mut dyn ComputerPlayer,
        world: &World,
        player: u32,
        now: Instant,
    ) {
        // Not before the first tick, so the map's opening triggers (which
        // can switch it off) have run.
        if world.steps == 0 {
            return;
        }
        self.turns.sent = (self.sent.extract_if(.., |(p, _)| *p == player))
            .map(|(_, command)| command)
            .collect();
        for batch in computer.think(world, player, &mut self.turns) {
            for k in 0..batch.orders.len() {
                let after = Duration::from_secs_f32(batch.after(k).max(0.0));
                self.waiting.push(Waiting {
                    at: now + after,
                    player,
                    command: batch.orders[k].clone(),
                });
            }
        }
    }

    /// The orders whose time has come by `now`, soonest first, each with
    /// the side it's for, less what's gone from `world` since the think
    /// ([computer-players#order-at-send]).
    ///
    /// [computer-players#order-at-send]: ../../../../docs/spec/computer-players.toml
    pub fn due(&mut self, world: &World, now: Instant) -> Vec<(u32, Command)> {
        let (mut due, waiting) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition::<Vec<_>, _>(|w| w.at <= now);
        self.waiting = waiting;
        due.sort_by_key(|w| w.at);
        let sent: Vec<(u32, Command)> = (due.into_iter())
            .filter_map(|w| Some((w.player, world.less_gone(w.command)?)))
            .collect();
        self.sent.extend(sent.iter().cloned());
        sent
    }

    /// The warnings its computer players have for this machine's message
    /// log since it was last asked, in the order they came.
    pub fn warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.turns.lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moving(organization: usize) -> Command {
        Command::Move {
            organization,
            to: [0.0, 0.0],
            facing: None,
        }
    }

    #[test]
    fn a_batch_spreads_its_orders_by_the_step_or_less_if_they_would_take_too_long() {
        let batch = |n: usize| Batch {
            orders: (0..n).map(moving).collect(),
            wait: 1.0,
            step: 0.05,
            most: 5.0,
        };
        assert_eq!(batch(10).after(0), 1.0);
        assert!((batch(10).after(3) - 1.15).abs() < 1e-6);
        assert!((batch(200).after(100) - 3.5).abs() < 1e-6);
    }

    /// When `player`'s next think comes on `gap`'s schedule.
    fn at(gap: &Gap, player: u32) -> f32 {
        gap.next[&player].0
    }

    #[test]
    fn firsts_come_a_step_apart_then_each_put_holds_the_rest_the_gap_apart() {
        let mut gap = Gap::default();
        assert!(gap.may(1, 0.0, 0.0, true));
        gap.came(1, 0.0, 30.0, 2.0);
        assert!(!gap.may(2, 0.0, 0.0, true));
        assert!(gap.may(2, 0.0, 1.0, true));
        // Both next at 30: the second is held the gap after the first.
        gap.came(2, 1.0, 30.0, 2.0);
        assert_eq!((at(&gap, 1), at(&gap, 2)), (30.0, 32.0));
        assert!(gap.may(1, 30.0, 30.0, false));
        assert!(!gap.may(2, 30.0, 30.0, false));
        gap.came(1, 30.0, 60.0, 2.0);
        assert!(!gap.may(2, 30.0, 31.0, false));
        assert!(gap.may(2, 30.0, 32.0, false));
    }

    #[test]
    fn a_hurried_think_comes_the_gap_after_pushing_back_those_behind() {
        let mut gap = Gap::default();
        gap.came(1, 0.0, 11.0, 2.0);
        gap.came(2, 0.0, 13.0, 2.0);
        gap.came(3, 0.0, 50.0, 2.0);
        gap.hurry(3, 10.0, 2.0);
        assert_eq!((at(&gap, 3), at(&gap, 1), at(&gap, 2)), (12.0, 14.0, 16.0));
        // One whose think comes by then anyway is left as it is.
        gap.hurry(1, 12.0, 2.0);
        assert_eq!((at(&gap, 3), at(&gap, 1), at(&gap, 2)), (12.0, 14.0, 16.0));
    }

    #[test]
    fn one_that_stops_asking_holds_no_one_back() {
        let mut gap = Gap::default();
        gap.came(1, 0.0, 5.0, 10.0);
        gap.came(2, 0.0, 6.0, 10.0);
        assert_eq!((at(&gap, 2), at(&gap, 1)), (10.0, 20.0));
        // 1 asks no more, so is off the schedule a step later.
        assert!(!gap.may(2, 6.0, 6.0, false));
        assert!(!gap.may(2, 6.0, 7.0, false));
        gap.came(3, 7.0, 8.0, 10.0);
        assert_eq!((at(&gap, 3), at(&gap, 2)), (17.0, 27.0));
        // Back, it's put on at its own time.
        assert!(gap.may(1, 9.0, 9.0, false));
    }

    #[test]
    fn strength_is_refreshed_on_its_own_turns_held_apart_from_plans() {
        let mut turns = Turns::default();
        assert_eq!(turns.refreshes(0.0, 10.0, 2.0), 1);
        // The first doesn't hold the first plans back.
        assert!(turns.plans.may(1, 0.0, 0.0, true));
        // A plan put on at 9 holds the refresh due at 10 the gap after.
        turns.plans.came(1, 0.0, 9.0, 2.0);
        assert!(turns.plans.may(1, 9.0, 9.0, false));
        assert_eq!(turns.refreshes(9.0, 10.0, 2.0), 1);
        turns.plans.came(1, 9.0, 30.0, 2.0);
        assert_eq!(turns.refreshes(10.0, 10.0, 2.0), 1);
        assert!(!turns.plans.may(1, 30.0, 10.0, false));
        assert_eq!(turns.refreshes(11.0, 10.0, 2.0), 2);
        assert!(!turns.plans.may(1, 30.0, 11.0, false));
        // The next is due 10 seconds after it came, and put back by an
        // out-of-turn plan.
        assert_eq!(at(&turns.plans, REFRESH), 21.0);
        turns.plans.hurry(1, 20.0, 2.0);
        assert_eq!(
            (at(&turns.plans, 1), at(&turns.plans, REFRESH)),
            (22.0, 24.0)
        );
    }

    #[test]
    fn orders_go_once_their_time_comes_soonest_first() {
        let start = Instant::now();
        let mut world = crate::testing::skirmish();
        let one = world.organizations[0].clone();
        world.organizations.resize(12, one);
        let mut pacing = Pacing::default();
        let batch = |orders| Batch {
            orders,
            wait: 0.0,
            step: 1.0,
            most: 10.0,
        };
        let mut push = |batch: Batch, player, at: Instant| {
            for k in 0..batch.orders.len() {
                let after = Duration::from_secs_f32(batch.after(k));
                let command = batch.orders[k].clone();
                pacing.waiting.push(Waiting {
                    at: at + after,
                    player,
                    command,
                });
            }
        };
        push(batch(vec![moving(0), moving(1), moving(2)]), 1, start);
        let half = Duration::from_millis(500);
        push(batch(vec![moving(10), moving(11)]), 2, start + half);
        assert_eq!(pacing.due(&world, start), [(1, moving(0))]);
        let later = start + Duration::from_millis(1600);
        assert_eq!(
            pacing.due(&world, later),
            [(2, moving(10)), (1, moving(1)), (2, moving(11))]
        );
        assert_eq!(pacing.due(&world, later), []);
        assert_eq!(
            pacing.due(&world, start + Duration::from_secs(3)),
            [(1, moving(2))]
        );
    }

    // computer-players#order-at-send
    #[test]
    fn orders_go_without_what_has_gone_since_the_think() {
        use crate::testing::{building, skirmish};
        use crate::{Piece, State, Target};
        let mut world = skirmish();
        let one = world.organizations[0].clone();
        world.add_buildings(&[building(50, 2, [40.0, 40.0]), building(51, 1, [50.0, 50.0])]);
        let dead = world.organizations.len();
        world.organizations.push(crate::Organization {
            units: Vec::new(),
            ..one
        });
        assert!(world.destroyed(dead) && !world.destroyed(0));
        let group = |orders| Command::Group {
            orders,
            selection: None,
        };
        let guard = |piece| Command::GuardPiece {
            organization: 0,
            piece,
        };
        let bomb = |on| Command::AirAttack {
            base: Target::Building(1),
            at: [40.0, 40.0],
            on,
        };
        let house = Piece::Building(0);
        let sent = |world: &World, command: &Command| {
            let mut pacing = Pacing::default();
            let at = Instant::now();
            pacing.waiting.push(Waiting {
                at,
                player: 1,
                command: command.clone(),
            });
            (pacing.due(world, at).pop()).map(|(_, command)| command)
        };
        // The dead are left out of a group, which goes while any are left.
        let both = group(vec![moving(0), moving(dead)]);
        assert_eq!(sent(&world, &both), Some(group(vec![moving(0)])));
        assert_eq!(sent(&world, &group(vec![moving(dead)])), None);
        assert_eq!(sent(&world, &moving(dead)), None);
        assert_eq!(sent(&world, &guard(Piece::Organization(dead))), None);
        // What's on a thing goes while that's there.
        let on_house = [guard(house), bomb(Some(house)), group(vec![guard(house)])];
        for order in &on_house {
            assert_eq!(sent(&world, order).as_ref(), Some(order));
        }
        world.buildings[0].state = State::Destroyed(world.time);
        for order in &on_house {
            assert_eq!(sent(&world, order), None);
        }
        assert_eq!(sent(&world, &bomb(None)), Some(bomb(None)));
    }

    /// Orders one move whenever it's asked to think.
    struct Eager;

    impl ComputerPlayer for Eager {
        fn think(&mut self, _: &World, _: u32, _: &mut Turns) -> Vec<Batch> {
            vec![Batch::at_once(vec![moving(0)])]
        }
    }

    /// Notes the orders gone out since it last thought, giving three more.
    #[derive(Default)]
    struct Watchful(Vec<Vec<Command>>);

    impl ComputerPlayer for Watchful {
        fn think(&mut self, _: &World, _: u32, turns: &mut Turns) -> Vec<Batch> {
            self.0.push(turns.sent.clone());
            vec![Batch {
                orders: vec![moving(0), moving(1), moving(2)],
                wait: 0.0,
                step: 1.0,
                most: 10.0,
            }]
        }
    }

    // computer-players#bombarded-cant-move
    #[test]
    fn a_think_knows_which_of_its_own_sides_orders_have_gone_out_since_the_last() {
        let start = Instant::now();
        let mut pacing = Pacing::default();
        let mut world = crate::testing::skirmish();
        world.steps = 1;
        let one = world.organizations[0].clone();
        world.organizations.resize(3, one);
        let mut computer = Watchful::default();
        pacing.think(&mut Eager, &world, 2, start);
        pacing.think(&mut computer, &world, 1, start);
        pacing.due(&world, start);
        pacing.think(&mut computer, &world, 1, start);
        pacing.think(&mut computer, &world, 1, start);
        assert_eq!(computer.0, [vec![], vec![moving(0)], vec![]]);
    }

    #[test]
    fn none_thinks_before_the_first_tick() {
        let now = Instant::now();
        let mut pacing = Pacing::default();
        let mut world = crate::testing::skirmish();
        world.steps = 0;
        pacing.think(&mut Eager, &world, 2, now);
        assert_eq!(pacing.due(&world, now), []);
        world.steps = 1;
        pacing.think(&mut Eager, &world, 2, now);
        assert_eq!(pacing.due(&world, now), [(2, moving(0))]);
    }
}
