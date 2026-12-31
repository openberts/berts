//! What the interface is made of, apart from how any interface draws it.
//! A component, such as a question or the game menu, is described on an
//! entity of its own, with a [`Control`] for each thing it can be used
//! for. Whatever works the interface goes through here: [`list`] what's
//! there, [`read`] a control or [`activate`] it, with the same answer
//! whoever asks and however it's drawn.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::ui::{Chosen, Covers};

/// Something a component can be used for. Using it is triggering
/// [`Activate`] on it, which it answers with its own observers. It's
/// [`Chosen`] while it's on or the current choice, and can't be used while
/// it's [`InteractionDisabled`]. One that's [`Visibility::Hidden`] isn't
/// there.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct Control {
    /// What it's called, as a [`ButtonId`](crate::ui::ButtonId) is.
    pub id: String,
    /// What it says, or what's typed in it; empty where that isn't known.
    pub words: String,
}

impl Control {
    pub(crate) fn new(id: impl Into<String>, words: impl Into<String>) -> Self {
        Control {
            id: id.into(),
            words: words.into(),
        }
    }
}

/// Why using a control would come to nothing now, though it can still be
/// used, to be told so.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct Dimmed(pub String);

impl Dimmed {
    /// Has `control`, dimmed as `was`, be dimmed for `why`, or not at all.
    pub(crate) fn keep(control: &mut EntityCommands, was: Option<&Dimmed>, why: Option<String>) {
        if was.map(|d| &d.0) == why.as_ref() {
            return;
        }
        match why {
            Some(why) => _ = control.insert(Dimmed(why)),
            None => _ = control.remove::<Dimmed>(),
        }
    }
}

/// Has `entity`, disabled or not as it `was`, be as it should be `now`,
/// unless it's gone.
pub(crate) fn disable(entity: &mut EntityCommands, was: bool, now: bool) {
    match (was, now) {
        (false, true) => _ = entity.try_insert(InteractionDisabled),
        (true, false) => _ = entity.try_remove::<InteractionDisabled>(),
        _ => {}
    }
}

/// What a control that slides is at. It's moved by triggering a
/// [`ValueChange`](bevy::ui_widgets::ValueChange) on it with the share it's
/// moved to, which it may round to its nearest step.
#[derive(Component, Clone, Debug, PartialEq)]
pub(crate) struct Level {
    /// How far along it is, from 0 to 1.
    pub share: f32,
    /// What it says it's at.
    pub words: String,
}

/// The component a [`Control`] is part of.
#[derive(Component)]
#[relationship(relationship_target = Controls)]
pub(crate) struct ControlOf(pub Entity);

/// A component's controls, in the order they were added.
#[derive(Component)]
#[relationship_target(relationship = ControlOf, linked_spawn)]
pub(crate) struct Controls(Vec<Entity>);

/// Finds components' controls, for an interface to draw.
#[derive(SystemParam)]
pub(crate) struct Described<'w, 's> {
    components: Query<'w, 's, &'static Controls>,
    controls: Query<'w, 's, (&'static Control, Has<InteractionDisabled>)>,
}

/// A control as [`Described`] finds it.
#[derive(Clone, Copy)]
pub(crate) struct Part<'a> {
    pub entity: Entity,
    pub control: &'a Control,
    pub disabled: bool,
}

impl Described<'_, '_> {
    /// The controls of `component`, in order.
    pub(crate) fn controls(&self, component: Entity) -> Vec<Part<'_>> {
        let controls = self.components.get(component).into_iter();
        (controls.flat_map(|c| c.0.iter()))
            .filter_map(|&entity| {
                let (control, disabled) = self.controls.get(entity).ok()?;
                Some(Part {
                    entity,
                    control,
                    disabled,
                })
            })
            .collect()
    }

    /// The control of `component` called `id`.
    pub(crate) fn control(&self, component: Entity, id: &str) -> Option<Part<'_>> {
        let mut controls = self.controls(component).into_iter();
        controls.find(|part| part.control.id == id)
    }
}

/// A control that can be reached, as it stands.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Listed {
    pub entity: Entity,
    pub id: String,
    pub words: String,
    pub chosen: bool,
    pub disabled: bool,
    pub dimmed: Option<String>,
}

/// Why a control can't be activated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unavailable {
    /// There's none so called, or something covers it.
    Missing,
    Disabled,
}

/// The controls that can be reached: those of the undermost component
/// first, each component's in its own order.
pub(crate) fn list(world: &mut World) -> Vec<Listed> {
    let cover = topmost_cover(world);
    let mut components = world.query::<(Entity, &Controls)>();
    let world = &*world;
    let mut reached: Vec<_> = (components.iter(world))
        .filter(|&(component, _)| shown(world, component) && clear_of(world, cover, component))
        .map(|(component, controls)| (layer(world, component), component, controls))
        .collect();
    reached.sort_by_key(|&(layer, component, _)| (layer, component));
    (reached.iter().flat_map(|(.., controls)| controls.0.iter()))
        .filter(|&&entity| world.get::<Visibility>(entity) != Some(&Visibility::Hidden))
        .filter_map(|&entity| {
            let control = world.get::<Control>(entity)?;
            Some(Listed {
                entity,
                id: control.id.clone(),
                words: control.words.clone(),
                chosen: world.get::<Chosen>(entity).is_some_and(|c| c.0),
                disabled: world.get::<InteractionDisabled>(entity).is_some(),
                dimmed: world.get::<Dimmed>(entity).map(|d| d.0.clone()),
            })
        })
        .collect()
}

