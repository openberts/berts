//! How either interface draws the [`components`](crate::components) both
//! share. Whichever is up draws a [`Picture`] of a component under its
//! entity, whose buttons draw the component's controls; when the interface
//! changes, the picture goes for the next one to draw.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, SliderValue, ValueChange};

use crate::components::{Control, Described, Level};
use crate::intent::NotLeft;
use crate::ui::{ButtonId, Chosen};

pub struct DrawnPlugin;

impl Plugin for DrawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (follow, slide, read, warn_undrawn)
                .before(crate::ui::Paint)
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
    button.insert(Draws(control)).observe(presses);
}

/// Has `button`, being spawned, draw the control that's `which`.
pub(crate) fn pictures<T: Component + PartialEq + std::fmt::Debug>(
    button: &mut EntityCommands,
    which: T,
) {
    button.queue(move |mut button: EntityWorldMut| {
        let control = button.world_scope(|world| {
            let mut controls = world.query_filtered::<(Entity, &T), With<Control>>();
            let mut found = controls.iter(world).filter(|&(_, c)| *c == which);
            found.next().map(|(entity, _)| entity)
        });
        match control {
            Some(control) => _ = button.insert(Draws(control)),
            None => warn!("there's no {which:?} for the interface to draw"),
        }
    });
}

/// [`pictures`], also using the control when `button`'s pressed.
pub(crate) fn draws_the<T: Component + PartialEq + std::fmt::Debug>(
    button: &mut EntityCommands,
    which: T,
) {
    pictures(button, which);
    button.observe(presses);
}

/// Uses the control a pressed button [`Draws`].
pub(crate) fn presses(
    activate: On<Activate>,
    drawn: Query<&Draws, Without<NotLeft>>,
    mut commands: Commands,
) {
    if let Ok(&Draws(entity)) = drawn.get(activate.entity) {
        commands.trigger(Activate { entity });
    }
}

/// Has `slider` draw `control`, a [`Level`], and move it when it's moved.
pub(crate) fn slides(slider: &mut EntityCommands, control: Entity) {
    slider.insert(Draws(control)).observe(
        move |moved: On<ValueChange<f32>>, mut commands: Commands| {
            commands.trigger(ValueChange {
                source: control,
                value: moved.value,
                is_final: moved.is_final,
            });
        },
    );
}

/// Text drawn for a control, kept saying what it does.
#[derive(Component, Clone, Copy)]
pub(crate) enum Reads {
    /// The control's own words.
    Words(Entity),
    /// What the control's [`Level`] says it's at.
    Level(Entity),
}

fn read(mut texts: Query<(&Reads, &mut Text)>, controls: Query<&Control>, levels: Query<&Level>) {
    for (reads, mut text) in &mut texts {
        let words = match *reads {
            Reads::Words(control) => controls.get(control).ok().map(|c| &c.words),
            Reads::Level(control) => levels.get(control).ok().map(|l| &l.words),
        };
        if let Some(words) = words.filter(|&w| *w != text.0) {
            text.0.clone_from(words);
        }
    }
}

/// Keeps each slider of ours where the control it draws is.
fn slide(
    mut commands: Commands,
    sliders: Query<(Entity, &Draws, &SliderValue)>,
    levels: Query<&Level>,
) {
    for (slider, of, at) in &sliders {
        if let Ok(level) = levels.get(of.0)
            && level.share != at.0
        {
            (commands.entity(slider)).try_insert(SliderValue(level.share));
        }
    }
}

/// What's drawn for a control, and how it's drawn now.
type Drawing = (
    Entity,
    &'static Draws,
    Option<&'static ButtonId>,
    Option<&'static Chosen>,
    Has<InteractionDisabled>,
);

/// How a control stands.
type Standing = (
    &'static Control,
    Option<&'static Visibility>,
    Option<&'static Chosen>,
    Has<InteractionDisabled>,
);

