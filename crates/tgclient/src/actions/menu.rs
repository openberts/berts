//! The action menu as a component: a control for each action it offers now,
//! described by what the action is, costs and wants. The [`Page`] says what
//! the menu's open at; opening another, or anything else that changes which
//! actions there are, has it describe them afresh, so that a control is
//! only ever one action's.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use tgsim::{Lacking, Researchable};

use crate::components::{Control, ControlOf, Dimmed};
use crate::control_groups::ControlGroups;
use crate::drawn::Draws;
use crate::intent::Asks;
use crate::keys::Bindings;
use crate::messages::MessageLog;
use crate::ui::{ButtonId, Chosen};
use crate::{Local, Selection, Sim};

use super::layout::{allied, allies, builds, contents, escorted, lit};
use super::looks::Looks;
use super::press::{bound, called};
use super::tips::Grounds;
use super::{Designs, Entry, Menu, ORDERS, Page, Refusal, SLOTS, Shown, Slot, Tip};

/// The action menu, whose controls are its [`Action`]s.
#[derive(Component)]
pub(crate) struct ActionMenu;

/// What one of the menu's controls does, for an interface to draw.
#[derive(Component, Clone, PartialEq, Debug)]
pub struct Action {
    /// Its place in the grid.
    pub(crate) slot: usize,
    pub(crate) entry: Entry,
    pub(crate) face: Face,
    /// The commands it sends, as the game names them.
    pub(crate) carries: Vec<String>,
    /// What it is, costs and needs, and why it can't be used now.
    pub(crate) tip: Tip,
}

impl Action {
    /// The menu it opens, if that's what it does.
    pub(crate) fn opens(&self) -> Option<Menu> {
        match self.entry {
            Entry::Open(menu) => Some(menu),
            Entry::Order(i) if ORDERS[i].1 == Some(super::Give::Build) => Some(Menu::Build),
            _ => None,
        }
    }

    /// Why using it would do nothing now, if it wouldn't.
    pub(crate) fn why(&self) -> Option<String> {
        // A greyed technology's says only what it wants, as its title.
        let wants = || self.tip.title.words();
        (!self.face.ready).then(|| self.tip.why.clone().unwrap_or_else(wants))
    }
}

/// How an action's button shows, whichever interface draws it.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Face {
    pub icon: Option<Handle<Image>>,
    /// Whether pressing it can do anything now; its icon's greyed if not.
    pub ready: bool,
    /// The colour its icon is drawn in, where it's an ally's.
    pub tint: Option<[f32; 3]>,
}

/// The actions the menu offers now.
#[derive(SystemParam)]
pub struct Actions<'w, 's>(Query<'w, 's, &'static Action>);

impl Actions<'_, '_> {
    /// The action in the grid's `slot`.
    pub(crate) fn at(&self, slot: usize) -> Option<&Action> {
        self.0.iter().find(|action| action.slot == slot)
    }

    /// The commands the action in each slot sends.
    pub(crate) fn carried(&self) -> [Option<&[String]>; SLOTS] {
        std::array::from_fn(|slot| Some(self.at(slot)?.carries.as_slice()))
    }
}

/// What a page of the menu holds, before it's described.
pub(super) struct Contents {
    pub(super) entries: [Option<Entry>; SLOTS],
    pub(super) faces: [Option<Face>; SLOTS],
    /// What the player lacks for each recruit the menu offers, and how
    /// each research it lists stands.
    pub(super) lacks: Vec<Lacking>,
    pub(super) researches: Vec<Researchable>,
}

/// An action as it's to be described.
pub(super) struct Described {
    pub(super) id: String,
    pub(super) name: String,
    lit: bool,
    pub(super) action: Action,
}

/// What actions are described from, besides what's selected.
pub(super) struct From<'a> {
    pub(super) sim: &'a tgsim::World,
    pub(super) looks: &'a Looks,
    pub(super) local: Option<u32>,
    pub(super) refusal: &'a Refusal,
    pub(super) bindings: &'a Bindings,
    /// What the allies are called, in order.
    pub(super) ally_names: &'a [String],
    /// For the names of what's refused.
    pub(super) log: Option<&'a MessageLog>,
}

