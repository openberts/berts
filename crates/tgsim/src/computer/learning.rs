//! What a computer player learns from recent deaths, and from things
//! leaving regions: `docs/spec/computer-players.toml#learning`.

use std::collections::{BTreeMap, HashMap};

use tgdata::Id;
use tgdata::sai::Learning;

use super::picture::{self, Picture};
use crate::{Piece, Target, World};

/// Something noted at a time, worth so much.
#[derive(Debug, Clone, Copy)]
struct Note {
    worth: f32,
    at: f32,
}

/// A thing leaving a region.
#[derive(Debug, Clone, Copy)]
struct Departure {
    organization: usize,
    value: f32,
    at: f32,
}

/// What a computer player has learnt, which it keeps through its mood
/// changes.
#[derive(Debug, Default)]
pub(super) struct Memory {
    /// The number of the last death it read, once it's first looked.
    read: Option<u64>,
    /// Each kind's victories and losses.
    victories: HashMap<Id, Vec<Note>>,
    losses: HashMap<Id, Vec<Note>>,
    /// Each enemy thing's victories over its things.
    enemy: HashMap<Piece, Vec<Note>>,
    /// The region each organization was in when it last looked.
    was: HashMap<usize, usize>,
    /// Each region's departures, by side.
    departures: BTreeMap<(usize, u32), Vec<Departure>>,
}

/// Seconds from `at` to `now`.
fn age(at: f32, now: f32) -> f32 {
    (now - at).max(0.0)
}

/// What a note counts for at `now`: in full, or falling straight to 0
/// over `duration` when `scaled`.
fn weight(note: Note, now: f32, duration: f32, scaled: bool) -> f32 {
    match scaled {
        true => note.worth * (1.0 - age(note.at, now) / duration.max(f32::EPSILON)),
        false => note.worth,
    }
}

/// The weighted sum of `notes` no older than `duration`, and whether any
/// are.
fn sum(notes: &[Note], now: f32, duration: f32, scaled: bool) -> (f32, bool) {
    let kept = notes.iter().filter(|n| age(n.at, now) <= duration);
    kept.fold((0.0, false), |(s, _), &n| {
        (s + weight(n, now, duration, scaled), true)
    })
}

impl Memory {
    /// Learns from what's happened since it last looked, by `settings`.
    pub fn watch(&mut self, world: &World, player: u32, settings: &Learning) {
        self.learn_from_deaths(world, player, settings);
        self.watch_departures(world, settings);
        self.forget(world.time, settings);
    }

    fn learn_from_deaths(&mut self, world: &World, player: u32, settings: &Learning) {
        let now = world.time;
        let deaths = world.recent_deaths();
        // What died before it began isn't its to learn from.
        let last = deaths.last().map_or(0, |d| d.number);
        let read = *self.read.get_or_insert(last);
        self.read = Some(read.max(last));
        for death in deaths.iter().filter(|d| d.number > read) {
            if death.attacking <= 0.0 {
                continue;
            }
            let worth = 0.5 + 0.5 * death.value / death.attacking;
            let note = Note {
                worth,
                at: death.at,
            };
            // What the attackers belong to, each once: the building a
            // company lives in rather than the company
            // (`computer-players#learning-credited-settlement`).
            let mut credited: Vec<Piece> = Vec::new();
            for &u in &death.attackers {
                let r = world.units[u].organization;
                let piece = (world.home_of(r)).map_or(Piece::Organization(r), Piece::Building);
                if !credited.contains(&piece) {
                    credited.push(piece);
                }
            }
            if death.owner == player {
                self.losses
                    .entry(death.kind.clone())
                    .or_default()
                    .push(note);
                for &piece in &credited {
                    let notes = self.enemy.entry(piece).or_default();
                    notes.retain(|n| age(n.at, now) <= settings.cv_duration);
                    notes.push(note);
                }
            }
            // Each attacker wins one for its own kind.
            for &u in &death.attackers {
                let unit = &world.units[u];
                if world.organizations[unit.organization].owner == player {
                    let kind = unit.template.clone();
                    self.victories.entry(kind).or_default().push(note);
                }
            }
        }
    }

