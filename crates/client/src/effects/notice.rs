//! Noticing what happens in the sim that plays an effect: shots,
//! landings, health crossing a threshold, states entered and left, and
//! things made.

use bevy::prelude::*;
use data::{HealthCue, HealthTrigger, Id, VfxCue, Weapon};
use render::{MapObject, Playing};
use sim::states::{CONSTRUCTION, STRUCTURE_UPGRADING};
use sim::{Attack, Landing, Operated, Scripted, Target, World};

use crate::sound::Spot;
use crate::views::{BuildingView, UnitView};
use crate::{Loaded, Sim};

use super::{Aim, Effects, Scenery, Source};

/// What a view's thing was last seen doing, to notice the events of.
#[derive(Component, Default)]
pub(crate) struct Seen {
    pub(super) shot: Option<(f32, usize)>,
    /// As a unit, the last of its attacks, and whether its end's been seen.
    pub(super) attack: Option<(Attack, bool)>,
    /// As a unit, the last shot of its defender weapons.
    pub(super) defended: Option<(f32, usize)>,
    /// A share of its maximum.
    pub(super) health: f32,
    pub(super) states: Vec<Id>,
    /// It's been seen complete in the world.
    pub(super) finished: bool,
    /// The properties it was seen holding that show effects.
    pub(super) held: Vec<Id>,
    /// As a site, the game time its health last changed.
    pub(super) worked: Option<f32>,
    /// As a site, whether it was being worked on at its last look, which
    /// it takes once a second.
    pub(super) at_work: bool,
    /// The second of the match it last looked in, as a site.
    pub(super) looked: Option<u64>,
}

impl Seen {
    /// What was seen of a building, for the new model it's drawn with once
    /// it's upgraded: nothing that plays on it does yet, but what the
    /// upgrade started ends on it.
    pub(crate) fn upgraded(self) -> Seen {
        let ends = [CONSTRUCTION, STRUCTURE_UPGRADING, AT_WORK].map(Id::from);
        let mut states = self.states;
        states.retain(|s| ends.contains(s));
        Seen {
            states,
            finished: false,
            held: Vec::new(),
            ..self
        }
    }
}

/// When something happened: in seconds played and game time.
#[derive(Clone, Copy)]
pub(super) struct When {
    pub(super) at: f64,
    pub(super) time: f32,
    /// For an attack, the index of its weapon.
    pub(super) weapon: Option<usize>,
    /// For a projectile, where it landed; for a special operation, its
    /// centre.
    pub(super) landed: Option<[f32; 2]>,
}

/// What a thing is doing now, to compare with what it was [`Seen`] doing.
pub(super) struct Now<'a> {
    pub(super) states: Vec<Id>,
    pub(super) health: f32,
    pub(super) shot: Option<(f32, usize)>,
    pub(super) weapon: Option<&'a Weapon>,
    pub(super) target: Option<Aim>,
    /// What that shot was applied to as it went off.
    pub(super) applied: &'a [Target],
    /// It's in the world complete: a unit, or a building done going up
    /// that's still there ([effects](../../../../docs/spec/effects.toml#when-constructed)).
    pub(super) finished: bool,
    pub(super) held: Vec<Id>,
    /// As a unit, its last attack, whose start and end come apart from
    /// its shot.
    pub(super) attack: Attacked<'a>,
    /// As a unit, its defender weapons' last shot, kept apart from its own.
    pub(super) defended: Shot<'a>,
}

/// A thing's last shot, as [`Now`] has it.
#[derive(Clone, Copy, Default)]
pub(super) struct Shot<'a> {
    pub(super) shot: Option<(f32, usize)>,
    pub(super) weapon: Option<&'a Weapon>,
    pub(super) target: Option<Aim>,
    /// What that shot was applied to as it went off.
    pub(super) applied: &'a [Target],
}

/// A unit's last attack, and the weapons it's by index into.
#[derive(Clone, Copy, Default)]
pub(super) struct Attacked<'a> {
    pub(super) last: Option<Attack>,
    pub(super) weapons: &'a [Weapon],
}