/// Keeps what's drawn for each control called what the control is, if it's
/// there, and as chosen and as disabled. An interface may take a button
/// down the same frame.
pub(crate) fn follow(
    mut commands: Commands,
    drawn: Query<Drawing>,
    controls: Query<Standing, With<Control>>,
) {
    for (entity, of, called, lit, greyed) in &drawn {
        let Ok((control, visibility, chosen, disabled)) = controls.get(of.0) else {
            continue;
        };
        let there = visibility != Some(&Visibility::Hidden);
        match (there, called) {
            (true, Some(called)) if called.0 == control.id => {}
            (true, _) => {
                let called = crate::ui::called(&control.id);
                _ = commands.entity(entity).try_insert(called);
            }
            (false, Some(_)) => _ = commands.entity(entity).try_remove::<ButtonId>(),
            (false, None) => {}
        }
        if let Some(chosen) = chosen.filter(|&c| lit != Some(c)) {
            commands.entity(entity).try_insert(Chosen(chosen.0));
        }
        crate::components::disable(&mut commands.entity(entity), greyed, disabled);
    }
}

/// Warns of each control that could be used but that the interface drew
/// nothing for, so that a player can't.
fn warn_undrawn(
    components: Query<Entity, Added<Drawn>>,
    described: Described,
    shown: Query<&Visibility>,
    drawn: Query<&Draws>,
) {
    for component in &components {
        for id in undrawn(component, &described, &shown, &drawn) {
            warn!("the interface draws nothing for {id}");
        }
    }
}

fn undrawn(
    component: Entity,
    described: &Described,
    shown: &Query<&Visibility>,
    drawn: &Query<&Draws>,
) -> Vec<String> {
    let there = |control| shown.get(control) != Ok(&Visibility::Hidden);
    (described.controls(component).into_iter())
        .filter(|part| !part.disabled && there(part.entity))
        .filter(|part| !drawn.iter().any(|of| of.0 == part.entity))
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
    fn a_control_nothings_drawn_for_is_noticed_unless_it_cant_be_used() {
        use crate::components::ControlOf;
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let component = world.spawn(Drawn).id();
        let control = |id: &str| (Control::new(id, ""), ControlOf(component));
        let drawn = world.spawn(control("drawn")).id();
        world.spawn(Draws(drawn));
        world.spawn(control("missed"));
        world.spawn((control("greyed"), InteractionDisabled));
        world.spawn((control("hidden"), Visibility::Hidden));
        fn missed(
            up: Single<Entity, With<Drawn>>,
            described: Described,
            shown: Query<&Visibility>,
            drawn: Query<&Draws>,
        ) -> Vec<String> {
            undrawn(*up, &described, &shown, &drawn)
        }
        let missed = world.run_system_once(missed).unwrap();
        assert_eq!(missed, ["missed"]);
    }

    #[test]
    fn a_drawn_slider_moves_its_control_and_stays_where_it_is() {
        #[derive(Resource, Default)]
        struct Moved(Vec<f32>);
        let mut app = App::new();
        app.init_resource::<Moved>()
            .add_systems(Update, (slide, read));
        let world = app.world_mut();
        let level = Level {
            share: 0.25,
            words: "25%".into(),
        };
        let control = world
            .spawn((Control::new("a", "A"), level))
            .observe(|to: On<ValueChange<f32>>, mut moved: ResMut<Moved>| {
                moved.0.push(to.value);
            })
            .id();
        let mut commands = world.commands();
        let mut slider = commands.spawn(SliderValue(0.0));
        slides(&mut slider, control);
        let slider = slider.id();
        let said = world.spawn((Text::default(), Reads::Level(control))).id();
        app.update();
        let world = app.world_mut();
        assert_eq!(world.get::<SliderValue>(slider).unwrap().0, 0.25);
        assert_eq!(world.get::<Text>(said).unwrap().0, "25%");
        world.trigger(ValueChange {
            source: slider,
            value: 0.75f32,
            is_final: true,
        });
        world.flush();
        assert_eq!(world.resource::<Moved>().0, [0.75]);
        // It's the control that says where it is now.
        assert_eq!(world.get::<SliderValue>(slider).unwrap().0, 0.25);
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