/// Describes each action of `contents`, `page`'s for `selection`.
pub(super) fn describe(
    contents: &Contents,
    page: Page,
    selection: &Selection,
    from: &From,
) -> Vec<Described> {
    let (sim, looks) = (from.sim, from.looks);
    let (selected, building) = (selection.organizations(), selection.building());
    let recruiter = super::recruiter(sim, selection);
    let menu = looks.menu(sim, recruiter);
    let list = building.map_or(&[][..], |b| sim.research_list(b));
    let builds = builds(sim, selected, building);
    // The ally page's actions are called by the sides they're for.
    let allies: Vec<String> = (allies(sim, from.local).into_iter())
        .filter_map(|side| sim.sides.player(side))
        .map(|p| p.name.clone())
        .collect();
    let escorted = match building {
        Some(b) => sim.buildings[b].airbase.escort,
        None => escorted(sim, selected).unwrap_or(false),
    };
    let grounds = Grounds {
        page,
        contents,
        selected,
        building,
        recruiter,
        from,
    };
    let within = (menu, &builds[..], &looks.team[..]);
    let one = |slot: usize| {
        let (entry, face) = (contents.entries[slot]?, contents.faces[slot].clone()?);
        let id = called(entry, within, list, (&allies, escorted))?;
        let (name, tip) = grounds.of(slot, entry);
        Some(Described {
            id,
            name,
            lit: lit(entry, page),
            action: Action {
                slot,
                entry,
                face,
                carries: bound(entry, page, within, list),
                tip,
            },
        })
    };
    (0..SLOTS).filter_map(one).collect()
}

/// What the menu's actions are kept with.
type Kept = (
    Entity,
    &'static mut Control,
    &'static mut Action,
    &'static mut Chosen,
    Option<&'static Dimmed>,
);

/// Keeps the menu offering the actions of the page and the selection, for
/// their keys, scripts and whichever interface draws it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn offer(
    mut commands: Commands,
    menu: Single<(Entity, Ref<ActionMenu>)>,
    mut offered: Query<Kept>,
    page: Res<Page>,
    selection: Res<Selection>,
    (sim, looks): (Res<Sim>, Res<Looks>),
    (local, mut last_people): (Res<Local>, bevy::ecs::system::Local<Vec<u32>>),
    (groups, orders): (Res<ControlGroups>, Res<crate::Orders>),
    designs: Designs,
    (refusal, bindings, leaders): (Res<Refusal>, Res<Bindings>, Res<crate::Leaders>),
    log: Option<Res<MessageLog>>,
    mut shown: ResMut<Shown>,
) {
    // The orders change every frame the sim's played, so who's playing is
    // compared with last time instead.
    let people = crate::chat::people(&orders, local.0);
    let moved = menu.1.is_added()
        || page.is_changed()
        || selection.is_changed()
        || sim.is_changed()
        || looks.is_changed()
        || local.is_changed()
        || groups.is_changed()
        || designs.kept.is_changed()
        || refusal.is_changed()
        || bindings.is_changed()
        || leaders.is_changed()
        || log.as_ref().is_some_and(|log| log.is_changed())
        || *last_people != people;
    if !moved {
        return;
    }
    let sim = &sim.0;
    // Others' things have no actions of their own, nor anything for a key
    // to use, but a player with allies has the team commands whatever is
    // selected.
    let mine = crate::selection::commanded(sim, local.0, &selection);
    let nothing = Selection::Nothing;
    let on = if mine { &*selection } else { &nothing };
    let mut now = Shown {
        commanded: mine || allied(sim, local.0),
        favourites: None,
    };
    let behavior = groups.behavior(on.organizations());
    let mut holds = match now.commanded {
        true => contents(*page, sim, &looks, on, local.0, behavior, &people),
        false => Contents::empty(),
    };
    *last_people = people;
    if mine {
        now.favour(*page, selection.building(), &designs, &looks);
    }
    // The player's own flare has Cancel, its only command, as well.
    let own =
        (selection.flare().and_then(|id| sim.flare(id))).is_some_and(|f| Some(f.owner) == local.0);
    if own
        && *page == Page::Orders
        && let Some(slot) = looks.cancel_flare.0.map(|p| p.slot).filter(|&s| s < SLOTS)
    {
        now.commanded = true;
        holds.entries[slot] = Some(Entry::CancelFlare);
        holds.faces[slot] = Some(Face {
            icon: looks.cancel_flare.1.icon.clone(),
            ready: true,
            tint: None,
        });
    }
    shown.set_if_neq(now);
    let map = log.as_ref().map(|l| l.map_strings()).unwrap_or_default();
    let ally_names: Vec<String> = (allies(sim, local.0).into_iter())
        .filter_map(|side| sim.sides.player(side))
        .map(|p| leaders.owner(p, &sim.sides, &map))
        .collect();
    let from = From {
        sim,
        looks: &looks,
        local: local.0,
        refusal: &refusal,
        bindings: &bindings,
        ally_names: &ally_names,
        log: log.as_deref(),
    };
    keep(
        &mut commands,
        menu.0,
        &mut offered,
        describe(&holds, *page, on, &from),
    );
}