/// The state a site is in while it's being worked on.
pub(super) const AT_WORK: &str = "active_construction";
/// The kind of effect that sinks a site into the ground by the share of
/// its health it's yet to gain.
pub(super) const RAISE: &str = "VFXCONSTRUCTIONRAISEMODIFIER";

pub(super) use sim::states::DEAD;

/// The properties a unit holds, until its remains are taken off the map
/// ([special-ops](../../../../docs/spec/special-ops.toml#whenadded-effects));
/// a regiment's living leader plays those its regiment holds, as the
/// regiment's.
pub(super) fn held(sim: &World, unit: usize) -> Vec<Id> {
    let alive = sim.units[unit].alive();
    let lies = sim.units[unit].died.is_some() && sim.unit_on_map(unit);
    if !alive && !lies {
        return Vec::new();
    }
    let organization = &sim.organizations[sim.units[unit].organization];
    let leads = sim.leader_unit(sim.units[unit].organization) == Some(unit);
    let regiments = (organization.properties.iter()).filter(|_| leads);
    let mut out: Vec<Id> = Vec::new();
    for p in sim.lasting(unit).chain(regiments.map(|h| &h.property)) {
        if !out.contains(p) {
            out.push(p.clone());
        }
    }
    out
}

/// The properties a building holds for a time, until it's off the map,
/// remains and all.
pub(super) fn building_held(sim: &World, b: usize) -> Vec<Id> {
    let properties = &sim.buildings[b].properties;
    match sim.building_on_map(b) {
        true => properties.iter().map(|h| h.property.clone()).collect(),
        false => Vec::new(),
    }
}

/// `health` as a share of `max`.
pub(super) fn share(health: f32, max: f32) -> f32 {
    match max > 0.0 {
        true => (health / max).max(0.0),
        false => 1.0,
    }
}

/// The states entered and those left, going from `before` to `after`.
pub(super) fn changes<'a>(before: &'a [Id], after: &'a [Id]) -> (Vec<&'a Id>, Vec<&'a Id>) {
    let entered = after.iter().filter(|s| !before.contains(s));
    let left = before.iter().filter(|s| !after.contains(s));
    (entered.collect(), left.collect())
}

pub(super) fn by_state(cues: &[(Id, VfxCue)], state: &str) -> Vec<VfxCue> {
    cues.iter()
        .filter(|(s, _)| *s == state)
        .map(|(_, c)| c.clone())
        .collect()
}

/// The health commands a change of health from `before` to `after`, both
/// shares of the maximum, runs, by index: those whose threshold it crosses,
/// and with any of them, the relative ones too.
pub(super) fn crossed(cues: &[HealthCue], before: f32, after: f32) -> Vec<usize> {
    let runs = |h: &HealthCue| match h.trigger {
        HealthTrigger::Below => before > h.health && after <= h.health,
        HealthTrigger::Above => before <= h.health && after > h.health,
        HealthTrigger::Decrease => before - after > h.health,
        HealthTrigger::Increase => after - before > h.health,
    };
    let any_absolute = cues.iter().any(|h| absolute(h) && runs(h));
    (cues.iter().enumerate())
        .filter(|(_, h)| runs(h) || (any_absolute && !absolute(h)))
        .map(|(i, _)| i)
        .collect()
}

/// The absolute health commands whose threshold a change of health from
/// `before` to `after` crosses back, by index, which stops what they
/// started ([effects](../../../../docs/spec/effects.toml#health-effects-last)).
pub(super) fn recrossed(cues: &[HealthCue], before: f32, after: f32) -> Vec<usize> {
    let back = |h: &HealthCue| match h.trigger {
        HealthTrigger::Below => before <= h.health && after > h.health,
        HealthTrigger::Above => before > h.health && after <= h.health,
        HealthTrigger::Decrease | HealthTrigger::Increase => false,
    };
    (cues.iter().enumerate())
        .filter(|(_, h)| back(h))
        .map(|(i, _)| i)
        .collect()
}

/// Whether a health command runs on its health crossing a threshold, rather
/// than on a big enough change.
pub(super) fn absolute(h: &HealthCue) -> bool {
    matches!(h.trigger, HealthTrigger::Below | HealthTrigger::Above)
}