/// The control called `id`, in any case, if it can be reached.
pub(crate) fn read(world: &mut World, id: &str) -> Option<Listed> {
    let mut listed = list(world).into_iter();
    listed.find(|control| control.id.eq_ignore_ascii_case(id))
}

/// Uses the control called `id`, as pressing it does.
pub(crate) fn activate(world: &mut World, id: &str) -> Result<(), Unavailable> {
    let control = read(world, id).ok_or(Unavailable::Missing)?;
    if control.disabled {
        return Err(Unavailable::Disabled);
    }
    world.trigger(Activate {
        entity: control.entity,
    });
    world.flush();
    Ok(())
}

/// What covers the screen topmost, if anything does, and the layer it's
/// at.
pub(crate) fn topmost_cover(world: &mut World) -> Option<(Entity, i32)> {
    let mut covers = world.query_filtered::<(Entity, &GlobalZIndex), With<Covers>>();
    let world = &*world;
    let up = covers.iter(world).filter(|&(e, _)| shown(world, e));
    up.map(|(e, z)| (e, z.0)).max_by_key(|&(_, z)| z)
}

/// Whether `entity` is on `cover` or over it, or nothing covers the
/// screen.
pub(crate) fn clear_of(world: &World, cover: Option<(Entity, i32)>, entity: Entity) -> bool {
    cover.is_none_or(|(cover, z)| {
        lineage(world, entity).any(|e| e == cover) || layer(world, entity) > z
    })
}

/// Whether `entity` is to be shown, going by it and what it's on. This
/// holds from when it's spawned, before it's first drawn.
fn shown(world: &World, entity: Entity) -> bool {
    let mut said = lineage(world, entity).filter_map(|e| world.get::<Visibility>(e));
    said.find(|v| **v != Visibility::Inherited) != Some(&Visibility::Hidden)
}

/// The layer `entity` is at: its own, or else that of the nearest thing
/// it's on that has one.
fn layer(world: &World, entity: Entity) -> i32 {
    let mut layers = lineage(world, entity).filter_map(|e| world.get::<GlobalZIndex>(e));
    layers.next().map_or(0, |z| z.0)
}

/// `entity`, then each thing it's on, outwards.
fn lineage(world: &World, entity: Entity) -> impl Iterator<Item = Entity> {
    std::iter::successors(Some(entity), |&e| {
        world.get::<ChildOf>(e).map(ChildOf::parent)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::scrim;

    #[derive(Resource, Default)]
    struct Used(Vec<String>);

    /// A component on `layer`, covering the screen, with these controls,
    /// none of it drawn.
    fn component(world: &mut World, layer: i32, ids: &[&str]) -> Entity {
        world.init_resource::<Used>();
        let component = world.spawn(scrim(layer)).id();
        for &id in ids {
            let called = id.to_string();
            world
                .spawn((Control::new(id, "Words"), ControlOf(component)))
                .observe(move |_: On<Activate>, mut used: ResMut<Used>| {
                    used.0.push(called.clone());
                });
        }
        world.flush();
        component
    }

    fn ids(world: &mut World) -> Vec<String> {
        list(world).into_iter().map(|c| c.id).collect()
    }

    #[test]
    fn controls_are_listed_and_used_without_being_drawn() {
        let mut world = World::new();
        component(&mut world, 10, &["menu.b", "menu.a"]);
        assert_eq!(ids(&mut world), ["menu.b", "menu.a"], "in their own order");
        assert_eq!(activate(&mut world, "MENU.A"), Ok(()));
        assert_eq!(world.resource::<Used>().0, ["menu.a"]);
        assert_eq!(activate(&mut world, "menu.c"), Err(Unavailable::Missing));
    }

    #[test]
    fn a_control_says_how_it_stands_and_isnt_used_while_disabled() {
        let mut world = World::new();
        component(&mut world, 10, &["menu.a"]);
        let entity = read(&mut world, "menu.a").unwrap().entity;
        world
            .entity_mut(entity)
            .insert((Chosen(true), InteractionDisabled));
        let control = read(&mut world, "menu.a").unwrap();
        assert!(control.chosen && control.disabled);
        assert_eq!(control.words, "Words");
        assert_eq!(activate(&mut world, "menu.a"), Err(Unavailable::Disabled));
        assert!(world.resource::<Used>().0.is_empty());
    }

    #[test]
    fn a_component_under_another_that_covers_it_cant_be_used() {
        let mut world = World::new();
        component(&mut world, 10, &["menu.a"]);
        let over = component(&mut world, 20, &["question.ok"]);
        assert_eq!(ids(&mut world), ["question.ok"]);
        assert_eq!(activate(&mut world, "menu.a"), Err(Unavailable::Missing));
        // One that leaves the screen uncovered leaves both to use.
        world.entity_mut(over).remove::<Covers>();
        assert_eq!(ids(&mut world), ["menu.a", "question.ok"]);
        world.entity_mut(over).insert((Covers, Visibility::Hidden));
        assert_eq!(ids(&mut world), ["menu.a"], "hidden, it covers nothing");
        world.entity_mut(over).despawn();
        assert_eq!(activate(&mut world, "menu.a"), Ok(()));
    }
}