    /// Notes each organization with combat value that's left a region,
    /// and strikes out the note of one come back.
    fn watch_departures(&mut self, world: &World, settings: &Learning) {
        let now = world.time;
        for r in 0..world.organizations.len() {
            let region = match picture::counted(world, r) {
                true => world.regions.at(world.centre(r)),
                false => None,
            };
            let Some(region) = region else {
                self.was.remove(&r);
                continue;
            };
            let owner = world.organizations[r].owner;
            let Some(left) = self.was.insert(r, region) else {
                continue;
            };
            if left == region {
                continue;
            }
            let value = picture::combat_value(world, Piece::Organization(r));
            if value <= 0.0 {
                continue;
            }
            if let Some(notes) = self.departures.get_mut(&(region, owner)) {
                notes.retain(|d| d.organization != r);
            }
            let notes = self.departures.entry((left, owner)).or_default();
            notes.push(Departure {
                organization: r,
                value,
                at: now,
            });
        }
        let duration = settings.defend_duration;
        // A side's notes in a region go together, once the newest is old.
        self.departures
            .retain(|_, notes| notes.last().is_some_and(|d| age(d.at, now) <= duration));
    }

    /// Forgets notes too old to count.
    fn forget(&mut self, now: f32, settings: &Learning) {
        let duration = settings.recruit_duration;
        let fresh = |n: &Note| age(n.at, now) <= duration;
        for notes in [&mut self.victories, &mut self.losses] {
            notes.retain(|_, v| {
                v.retain(fresh);
                !v.is_empty()
            });
        }
        self.enemy.retain(|_, v| {
            v.retain(fresh);
            !v.is_empty()
        });
    }

    /// Notes the loss of one of `kind` at `at`.
    #[cfg(test)]
    pub fn note_loss(&mut self, kind: &str, at: f32) {
        let note = Note { worth: 1.0, at };
        self.losses.entry(Id::from(kind)).or_default().push(note);
    }

    /// How much it likes recruiting `kind`, from its victories and losses.
    pub fn recruit_factor(&self, kind: &Id, now: f32, settings: &Learning) -> f32 {
        let (duration, scaled) = (
            settings.recruit_duration,
            settings.recruit_scale_over_duration,
        );
        let none = Vec::new();
        let (w, won) = sum(
            self.victories.get(kind).unwrap_or(&none),
            now,
            duration,
            scaled,
        );
        let (l, lost) = sum(
            self.losses.get(kind).unwrap_or(&none),
            now,
            duration,
            scaled,
        );
        let floor = settings.floor(settings.recruit_floor);
        let ceiling = settings.ceiling(settings.recruit_ceiling);
        match (won, lost) {
            (false, false) => 1.0,
            (_, true) if l == 0.0 => ceiling,
            (true, false) => ceiling,
            (false, true) => floor,
            (true, true) => libm::powf(w / l, settings.recruit_exponent).clamp(floor, ceiling),
        }
    }

    /// How much stronger it rates the enemy thing `piece`, from what it's
    /// killed of its own.
    pub fn enemy_factor(&self, piece: Piece, now: f32, settings: &Learning) -> f32 {
        let Some(notes) = self.enemy.get(&piece) else {
            return 1.0;
        };
        let (s, any) = sum(
            notes,
            now,
            settings.recruit_duration,
            settings.cv_scale_over_duration,
        );
        if !any {
            return 1.0;
        }
        let ceiling = settings.ceiling(settings.cv_ceiling);
        libm::powf(1.0 + s, settings.cv_exponent).clamp(1.0, ceiling.max(1.0))
    }

    /// How much more it wants to defend `region`, from the enemy strength
    /// there and around it.
    pub fn defend_factor(
        &self,
        picture: &Picture,
        region: usize,
        enemy: &HashMap<usize, f32>,
        settings: &Learning,
    ) -> f32 {
        let regions = &picture.world.regions.regions;
        let mut reached = vec![region];
        let mut edge = vec![region];
        for _ in 0..settings.defend_depth {
            let mut next = Vec::new();
            for &r in &edge {
                for &(n, _) in &regions[r].neighbours {
                    if !reached.contains(&n) {
                        reached.push(n);
                        next.push(n);
                    }
                }
            }
            edge = next;
        }
        (reached.into_iter())
            .map(|r| {
                self.region_defend(picture, r, enemy.get(&r).copied().unwrap_or(0.0), settings)
            })
            .fold(1.0, f32::max)
    }