/// Keeps `menu`'s controls as `now`, in the grid's order.
fn keep(commands: &mut Commands, menu: Entity, offered: &mut Query<Kept>, now: Vec<Described>) {
    let mut had: Vec<_> = offered.iter_mut().collect();
    had.sort_by_key(|(_, _, action, ..)| action.slot);
    let same = had.len() == now.len()
        && (had.iter().zip(&now)).all(|((_, control, action, ..), now)| {
            action.slot == now.action.slot && control.id == now.id
        });
    if !same {
        for (entity, ..) in had {
            commands.entity(entity).despawn();
        }
        for Described {
            id,
            name,
            lit,
            action,
        } in now
        {
            let why = action.why();
            let mut control = commands.spawn((
                Control::new(id, name),
                ControlOf(menu),
                Asks::new(super::widget(action.slot)),
                Chosen(lit),
                action,
            ));
            if let Some(why) = why {
                control.insert(Dimmed(why));
            }
        }
        return;
    }
    for ((entity, mut control, mut action, mut chosen, dimmed), now) in had.into_iter().zip(now) {
        let why = now.action.why();
        if dimmed.map(|d| &d.0) != why.as_ref() {
            match why {
                Some(why) => _ = commands.entity(entity).insert(Dimmed(why)),
                None => _ = commands.entity(entity).remove::<Dimmed>(),
            }
        }
        if control.words != now.name {
            control.words = now.name;
        }
        chosen.set_if_neq(Chosen(now.lit));
        action.set_if_neq(now.action);
    }
}

impl Contents {
    fn empty() -> Contents {
        Contents {
            entries: Default::default(),
            faces: Default::default(),
            lacks: Vec::new(),
            researches: Vec::new(),
        }
    }
}