/// Whether a command played every `every` shots plays on the shot that
/// many shots have come before.
pub(super) fn on_shot(every: u32, before: u32) -> bool {
    before.is_multiple_of(every.max(1))
}

/// What's read of a thing's view, a `V`, to notice what it does.
type Noticed<V> = (
    Entity,
    &'static V,
    Option<&'static mut Seen>,
    Option<&'static mut Playing>,
);

/// Queues the effect commands of what units and buildings did since last
/// seen, and of scenery for being there.
#[allow(clippy::too_many_arguments)]
pub(super) fn notice(
    mut commands: Commands,
    sim: Res<Sim>,
    loaded: Res<Loaded>,
    time: Res<Time>,
    mut effects: ResMut<Effects>,
    mut sounds: ResMut<crate::sound::Sounds>,
    numbers: Res<super::DamageNumbers>,
    mut units: Query<Noticed<UnitView>>,
    mut buildings: Query<Noticed<BuildingView>, Without<UnitView>>,
    scenery: Query<(Entity, &MapObject), NewScenery>,
) {
    // Only what the sim does sets anything off, so on a frame it hasn't
    // changed only views new to it need a look.
    let moved = sim.is_changed();
    let sim = &sim.0;
    let ground = &loaded.map.ground;
    let at = When {
        at: time.elapsed_secs_f64(),
        time: sim.time,
        weapon: None,
        landed: None,
    };
    if moved {
        happened(sim, ground, &time, &mut effects, &mut sounds, numbers.0, at);
    }
    // Before the first step, all there is the map placed.
    let placed = sim.steps == 0;
    let loaded = !std::mem::replace(&mut effects.begun, true);
    for (e, view, seen, playing) in &mut units {
        if !moved && seen.is_some() {
            continue;
        }
        let unit = &sim.units[view.unit];
        let fighter = unit.fighter.as_ref();
        let now = Now {
            states: sim.unit_states(view.unit),
            health: share(unit.health, sim.max_health(view.unit)),
            shot: unit.shot,
            weapon: unit.shot.and_then(|(_, w)| fighter?.weapons.get(w)),
            target: unit.shot_at,
            applied: &unit.applied,
            finished: true,
            held: held(sim, view.unit),
            attack: Attacked {
                last: unit.attack,
                weapons: fighter.map_or(&[], |f| &f.weapons),
            },
            defended: (unit.defender.as_ref()).map_or_else(Shot::default, |d| Shot {
                shot: d.shot,
                weapon: d.shot.and_then(|(_, w)| fighter?.weapons.get(w)),
                target: d.shot_at,
                applied: &d.applied,
            }),
        };
        let me = Target::Unit(view.unit);
        let stored = if loaded {
            now.states.clone()
        } else {
            Vec::new()
        };
        let plays = see(
            &mut commands,
            &mut effects,
            e,
            seen,
            me,
            unit.template.as_str(),
            now,
            at,
            placed,
            &stored,
        );
        play_over(playing, &plays);
    }
    for (e, view, seen, playing) in &mut buildings {
        if !moved && seen.is_some() {
            continue;
        }
        let b = &sim.buildings[view.building];
        let now = Now {
            states: sim.building_states(view.building),
            health: share(b.health, b.max_health()),
            shot: b.shot,
            weapon: b.shot.and_then(|(_, w)| b.fighter.weapons.get(w)),
            target: b.shot_at,
            applied: &b.applied,
            finished: b.unpacking.is_none() && !b.constructing && !b.gone(),
            held: building_held(sim, view.building),
            attack: Attacked::default(),
            defended: Shot::default(),
        };
        let me = Target::Building(view.building);
        let plays = see(
            &mut commands,
            &mut effects,
            e,
            seen,
            me,
            b.template.as_str(),
            now,
            at,
            placed,
            &b.stored,
        );
        play_over(playing, &plays);
    }
    for (e, object) in &scenery {
        effects.create(Source::Scenery(e), &object.0.head.template, at);
        commands.entity(e).insert(Scenery);
    }
    // What's just been queued was aimed at things where they are now.
    for (_, play) in &mut effects.queued {
        if play.aimed.is_none()
            && let Some(target) = play.target
        {
            play.aimed = Some(Spot::aimed(sim, ground, target).in_world(Some(ground)));
        }
    }
}

