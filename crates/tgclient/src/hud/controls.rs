//! The controls of the match's panels, for either interface to draw: the
//! control panel's buttons, the idle buttons, the command grid, the group
//! strip and the special operations. Each asks for what its key does, so
//! what it does is wherever that's answered, and it's kept here as chosen,
//! as disabled and as hidden as the match has it.
//!
//! They're there whichever interface is up, though an interface needn't
//! draw them all, or always.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use crate::components::{Control, ControlOf};
use crate::displays::{Displays, PANELS, Panel};
use crate::drawn::{self, Draws};
use crate::idle::Idle;
use crate::intent::Asks;
use crate::ui::{Chosen, layer};
use crate::{Loaded, Local, Screen, Sim, actions, chat, clock, control_groups, keys, special_ops};

pub struct ControlsPlugin;

impl Plugin for ControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Match), describe.after(special_ops::setup))
            .add_systems(
                Update,
                // Drawn as they are this frame.
                ((keep, hide).in_set(Keep), drawn::follow)
                    .chain()
                    .after(clock::follow)
                    .after(crate::idle::refresh)
                    .after(actions::fill_slots)
                    .after(crate::displays::Keys)
                    .before(super::Draw)
                    .run_if(in_state(Screen::Match)),
            );
    }
}

/// Where the controls are brought up to date with the match.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Keep;

/// Which of the panels' controls one is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HudControl {
    Menu,
    Pause,
    SupplyBorder,
    Chat,
    Slower,
    Faster,
    Panel(Panel),
    Idle(Idle),
    /// The grid's slot, called by what's in it, and hidden while empty.
    Slot(usize),
    /// Selects the control group, by its place from 0.
    Group(usize),
    /// The special operation, by its place in the faction's list.
    Operation(usize),
}

impl HudControl {
    /// What its key asks for.
    pub(crate) fn asks(self) -> String {
        match self {
            HudControl::Menu => crate::pause::MENU.into(),
            HudControl::Pause => clock::PAUSE.into(),
            HudControl::SupplyBorder => keys::SUPPLY_BORDER.into(),
            HudControl::Chat => chat::ACTIVATE.into(),
            HudControl::Slower => clock::SPEED_DOWN.into(),
            HudControl::Faster => clock::SPEED_UP.into(),
            HudControl::Panel(panel) => panel.keys().0.into(),
            HudControl::Idle(idle) => idle.asks().into(),
            HudControl::Slot(n) => actions::widget(n),
            HudControl::Group(n) => control_groups::select_group(n),
            HudControl::Operation(n) => special_ops::action(n),
        }
    }

    /// What it's called, but for those called by what the match has in
    /// them.
    fn id(self) -> String {
        match self {
            HudControl::Menu => "control.menu".into(),
            HudControl::Pause => "clock.pause".into(),
            HudControl::SupplyBorder => "control.supply-border".into(),
            HudControl::Chat => "control.chat".into(),
            HudControl::Slower => "control.slower".into(),
            HudControl::Faster => "control.faster".into(),
            HudControl::Panel(panel) => panel.called().into(),
            HudControl::Idle(idle) => idle.called().into(),
            HudControl::Group(n) => format!("group.{}", n + 1),
            HudControl::Slot(_) | HudControl::Operation(_) => String::new(),
        }
    }