    /// How many notes it has of enemy things leaving each region, however
    /// old (`computer-players#static-military-worth`).
    pub fn enemy_departures(&self, picture: &Picture) -> Vec<usize> {
        let mut out = vec![0; picture.world.regions.regions.len()];
        for (&(region, side), notes) in &self.departures {
            if picture.enemy_of(side) {
                out[region] += notes.len();
            }
        }
        out
    }

    /// One region's defend factor, with `enemy` the full-health strength
    /// of the enemy things in it.
    fn region_defend(&self, picture: &Picture, region: usize, enemy: f32, s: &Learning) -> f32 {
        let now = picture.world.time;
        let departed: f32 = (self.departures.range((region, 0)..=(region, u32::MAX)))
            .filter(|((_, side), _)| picture.enemy_of(*side))
            .flat_map(|(_, notes)| notes)
            .map(|d| {
                let note = Note {
                    worth: d.value,
                    at: d.at,
                };
                weight(note, now, s.defend_duration, s.cv_scale_over_duration)
            })
            .sum();
        let friendly = picture.friendly[region] + picture.friendly_static[region];
        let e = (enemy + departed - friendly).max(0.0);
        let ceiling = s.ceiling(s.defend_ceiling);
        libm::powf(1.0 + s.defend_multiplier * e, s.defend_exponent).clamp(1.0, ceiling.max(1.0))
    }
}