/// Has the model `playing` poses play each of `animations` over the rest.
fn play_over(playing: Option<Mut<Playing>>, animations: &[Id]) {
    if let (Some(mut playing), false) = (playing, animations.is_empty()) {
        for ids in animations {
            playing.play_over(ids.as_str());
        }
    }
}

/// Queues the effects and sounds of the landings, special operations, hits
/// and scripted effects the sim has had since last seen.
fn happened(
    sim: &World,
    ground: &map::Ground,
    time: &Time,
    effects: &mut Effects,
    sounds: &mut crate::sound::Sounds,
    numbers: bool,
    at: When,
) {
    let fresh = |l: &&Landing| effects.landed.is_none_or(|t| l.time > t);
    let landings: Vec<Landing> = sim.landings.iter().filter(fresh).cloned().collect();
    for l in &landings {
        let w = &l.shot;
        effects.land(l, w, at.at);
        // One whose shooter's gone sounds for its own side from where it
        // lands.
        let owner = l.from.map_or(l.by, |f| sim.owner(f));
        if let Some(p) = &w.projectile {
            let to = Spot::aimed(sim, ground, l.target);
            let at = effects.drawn_landing(l);
            sounds.landed(time, p, at, to, owner);
        }
        let from = l
            .from
            .map_or(Spot::Ground(l.at), |f| Spot::of(sim, ground, f));
        let aimed = Some(l.target);
        let applied = &l.applied;
        super::per_target_sounds(sounds, time, sim, ground, w, applied, aimed, from, owner);
    }
    if let Some(l) = landings.last() {
        effects.landed = Some(l.time);
    }
    // None of those there before the first look have only just come.
    let seen = effects.summoned.replace(sim.time).unwrap_or(sim.time);
    for s in sim.summoned.iter().filter(|s| s.at >= seen) {
        let Some(by) = s.by else {
            continue;
        };
        let weapons = sim.any_fighter(by).map_or(&[][..], |f| &f.weapons);
        if let Some(w) = weapons.iter().find(|w| w.id.as_ref() == Some(&s.operation)) {
            let when = When { time: s.at, ..at };
            effects.conjure(by, w, &sim.brought_by(s), when);
        }
    }
    let operated = newly_operated(sim, effects.operated);
    for o in &operated {
        effects.operate(o, at.at);
        if let Some(cues) = effects.operations.get(&o.operation) {
            match o.at {
                Some(at) => sounds.shot(time, &cues.sounds, at, at, o.player),
                None => sounds.unplaced(time, &cues.sounds, o.player),
            }
        }
    }
    if let Some(o) = operated.last() {
        effects.operated = Some(o.time);
    }
    let seen = effects.dealt;
    for d in sim.dealt().iter().filter(|d| d.number > seen) {
        effects.deal(d, numbers, at.at);
        effects.dealt = d.number;
    }
    let shown = &sim.triggers.shown;
    for s in shown.get(effects.shown..).unwrap_or_default() {
        match &s.scripted {
            Scripted::Vfx {
                vfx,
                at: on,
                degrees,
            } => {
                effects.scripted(vfx, *on, *degrees, s.at, at.at);
            }
            Scripted::Sound { audio, at: on } => sounds.scripted(time, audio, *on),
            _ => {}
        }
    }
    effects.shown = shown.len();
}

/// The map's own scenery not yet seen.
type NewScenery = (Without<Scenery>, crate::fog::IsScenery);

/// What a target is, whether it's living or not.
pub(super) fn fighter(sim: &World, t: Target) -> Option<&data::Fighter> {
    match t {
        Target::Unit(u) => sim.units[u].fighter.as_ref(),
        Target::Building(b) => Some(&sim.buildings[b].fighter),
    }
}