    /// The control panel's button for it, in the game's layouts.
    pub(crate) const fn widget(self) -> Option<&'static str> {
        Some(match self {
            HudControl::Menu => "ButtonMenu",
            HudControl::Pause => "ButtonPause",
            HudControl::SupplyBorder => "ButtonSupplyBorder",
            HudControl::Chat => "ButtonChat",
            HudControl::Slower => "ButtonSpeedDown",
            HudControl::Faster => "ButtonSpeedUp",
            HudControl::Panel(panel) => panel.keys().0,
            _ => return None,
        })
    }

    /// The name and help the game gives its [`widget`](Self::widget), or
    /// these where it has none.
    pub(crate) fn said(self, strings: &tgdata::Strings) -> (String, String) {
        let [name, help] = match self {
            HudControl::Menu => ["Menu", ""],
            HudControl::Pause => ["Pause Game", "Pauses the game."],
            HudControl::SupplyBorder => ["Toggle Supply Border", ""],
            HudControl::Chat => ["Chat", "Allows you to send messages to other players."],
            HudControl::Slower => ["Slower", ""],
            HudControl::Faster => ["Faster", ""],
            HudControl::Panel(Panel::Objectives) => [
                "Display Objectives",
                "Displays a list of mission objectives.",
            ],
            HudControl::Panel(Panel::Technologies) => [
                "Display Technologies",
                "Displays a list of all your technologies.",
            ],
            HudControl::Panel(Panel::MessageLog) => [
                "Display Message Log",
                "Displays a log of all recent messages.",
            ],
            HudControl::Panel(Panel::Politics) => [
                "Display Politics",
                "Shows all sides and their relation to your side.",
            ],
            _ => ["", ""],
        };
        let Some(widget) = self.widget() else {
            return (name.into(), help.into());
        };
        let said = crate::ui::said(strings);
        (
            said(&format!("control_panel_{widget}_ToolTip"), name),
            said(&format!("control_panel_{widget}_tooltip_2"), help),
        )
    }

    /// Whether it's something that's on or off.
    fn switches(self) -> bool {
        matches!(
            self,
            HudControl::Pause | HudControl::SupplyBorder | HudControl::Chat | HudControl::Panel(_)
        )
    }
}

/// What one of the panels' controls are on.
#[derive(Component)]
struct HudPanel;

/// Describes each panel's controls, as the match begins.
fn describe(
    mut commands: Commands,
    loaded: Option<Res<Loaded>>,
    operations: Option<Res<special_ops::Panel>>,
) {
    let strings = loaded.map_or_else(Default::default, |l| l.game.strings());
    let mut panel = |controls: Vec<(HudControl, String, String)>| {
        let root = (
            HudPanel,
            Node::default(),
            Pickable::IGNORE,
            GlobalZIndex(layer::HUD),
            DespawnOnExit(Screen::Match),
        );
        let root = commands.spawn(root).id();
        for (control, id, words) in controls {
            let described = (Control::new(id, words), ControlOf(root), control);
            let mut spawned =
                commands.spawn((described, Asks::new(control.asks()), Visibility::Inherited));
            if control.switches() {
                spawned.insert(Chosen(false));
            }
        }
    };
    let plain = |control: HudControl| (control, control.id(), control.said(&strings).0);
    let buttons = [
        HudControl::Menu,
        HudControl::Pause,
        HudControl::SupplyBorder,
        HudControl::Chat,
        HudControl::Slower,
        HudControl::Faster,
    ];
    let panels = PANELS.map(HudControl::Panel);
    panel(buttons.into_iter().chain(panels).map(plain).collect());
    panel(Idle::ALL.map(HudControl::Idle).map(plain).into());
    panel(
        (0..actions::SLOTS)
            .map(HudControl::Slot)
            .map(plain)
            .collect(),
    );
    panel(
        (0..control_groups::GROUPS)
            .map(HudControl::Group)
            .map(plain)
            .collect(),
    );
    let operations = operations.iter().flat_map(|p| &p.operations);
    let operation = |op: &special_ops::Operation| {
        let id = special_ops::called(op.id.as_str());
        (HudControl::Operation(op.index), id, op.name.clone())
    };
    panel(operations.map(operation).collect());
}

/// How a [`HudControl`] stands.
type Standing = (
    Entity,
    &'static HudControl,
    &'static mut Control,
    &'static mut Visibility,
    Option<&'static mut Chosen>,
    Has<InteractionDisabled>,
);