/// The full-health strength of the enemy things in each region, seen or
/// not.
pub(super) fn enemy_values(picture: &Picture) -> HashMap<usize, f32> {
    let world = picture.world;
    let mut out = HashMap::new();
    for r in 0..world.organizations.len() {
        if !picture::counted(world, r) || !picture.enemy_of(world.organizations[r].owner) {
            continue;
        }
        let value: f32 = (world.survivors(r))
            .map(|u| world.full_target_value(Target::Unit(u)))
            .sum();
        if let Some(region) = picture.region_of(r) {
            *out.entry(region).or_default() += value;
        }
    }
    for (b, building) in world.buildings.iter().enumerate() {
        if !building.standing() || !picture.enemy_of(building.owner) {
            continue;
        }
        if let Some(region) = world.regions.at(building.position) {
            *out.entry(region).or_default() += world.full_target_value(Target::Building(b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{at_war, member, organization, rifle, run_until, soldier};

    fn note(worth: f32, seconds_ago: f32, now: f32) -> Note {
        Note {
            worth,
            at: now - seconds_ago,
        }
    }

    #[test]
    fn notes_weaken_with_age_when_scaled() {
        let now = 1000.0;
        let n = note(0.8, 90.0, now);
        assert!((weight(n, now, 180.0, true) - 0.4).abs() < 1e-4);
        assert_eq!(weight(n, now, 180.0, false), 0.8);
    }

    #[test]
    fn learning_factor_moves_the_bounds() {
        let settings = Learning {
            learning_factor: 0.5,
            ..Default::default()
        };
        assert_eq!(settings.floor(0.5), 0.75);
        assert_eq!(settings.ceiling(3.0), 2.0);
        let settings = Learning {
            learning_factor: 2.0,
            ..Default::default()
        };
        assert_eq!(settings.floor(0.5), 0.25);
        assert_eq!(settings.ceiling(3.0), 5.0);
        let off = Learning {
            learning_factor: 0.0,
            ..Default::default()
        };
        assert_eq!((off.floor(0.5), off.ceiling(3.0)), (1.0, 1.0));
    }

    #[test]
    fn a_kind_is_liked_by_its_victories_over_its_losses() {
        let now = 1000.0;
        let settings = Learning {
            recruit_ceiling: 1.0,
            ..Default::default()
        };
        let kind = Id::from("tank");
        let mut memory = Memory::default();
        assert_eq!(memory.recruit_factor(&kind, now, &settings), 1.0);
        memory
            .losses
            .insert(kind.clone(), vec![note(2.4, 10.0, now)]);
        assert_eq!(memory.recruit_factor(&kind, now, &settings), 0.5);
        memory
            .victories
            .insert(kind.clone(), vec![note(0.6, 10.0, now)]);
        let f = memory.recruit_factor(&kind, now, &settings);
        assert!((f - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3, "{f}");
        memory.losses.clear();
        assert_eq!(memory.recruit_factor(&kind, now, &settings), 1.0);
    }

    #[test]
    fn each_attacker_wins_for_its_own_kind_and_its_regiment_is_credited_once() {
        let mut w = three_on_one();
        let kind = Id::from("tank");
        for unit in &mut w.units[..3] {
            unit.template = kind.clone();
            unit.target = Some(Target::Unit(3));
        }
        let settings = Learning::default();
        let (mut winner, mut loser) = (Memory::default(), Memory::default());
        winner.watch(&w, 1, &settings);
        loser.watch(&w, 2, &settings);
        w.note_death(Target::Unit(3));
        w.deaths[0].value = 15.0;
        w.deaths[0].attacking = 30.0;
        winner.watch(&w, 1, &settings);
        loser.watch(&w, 2, &settings);
        let worths = |notes: &[Note]| notes.iter().map(|n| n.worth).collect::<Vec<_>>();
        assert_eq!(worths(&winner.victories[&kind]), [0.75; 3]);
        assert_eq!(winner.victories.len(), 1);
        assert!(winner.losses.is_empty() && winner.enemy.is_empty());
        assert_eq!(worths(&loser.enemy[&Piece::Organization(0)]), [0.75]);
        assert_eq!(worths(&loser.losses[&w.units[3].template]), [0.75]);
        assert!(loser.victories.is_empty());
    }

    #[test]
    fn a_company_counts_with_its_home_until_it_loses_it() {
        // `computer-players#stock-counted-with-home`,
        // `computer-players#learning-credited-settlement`
        use crate::denizens::tests::{HALL, MILL, town};
        let mut w = town();
        w.buildings[MILL].health = 10.0;
        run_until(&mut w, 1.5, |w| !w.organizations.is_empty());
        let foe = w.add_new_organization(organization(91, "squad", 2, member(90, [5.0, 5.0], 0.0)));
        let victim = w.organizations[foe].units[0];
        let company = w.organizations[0].units.clone();
        let settings = Learning::default();
        let credited = |w: &mut World| {
            let mut memory = Memory::default();
            memory.watch(w, 2, &settings);
            for &u in &company {
                w.units[u].target = Some(Target::Unit(victim));
            }
            w.note_death(Target::Unit(victim));
            let death = w.deaths.last_mut().unwrap();
            (death.value, death.attacking) = (15.0, 30.0);
            memory.watch(w, 2, &settings);
            memory.enemy.keys().copied().collect::<Vec<_>>()
        };
        assert!(!picture::counted(&w, 0));
        assert_eq!(credited(&mut w), [Piece::Building(HALL)]);
        w.turn_out(HALL);
        assert!(picture::counted(&w, 0));
        assert_eq!(credited(&mut w), [Piece::Organization(0)]);
    }

    /// Player 1's regiment of three and player 2's lone soldier.
    fn three_on_one() -> World {
        let man = |id, x| tgmap::Member {
            fighter: Some(soldier(vec![rifle(12.0, 10.0)])),
            ..member(id, [x, 10.0], 2.0)
        };
        let mut ours = organization(1, "squad", 1, man(2, 10.0));
        ours.members.extend([man(4, 12.0), man(6, 14.0)]);
        ours.formations[0].offsets.extend([[2.0, 0.0], [4.0, 0.0]]);
        let theirs = organization(7, "squad", 2, man(8, 20.0));
        let pathing = tgmap::Pathing::uniform(40, tgmap::Domain::Land);
        World::from_organizations(at_war(), pathing, &[ours, theirs])
    }

    #[test]
    fn an_enemy_that_kills_is_rated_stronger() {
        let now = 1000.0;
        let settings = Learning {
            cv_scale_over_duration: false,
            ..Default::default()
        };
        let piece = Piece::Organization(3);
        let mut memory = Memory::default();
        assert_eq!(memory.enemy_factor(piece, now, &settings), 1.0);
        let notes = vec![note(0.75, 10.0, now), note(1.5, 20.0, now)];
        memory.enemy.insert(piece, notes);
        let f = memory.enemy_factor(piece, now, &settings);
        assert!((f - 2.282).abs() < 1e-3, "{f}");
    }
}