/// Has each grid button, of either interface, draw the action in its slot.
/// An interface may take a button down the same frame.
pub(crate) fn draw_slots(
    mut commands: Commands,
    actions: Query<(Entity, &Action)>,
    buttons: Query<(Entity, &Slot, Option<&Draws>)>,
) {
    for (button, slot, draws) in &buttons {
        let mut found = actions.iter().filter(|(_, action)| action.slot == slot.0);
        match (found.next().map(|(entity, _)| entity), draws) {
            (Some(action), draws) if draws.is_none_or(|d| d.0 != action) => {
                _ = commands.entity(button).try_insert(Draws(action));
            }
            (None, Some(_)) => {
                _ = (commands.entity(button)).try_remove::<(Draws, ButtonId, Chosen)>();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::components::{self, Unavailable};
    use crate::drawn;

    /// The action in `slot` sending `carries`, which can be used if `ready`.
    pub(crate) fn action(slot: usize, carries: &str, ready: bool) -> Action {
        Action {
            slot,
            entry: Entry::Pack,
            face: Face { ready, ..default() },
            carries: vec![carries.into()],
            tip: Tip {
                title: crate::ui::Marked::plain("Pack"),
                ..default()
            },
        }
    }

    /// What the menu's to offer: each action's slot and id, with why it
    /// can't be used, if it can't.
    #[derive(Resource, Clone, Default)]
    struct Now(Vec<(usize, &'static str, Option<&'static str>)>);

    fn app() -> App {
        let mut app = App::new();
        let menu = app.world_mut().spawn((ActionMenu, Node::default())).id();
        let offer = move |mut commands: Commands, mut offered: Query<Kept>, now: Res<Now>| {
            let one = |&(slot, id, why): &(usize, &str, Option<&str>)| {
                let mut action = action(slot, id, why.is_none());
                action.tip.why = why.map(Into::into);
                Described {
                    id: id.into(),
                    name: id.to_uppercase(),
                    lit: false,
                    action,
                }
            };
            let now = now.0.iter().map(one).collect();
            keep(&mut commands, menu, &mut offered, now);
        };
        app.init_resource::<Now>()
            .add_systems(Update, (offer, draw_slots, drawn::follow).chain());
        app
    }

    fn offer(app: &mut App, now: &[(usize, &'static str, Option<&'static str>)]) {
        app.insert_resource(Now(now.into()));
        app.update();
    }

    fn ids(app: &mut App) -> Vec<String> {
        let listed = components::list(app.world_mut()).into_iter();
        listed.map(|c| c.id).collect()
    }

    #[test]
    fn a_control_is_one_actions_for_as_long_as_its_offered() {
        let mut app = app();
        let find = |app: &mut App, id| components::read(app.world_mut(), id);
        offer(
            &mut app,
            &[(0, "action.stop", None), (4, "action.pack", None)],
        );
        let pack = find(&mut app, "action.pack").unwrap();
        assert_eq!((&*pack.words, pack.dimmed), ("ACTION.PACK", None));
        // How it stands changes and it's the same one.
        let why = Some("Under siege");
        offer(
            &mut app,
            &[(0, "action.stop", None), (4, "action.pack", why)],
        );
        let dimmed = find(&mut app, "action.pack").unwrap();
        assert_eq!(dimmed.entity, pack.entity);
        assert_eq!(dimmed.dimmed.as_deref(), why);
        // It can still be used, to be told so.
        assert!(!dimmed.disabled);
        offer(
            &mut app,
            &[(0, "action.stop", None), (4, "action.pack", None)],
        );
        assert_eq!(find(&mut app, "action.pack").unwrap().dimmed, None);
        // Another in its place is another's.
        offer(
            &mut app,
            &[(2, "action.move", None), (4, "action.sell", None)],
        );
        assert_eq!(ids(&mut app), ["action.move", "action.sell"]);
        assert!(app.world().get_entity(pack.entity).is_err());
        let gone = components::activate(app.world_mut(), "action.pack");
        assert_eq!(gone, Err(Unavailable::Missing));
        offer(&mut app, &[]);
        assert!(ids(&mut app).is_empty());
    }

    #[test]
    fn the_grid_keeps_its_order_as_actions_come_and_go() {
        let mut app = app();
        offer(&mut app, &[(4, "action.pack", None)]);
        offer(
            &mut app,
            &[(0, "action.stop", None), (4, "action.pack", None)],
        );
        assert_eq!(ids(&mut app), ["action.stop", "action.pack"]);
    }

    #[test]
    fn a_grid_button_draws_whichever_action_is_in_its_slot() {
        let mut app = app();
        let button = app.world_mut().spawn(Slot(4)).id();
        let called = |app: &App| {
            let id = app.world().get::<ButtonId>(button);
            id.map(|id| id.0.clone())
        };
        for id in ["action.pack", "action.sell"] {
            offer(&mut app, &[(4, id, None)]);
            assert_eq!(called(&app).as_deref(), Some(id));
        }
        offer(&mut app, &[(0, "action.stop", None)]);
        assert_eq!(called(&app), None);
        assert!(app.world().get::<Draws>(button).is_none());
    }

    #[test]
    fn a_button_taken_down_as_its_drawn_is_left_be() {
        let mut app = App::new();
        app.world_mut()
            .spawn((Control::new("action.pack", ""), action(0, "", true)));
        app.world_mut().spawn(Slot(0));
        app.world_mut().spawn((Slot(1), crate::ui::called("gone")));
        let take_down = |slots: Query<Entity, With<Slot>>, mut commands: Commands| {
            slots.iter().for_each(|e| commands.entity(e).despawn());
        };
        app.add_systems(
            Update,
            (take_down, draw_slots, super::super::sound_slots).chain_ignore_deferred(),
        );
        app.update();
    }
}