/// Keeps each control as the match has it.
#[allow(clippy::too_many_arguments)]
fn keep(
    mut commands: Commands,
    mut controls: Query<Standing>,
    pause: Res<clock::PauseState>,
    border: Res<crate::supply::Border>,
    chat: Res<chat::Chat>,
    displays: Res<Displays>,
    idle: Res<crate::idle::Shown>,
    grid: Res<actions::Shown>,
    (sim, local): (Option<Res<Sim>>, Res<Local>),
) {
    for (entity, &which, mut control, mut visibility, chosen, disabled) in &mut controls {
        let on = match which {
            HudControl::Pause => pause.paused,
            HudControl::SupplyBorder => border.0,
            HudControl::Chat => chat.is_open(),
            HudControl::Panel(panel) => displays.is_open(panel),
            _ => false,
        };
        if let Some(mut chosen) = chosen {
            chosen.set_if_neq(Chosen(on));
        }
        let usable = match which {
            // Not by those who may not pause, such as anyone only watching.
            HudControl::Pause => pause.usable,
            // ([special-ops#button-disabled])
            //
            // [special-ops#button-disabled]: ../../../../docs/spec/special-ops.toml
            HudControl::Operation(n) => (sim.as_ref().zip(local.0))
                .is_some_and(|(sim, player)| sim.0.check(player, &special_ops::probe(n)).is_ok()),
            _ => true,
        };
        match (usable, disabled) {
            (true, true) => _ = commands.entity(entity).remove::<InteractionDisabled>(),
            (false, false) => _ = commands.entity(entity).insert(InteractionDisabled),
            _ => {}
        }
        let there = match which {
            HudControl::Idle(kind) => idle.get(kind),
            HudControl::Slot(n) => {
                let id = grid.names[n].as_deref().unwrap_or_default();
                if control.id != id {
                    control.id = id.into();
                }
                !id.is_empty()
            }
            _ => true,
        };
        visibility.set_if_neq(crate::ui::visible(there));
    }
}

/// Hides the panels for as long as the letterbox hides the interface. The
/// curtains hide what's drawn only while a frame is, which would leave the
/// controls there to use in between.
fn hide(
    sim: Option<Res<Sim>>,
    fixed: Res<Time<Fixed>>,
    mut panels: Query<&mut Visibility, With<HudPanel>>,
) {
    let up = crate::curtains::interface_up(sim, fixed);
    for mut visibility in &mut panels {
        visibility.set_if_neq(crate::ui::visible(up));
    }
}