/// How a thing doing what it does `now` is first seen: in no state and
/// unfired, and at the health it has, or at full health if the map
/// `placed` it, so that a map's damage plays as if just dealt
/// ([effects](../../../../docs/spec/effects.toml#stored-damage-effects)).
pub(super) fn first_seen(now: &Now, placed: bool) -> Seen {
    Seen {
        shot: now.shot,
        attack: now.attack.last.map(|a| (a, true)),
        defended: now.defended.shot,
        health: if placed { 1.0 } else { now.health },
        ..Seen::default()
    }
}

/// Witnesses what a view's thing did, seeing it first as [`first_seen`]
/// has it, in those of the states it was `stored` in that it's still in;
/// the animations of its own that has it play.
#[allow(clippy::too_many_arguments)]
pub(super) fn see(
    commands: &mut Commands,
    effects: &mut Effects,
    e: Entity,
    seen: Option<Mut<Seen>>,
    me: Target,
    template: &str,
    now: Now,
    at: When,
    placed: bool,
    stored: &[Id],
) -> Vec<Id> {
    match seen {
        Some(mut seen) => effects.witness(me, template, &mut seen, now, at),
        None => {
            let mut seen = first_seen(&now, placed);
            effects.create(Source::Thing(me), template, at);
            let held = now.states.iter().filter(|s| stored.contains(s));
            seen.states = held.cloned().collect();
            effects.load(me, template, &seen.states, at);
            let plays = effects.witness(me, template, &mut seen, now, at);
            commands.entity(e).insert(seen);
            plays
        }
    }
}

/// The special operations used since the one at `last` whose effects can
/// play. One used since the last tick waits for the next, which lays the
/// sight it gives: until then its effects would be lost in the fog
/// ([special-ops](../../../../docs/spec/special-ops.toml#strike-sight)).
fn newly_operated(sim: &World, last: Option<f32>) -> Vec<Operated> {
    (sim.operated.iter())
        .filter(|o| o.time < sim.time && last.is_none_or(|t| o.time > t))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_operations_effects_wait_for_the_tick_that_lays_its_sight() {
        let mut w = crate::orders::testing::fresh();
        let used = Operated {
            time: w.time,
            player: 1,
            operation: Id::from("carpet_bomb"),
            at: Some([10.0, 10.0]),
        };
        let at = used.time;
        w.operated.push(used);
        assert!(newly_operated(&w, None).is_empty());
        w.tick();
        assert_eq!(newly_operated(&w, None), w.operated);
        assert_eq!(w.operated.len(), 1);
        assert!(newly_operated(&w, Some(at)).is_empty());
    }

    #[test]
    fn a_regiments_leader_plays_what_the_regiment_holds() {
        let mut w = crate::orders::testing::fresh();
        w.organizations[0].properties.push(sim::Held {
            property: Id::from("resupplied"),
            until: 100.0,
            by: None,
        });
        w.organizations[0].primary = Some(0);
        let leader = w.organizations[0].units[0];
        assert_eq!(held(&w, leader), [Id::from("resupplied")]);
        // Once he's dead, whoever took over does.
        let next = w.units.len();
        w.units.push(w.units[leader].clone());
        w.organizations[0].units.push(next);
        assert!(held(&w, next).is_empty());
        w.units[leader].died = Some(w.time);
        assert!(held(&w, leader).is_empty());
        assert_eq!(held(&w, next), [Id::from("resupplied")]);
    }

    #[test]
    fn the_dead_hold_their_own_properties_until_their_remains_go() {
        let mut rules = sim::Rules::default();
        rules.remains.insert("soldier".into(), [1.0, 1.0]);
        let mut w = crate::orders::testing::fresh_by(rules);
        let hold = |property: &str| sim::Held {
            property: Id::from(property),
            until: 100.0,
            by: None,
        };
        let leader = w.organizations[0].units[0];
        w.organizations[0].primary = Some(0);
        w.organizations[0].properties.push(hold("resupplied"));
        w.units[leader].properties.push(hold("courage"));
        assert_eq!(held(&w, leader), ["courage", "resupplied"].map(Id::from));
        w.units[leader].died = Some(w.time);
        assert_eq!(held(&w, leader), [Id::from("courage")]);
        w.time += 2.0;
        assert!(held(&w, leader).is_empty());
    }
}
