//! How either interface draws the [`components`](crate::components) both
//! share. Whichever is up draws a [`Picture`] of a component under its
//! entity, whose buttons draw the component's controls; when the interface
//! changes, the picture goes for the next one to draw.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use crate::components::{Control, Described};
use crate::ui::Chosen;

pub struct DrawnPlugin;

impl Plugin for DrawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (follow, warn_undrawn)
                .after(crate::confirm::Draw)
                .after(crate::pause::Draw)
                .after(crate::saves::Draw)
                .before(bevy::ui::UiSystems::Prepare),
        );
    }
}

/// Something described, once an interface has drawn it.
#[derive(Component)]
pub(crate) struct Drawn;

/// What an interface drew something [`Drawn`] with, under it.
#[derive(Component)]
pub(crate) struct Picture;

/// What's drawn for a [`Control`], which it's kept looking like.
#[derive(Component)]
pub(crate) struct Draws(pub Entity);

/// Has `button` draw `control`, and use it when pressed.
pub(crate) fn draws(button: &mut EntityCommands, control: Entity) {
    let presses = move |_: On<Activate>, mut commands: Commands| {
        commands.trigger(Activate { entity: control });
    };
    button.insert(Draws(control)).observe(presses);
}

/// What's drawn for a control, and how it's drawn now.
type Drawing = (
    Entity,
    &'static Draws,
    Option<&'static Chosen>,
    Has<InteractionDisabled>,
);

/// Keeps what's drawn for each control as chosen and as disabled as the
/// control is.
fn follow(
    mut commands: Commands,
    drawn: Query<Drawing>,
    controls: Query<(Option<&Chosen>, Has<InteractionDisabled>), With<Control>>,
) {
    for (entity, of, lit, greyed) in &drawn {
        let Ok((chosen, disabled)) = controls.get(of.0) else {
            continue;
        };
        if let Some(chosen) = chosen.filter(|&c| lit != Some(c)) {
            commands.entity(entity).insert(Chosen(chosen.0));
        }
        match (disabled, greyed) {
            (true, false) => _ = commands.entity(entity).insert(InteractionDisabled),
            (false, true) => _ = commands.entity(entity).remove::<InteractionDisabled>(),
            _ => {}
        }
    }
}

/// Warns of each control that could be used but that the interface drew
/// nothing for, so that a player can't.
fn warn_undrawn(
    components: Query<Entity, Added<Drawn>>,
    described: Described,
    drawn: Query<&Draws>,
) {
    for component in &components {
        for id in undrawn(component, &described, &drawn) {
            warn!("the interface draws nothing for {id}");
        }
    }
}

fn undrawn(component: Entity, described: &Described, drawn: &Query<&Draws>) -> Vec<String> {
    (described.controls(component).into_iter())
        .filter(|part| !part.disabled && !drawn.iter().any(|of| of.0 == part.entity))
        .map(|part| part.control.id.clone())
        .collect()
}

/// What's described as `T` and drawn.
type DrawnAs<T> = (With<T>, With<Drawn>);

/// Takes down the pictures of everything described as `T`, for the
/// interface up next to draw.
pub(crate) fn redraw<T: Component>(
    mut commands: Commands,
    described: Query<(Entity, Option<&Children>), DrawnAs<T>>,
    pictures: Query<(), With<Picture>>,
) {
    for (root, children) in &described {
        commands.entity(root).try_remove::<Drawn>();
        for &child in children.into_iter().flatten() {
            if pictures.contains(child) {
                commands.entity(child).try_despawn();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Component)]
    struct Question;

    #[test]
    fn redrawing_takes_down_only_the_picture() {
        let mut app = App::new();
        app.add_systems(Update, redraw::<Question>);
        let world = app.world_mut();
        let root = world.spawn((Question, Drawn)).id();
        let picture = world.spawn((Picture, ChildOf(root))).id();
        let other = world.spawn(ChildOf(root)).id();
        app.update();
        let world = app.world();
        assert!(world.get::<Drawn>(root).is_none());
        assert!(world.get_entity(picture).is_err());
        assert!(world.get_entity(other).is_ok());
    }

    #[test]
    fn a_control_nothings_drawn_for_is_noticed_unless_its_disabled() {
        use crate::components::ControlOf;
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let component = world.spawn(Drawn).id();
        let control = |id: &str| (Control::new(id, ""), ControlOf(component));
        let drawn = world.spawn(control("drawn")).id();
        world.spawn(Draws(drawn));
        world.spawn(control("missed"));
        world.spawn((control("greyed"), InteractionDisabled));
        fn missed(
            up: Single<Entity, With<Drawn>>,
            described: Described,
            drawn: Query<&Draws>,
        ) -> Vec<String> {
            undrawn(*up, &described, &drawn)
        }
        let missed = world.run_system_once(missed).unwrap();
        assert_eq!(missed, ["missed"]);
    }

    #[test]
    fn a_drawn_button_uses_its_control_and_looks_as_it_does() {
        #[derive(Resource, Default)]
        struct Used(usize);
        let mut app = App::new();
        app.init_resource::<Used>().add_systems(Update, follow);
        let world = app.world_mut();
        let control = world
            .spawn((Control::new("a", "A"), Chosen(true), InteractionDisabled))
            .observe(|_: On<Activate>, mut used: ResMut<Used>| used.0 += 1)
            .id();
        let mut commands = world.commands();
        let mut button = commands.spawn_empty();
        draws(&mut button, control);
        let button = button.id();
        app.update();
        let world = app.world_mut();
        assert!(world.get::<Chosen>(button).unwrap().0);
        assert!(world.get::<InteractionDisabled>(button).is_some());
        let mut control = world.entity_mut(control);
        control
            .insert(Chosen(false))
            .remove::<InteractionDisabled>();
        app.update();
        let world = app.world_mut();
        assert!(!world.get::<Chosen>(button).unwrap().0);
        assert!(world.get::<InteractionDisabled>(button).is_none());
        world.trigger(Activate { entity: button });
        world.flush();
        assert_eq!(world.resource::<Used>().0, 1);
    }
}
