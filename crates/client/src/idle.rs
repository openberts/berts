//! The idle buttons and their keys, which step through the player's things
//! of a kind one at a time: builders with nothing to do, and organizations
//! that have no HQ. Which are there, and whether each button shows, is
//! worked out here for both interfaces to draw. The keys that step through
//! things of the same sort as what's selected have no buttons.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use render::camera::RtsCamera;
use render::space::world;
use sim::{Piece, Stop};

use crate::intent::{Asked, Intent};
use crate::keys;
use crate::selection::{self, Thing};
use crate::{Loaded, Local, Selection, Sim};

/// What an idle button steps through.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Idle {
    /// Builders with nothing to do.
    Builders,
    /// Organizations with no HQ.
    Detached,
}

impl Idle {
    pub const ALL: [Idle; 2] = [Idle::Builders, Idle::Detached];

    /// What its key and button ask for.
    pub const fn asks(self) -> &'static str {
        match self {
            Idle::Builders => keys::CYCLE_IDLE,
            Idle::Detached => keys::CYCLE_DETACHED,
        }
    }

    /// The panel its button's laid out in.
    pub const fn widget(self) -> &'static str {
        match self {
            Idle::Builders => "IdleButtonBuilder",
            Idle::Detached => "IdleButtonDetachedOrganization",
        }
    }

    /// What its button's [`called`](crate::ui::called), in either
    /// interface.
    pub const fn called(self) -> &'static str {
        match self {
            Idle::Builders => "idle.builders",
            Idle::Detached => "idle.detached",
        }
    }

    /// The organizations of `player`'s it steps through, in order: newest
    /// first ([selection#side-order]).
    ///
    /// [selection#side-order]: ../../../docs/spec/selection.toml
    fn candidates(self, sim: &sim::World, player: u32) -> Vec<usize> {
        let mut candidates = match self {
            Idle::Builders => sim.idle_builders(player),
            Idle::Detached => sim.detached(player),
        };
        candidates.sort_by_key(|&r| std::cmp::Reverse(sim.organization_joined(r)));
        candidates
    }

    /// Whether its button shows for `player`.
    fn shows(self, sim: &sim::World, player: u32) -> bool {
        match self {
            Idle::Builders => !sim.idle_builders(player).is_empty(),
            // Only for those an HQ could take, though the cycle takes in
            // those none could.
            Idle::Detached => sim.attachable(player),
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// Which idle buttons show.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shown([bool; 2]);

impl Shown {
    #[cfg(test)]
    pub(crate) fn all() -> Shown {
        Shown([true, true])
    }

    pub fn get(&self, idle: Idle) -> bool {
        self.0[idle.index()]
    }
}

/// Works out which idle buttons show, as the match changes: Cycle
/// Detached's about once a second of play, so it can lag a change by up
/// to that.
pub fn refresh(
    sim: Res<Sim>,
    local: Res<Local>,
    mut shown: ResMut<Shown>,
    mut looked: bevy::ecs::system::Local<Option<u64>>,
) {
    if !sim.is_changed() && !local.is_changed() {
        return;
    }
    let second = sim.0.time as u64;
    let due = local.is_changed() || *looked != Some(second);
    *looked = Some(second);
    let mut now = *shown;
    for idle in Idle::ALL {
        if idle == Idle::Detached && !due {
            continue;
        }
        now.0[idle.index()] = local.0.is_some_and(|p| idle.shows(&sim.0, p));
    }
    shown.set_if_neq(now);
}

/// Lays each idle button out while there's something for it to step
/// through, in whichever interface it's drawn.
pub fn show(shown: Res<Shown>, mut buttons: Query<(&Idle, &mut Node)>) {
    for (&idle, mut node) in &mut buttons {
        crate::ui::show(&mut node, shown.get(idle));
    }
}

/// What stepping through them reads and changes.
#[derive(SystemParam)]
pub struct CycleParts<'w, 's> {
    sim: Res<'w, Sim>,
    local: Res<'w, Local>,
    loaded: Res<'w, Loaded>,
    selection: ResMut<'w, Selection>,
    scenery: Res<'w, crate::banners::Scenery>,
    cameras: Query<'w, 's, &'static mut RtsCamera>,
}

impl CycleParts<'_, '_> {
    /// Selects the player's next one of `idle` after the one selected,
    /// round to the first again, and looks at it.
    fn step(&mut self, idle: Idle) {
        let Some(player) = self.local.0 else {
            return;
        };
        let mut candidates = idle.candidates(&self.sim.0, player);
        // Those that can't be selected are passed over.
        candidates.retain(|&r| !self.scenery.has(&self.sim.0, r));
        let Some(r) = next(&candidates, self.selection.organizations()) else {
            return;
        };
        *self.selection = Selection::Organizations(vec![r]);
        self.look_at(self.sim.0.leader_position(r));
    }

    /// Selects the player's next thing of the same sort as the one
    /// selected, or the one before it if `back`, and looks at it
    /// ([selection#tab-same-sort]).
    ///
    /// [selection#tab-same-sort]: ../../../docs/spec/selection.toml
    fn step_sort(&mut self, back: bool) {
        let Some(player) = self.local.0 else {
            return;
        };
        let selected = match *self.selection {
            Selection::Nothing => None,
            Selection::Organizations(ref rs) => match rs[..] {
                [r] => Some(Stop::Piece(Piece::Organization(r))),
                _ => return,
            },
            Selection::Building(b) => Some(Stop::Piece(Piece::Building(b))),
            Selection::Flare(id) => Some(Stop::Flare(id)),
        };
        let sim = &self.sim.0;
        let skip = |stop| match stop {
            Stop::Piece(Piece::Organization(r)) => self.scenery.unpickable(sim, r),
            _ => false,
        };
        let Some((stop, at)) = sim.step_on(player, selected, back, skip) else {
            return;
        };
        let thing = match stop {
            Stop::Piece(Piece::Organization(r)) => Thing::Organization(r),
            Stop::Piece(Piece::Building(b)) => Thing::Building(b),
            Stop::Flare(id) => Thing::Flare(id),
        };
        // A city's part selects its city ([selection#tab-city-parts]).
        //
        // [selection#tab-city-parts]: ../../../docs/spec/selection.toml
        let thing = selection::picked(sim, thing);
        self.selection.replace(thing);
        self.look_at(at);
    }

    fn look_at(&mut self, [x, y]: [f32; 2]) {
        for mut camera in &mut self.cameras {
            camera.send_to(world(x, y, self.loaded.map.ground.height_at([x, y])));
        }
    }
}

/// The one of `candidates` to select next, given what's `selected`: the
/// one after the first of those, round to the first again, or the first if
/// that isn't one of them; `None` where there's none, or it's the one
/// alone selected already.
fn next(candidates: &[usize], selected: &[usize]) -> Option<usize> {
    let now = (selected.first()).and_then(|now| candidates.iter().position(|r| r == now));
    let next = (now.and_then(|at| candidates.get(at + 1))).or(candidates.first());
    next.copied().filter(|&r| selected != [r])
}

/// Steps through what each idle key or button asked for steps through, and
/// through things of a sort as their keys ask.
pub fn cycle(mut intents: MessageReader<Intent>, mut parts: CycleParts) {
    let asked = Asked::read(&mut intents);
    for idle in Idle::ALL {
        if asked.wants(idle.asks()) {
            parts.step(idle);
        }
    }
    for (asks, back) in [(keys::CYCLE_NEXT, false), (keys::CYCLE_BACK, true)] {
        if asked.wants(asks) {
            parts.step_sort(back);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_on_from_the_selection_and_round() {
        let candidates = [5, 9, 2];
        assert_eq!(next(&candidates, &[]), Some(5));
        assert_eq!(next(&candidates, &[5]), Some(9));
        assert_eq!(next(&candidates, &[9, 1]), Some(2));
        assert_eq!(next(&candidates, &[2]), Some(5));
        // From one that isn't among them, the first.
        assert_eq!(next(&candidates, &[6]), Some(5));
        // Nothing to step to, or nothing else.
        assert_eq!(next(&[], &[3]), None);
        assert_eq!(next(&[4], &[4]), None);
        assert_eq!(next(&[4], &[4, 7]), Some(4));
    }

    #[test]
    fn each_button_is_laid_out_while_it_has_something_to_step_through() {
        let mut app = App::new();
        app.insert_resource(Shown([true, false]))
            .add_systems(Update, show);
        let builders = app
            .world_mut()
            .spawn((Idle::Builders, Node::default()))
            .id();
        let detached = app
            .world_mut()
            .spawn((Idle::Detached, Node::default()))
            .id();
        app.update();
        let display = |app: &App, e| app.world().get::<Node>(e).unwrap().display;
        assert_eq!(display(&app, builders), Display::Flex);
        assert_eq!(display(&app, detached), Display::None);
    }

    #[test]
    fn the_detached_button_lags_a_change_by_up_to_a_second() {
        let mut app = App::new();
        let world = crate::orders::testing::with_hq(1);
        app.insert_resource(Sim(world))
            .insert_resource(Local(Some(1)))
            .insert_resource(Shown::default())
            .add_systems(Update, refresh);
        app.update();
        let shown = |app: &App| app.world().resource::<Shown>().get(Idle::Detached);
        assert!(shown(&app));
        let attach = sim::Command::Attach { organization: 0 };
        let mut sim = app.world_mut().resource_mut::<Sim>();
        sim.0.apply(1, attach).unwrap();
        sim.0.tick();
        app.update();
        assert!(shown(&app));
        let mut sim = app.world_mut().resource_mut::<Sim>();
        let second = sim.0.time as u64;
        while sim.0.time as u64 == second {
            sim.0.tick();
        }
        app.update();
        assert!(!shown(&app));
    }

    #[test]
    fn nothing_shows_with_no_side_to_play() {
        let mut app = App::new();
        let world = crate::special_ops::tests::operating(0.0);
        app.insert_resource(Sim(world))
            .insert_resource(Local(None))
            .insert_resource(Shown([true, true]))
            .add_systems(Update, refresh);
        app.update();
        assert_eq!(*app.world().resource::<Shown>(), Shown::default());
    }
}