/// Has `button`, being spawned, draw the match's `which` control, and use
/// it when pressed.
pub(crate) fn draws(button: &mut EntityCommands, which: HudControl) {
    button.queue(move |mut button: EntityWorldMut| {
        let control = button.world_scope(|world| {
            let mut controls = world.query::<(Entity, &HudControl)>();
            let mut found = controls.iter(world).filter(|&(_, c)| *c == which);
            found.next().map(|(entity, _)| entity)
        });
        match control {
            Some(control) => _ = button.insert(Draws(control)).observe(drawn::presses),
            None => warn!("the match has no {which:?} for the interface to draw"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{self, Unavailable};
    use crate::intent::{Asked, Intent};
    use bevy::ecs::system::RunSystemOnce;
    use bevy::ui_widgets::Activate;

    fn app() -> App {
        let mut app = App::new();
        app.add_message::<Intent>()
            .add_observer(crate::intent::send)
            .insert_resource(clock::PauseState {
                paused: false,
                usable: true,
            })
            .init_resource::<crate::supply::Border>()
            .init_resource::<chat::Chat>()
            .init_resource::<Displays>()
            .init_resource::<crate::idle::Shown>()
            .init_resource::<actions::Shown>()
            .insert_resource(Local(Some(1)))
            .insert_resource(Sim(special_ops::tests::operating(0.0)))
            .insert_resource(special_ops::tests::panel())
            .add_systems(Startup, describe)
            .add_systems(Update, ((keep, hide), drawn::follow).chain())
            .init_resource::<Time<Fixed>>();
        app.update();
        app
    }

    fn asked(app: &mut App) -> Vec<String> {
        let read = |mut intents: MessageReader<Intent>| {
            let asked = Asked::read(&mut intents);
            asked.all().map(|i| i.0.clone()).collect::<Vec<_>>()
        };
        let asked = app.world_mut().run_system_once(read).unwrap();
        app.world_mut().resource_mut::<Messages<Intent>>().clear();
        asked
    }

    #[test]
    fn each_control_asks_for_what_its_key_does_with_nothing_drawn() {
        let mut app = app();
        // As the hotkey files name what each key gives.
        for (id, asks) in [
            ("control.menu", "ButtonMenu"),
            ("control.supply-border", "ButtonSupplyBorder"),
            ("control.chat", "ChatActivate"),
            ("control.faster", "SpeedUp"),
            ("control.slower", "SpeedDown"),
            ("panel.technologies", "ButtonTechnology"),
        ] {
            components::activate(app.world_mut(), id).unwrap();
            assert_eq!(asked(&mut app), [asks]);
        }
        components::activate(app.world_mut(), "group.3").unwrap();
        assert_eq!(asked(&mut app), [control_groups::select_group(2)]);
    }

    #[test]
    fn a_slots_control_is_called_by_whats_in_it_and_gone_while_its_empty() {
        let mut app = app();
        let there = |app: &mut App| components::read(app.world_mut(), "action.move").is_some();
        assert!(!there(&mut app));
        app.world_mut().resource_mut::<actions::Shown>().names[4] = Some("action.move".into());
        app.update();
        components::activate(app.world_mut(), "action.move").unwrap();
        assert_eq!(asked(&mut app), [actions::widget(4)]);
        app.world_mut().resource_mut::<actions::Shown>().names[4] = None;
        app.update();
        assert!(!there(&mut app));
    }

    #[test]
    fn switches_are_chosen_while_on_and_pausing_is_only_for_those_who_may() {
        let mut app = app();
        let read = |app: &mut App, id: &str| {
            app.update();
            let control = components::read(app.world_mut(), id).unwrap();
            (control.chosen, control.disabled)
        };
        assert_eq!(read(&mut app, "clock.pause"), (false, false));
        *app.world_mut().resource_mut::<clock::PauseState>() = clock::PauseState {
            paused: true,
            usable: false,
        };
        assert_eq!(read(&mut app, "clock.pause"), (true, true));
        app.insert_resource(crate::supply::Border(true));
        assert_eq!(read(&mut app, "control.supply-border"), (true, false));
        app.insert_resource(Displays::showing(Panel::Politics));
        assert_eq!(read(&mut app, "panel.politics"), (true, false));
        assert_eq!(read(&mut app, "panel.objectives"), (false, false));
    }

    #[test]
    fn an_operation_is_disabled_until_it_can_be_used() {
        let mut app = app();
        let operations = &app.world().resource::<special_ops::Panel>().operations;
        let id = special_ops::called(operations[0].id.as_str());
        let used = components::activate(app.world_mut(), &id);
        assert_eq!(used, Err(Unavailable::Disabled));
        app.world_mut().resource_mut::<Sim>().0 = special_ops::tests::operating(450.0);
        app.update();
        assert_eq!(components::activate(app.world_mut(), &id), Ok(()));
        assert_eq!(asked(&mut app), [special_ops::action(0)]);
    }

    #[test]
    fn theres_nothing_to_use_while_the_letterbox_hides_the_interface() {
        let mut app = app();
        let there = |app: &mut App, on| {
            let mut sim = app.world_mut().resource_mut::<Sim>();
            let at = sim.0.time;
            sim.0.triggers.letterbox = Some(tgsim::Slide {
                on,
                at,
                seconds: 0.0,
            });
            app.update();
            components::read(app.world_mut(), "control.chat").is_some()
        };
        assert!(!there(&mut app, true));
        assert!(there(&mut app, false));
    }

    #[test]
    fn a_button_drawing_one_goes_by_its_name_looks_as_it_does_and_uses_it() {
        let mut app = app();
        app.world_mut().resource_mut::<actions::Shown>().names[0] = Some("action.stop".into());
        let mut commands = app.world_mut().commands();
        let mut button = commands.spawn_empty();
        draws(&mut button, HudControl::Slot(0));
        let button = button.id();
        app.update();
        let called = |app: &App| {
            let id = app.world().get::<crate::ui::ButtonId>(button);
            id.map(|id| id.0.clone())
        };
        assert_eq!(called(&app).as_deref(), Some("action.stop"));
        app.world_mut().trigger(Activate { entity: button });
        app.world_mut().flush();
        assert_eq!(asked(&mut app), [actions::widget(0)]);
        // Another mouse button's click isn't a use of it.
        let mut held = app.world_mut().entity_mut(button);
        held.insert(crate::intent::NotLeft);
        app.world_mut().trigger(Activate { entity: button });
        app.world_mut().flush();
        assert!(asked(&mut app).is_empty());
        app.world_mut().resource_mut::<actions::Shown>().names[0] = None;
        app.update();
        assert_eq!(called(&app), None);
    }
}
