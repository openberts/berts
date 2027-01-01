//! The controls of the match's panels, for either interface to draw: the
//! control panel's buttons, the idle buttons, the command grid, the object
//! display, the favourites bar, the company editor, the group strip, the
//! special operations, the display panels' close buttons, the message log's
//! icons and the chat bar. Most ask for what their keys do, so what they do
//! is wherever that's answered, and they're kept here as chosen, as disabled
//! and as hidden as the match has them.
//!
//! They're there whichever interface is up, though an interface needn't
//! draw them all, or always.

use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use crate::company_editor::EditorControls;
use crate::components::{Control, ControlOf};
use crate::displays::{Displays, PANELS, Panel};
use crate::drawn;
use crate::favourites::{self, FavouriteControls};
use crate::idle::Idle;
use crate::intent::Asks;
use crate::object_display::ObjectControls;
use crate::ui::{Chosen, layer};
use crate::{
    Loaded, Local, Screen, Sim, actions, chat, clock, control_groups, keys, messages, special_ops,
};

pub struct ControlsPlugin;

impl Plugin for ControlsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(Screen::Match),
            describe.after(special_ops::setup).after(favourites::setup),
        )
        .add_systems(
            Update,
            // Drawn as they are this frame.
            ((keep, hide).in_set(Keep), drawn::follow)
                .chain()
                .after(clock::follow)
                .after(crate::idle::refresh)
                .after(actions::draw_slots)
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
    /// Closes the panel, there while it's up.
    Close(Panel),
    Idle(Idle),
    /// Has the game pick where structures go, there while the
    /// [settlements' page](crate::settlements) is up.
    AutoPlace,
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
            HudControl::Close(panel) => panel.keys().1.into(),
            HudControl::Idle(idle) => idle.asks().into(),
            HudControl::AutoPlace => crate::settlements::AUTO_PLACE.into(),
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
            HudControl::Close(_) => "panel.close".into(),
            HudControl::Idle(idle) => idle.called().into(),
            HudControl::AutoPlace => "settlements.auto-place".into(),
            HudControl::Group(n) => format!("group.{}", n + 1),
            HudControl::Operation(_) => String::new(),
        }
    }

    /// Whether `game` has what it's for.
    pub(crate) fn offered(self, game: &data::GameData) -> bool {
        match self {
            HudControl::AutoPlace
            | HudControl::Panel(Panel::Settlements)
            | HudControl::Close(Panel::Settlements) => crate::settlements::offered(game),
            _ => true,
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
    pub(crate) fn said(self, strings: &data::Strings) -> (String, String) {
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
            HudControl::Panel(Panel::Settlements) => [
                "Settlement Management",
                "View and manage all your settlements.",
            ],
            HudControl::AutoPlace => ["Structure Auto Place", ""],
            HudControl::Close(_) => ["Close", ""],
            _ => ["", ""],
        };
        let Some(widget) = self.widget() else {
            return (name.into(), help.into());
        };
        let said = crate::ui::said(strings);
        // A game with a side panel has its tabs' own.
        let tab = format!("control_panel_SidePanelTabs_{widget}_tooltip");
        let (name, help) = (said(&format!("{tab}_name"), name), said(&tab, help));
        (
            said(&format!("control_panel_{widget}_ToolTip"), &name),
            said(&format!("control_panel_{widget}_tooltip_2"), &help),
        )
    }

    /// Whether it's something that's on or off.
    fn switches(self) -> bool {
        matches!(
            self,
            HudControl::Pause
                | HudControl::SupplyBorder
                | HudControl::Chat
                | HudControl::Panel(_)
                | HudControl::AutoPlace
        )
    }
}

/// What one of the panels' controls are on, and when it's up.
#[derive(Component, Clone, Copy, PartialEq, Eq)]
enum HudPanel {
    Always,
    /// The object display and the favourites bar take turns.
    Object,
    Favourites,
    /// While the bar's open.
    Chat,
    /// While the settlements' page is up.
    Settlements,
}

/// Describes each panel's controls, as the match begins.
fn describe(
    mut commands: Commands,
    loaded: Option<Res<Loaded>>,
    operations: Option<Res<special_ops::Panel>>,
    designs: Option<Res<favourites::Looks>>,
    chat: Res<chat::Words>,
) {
    let strings = (loaded.as_ref()).map_or_else(Default::default, |l| l.game.strings());
    // With no game to ask, none of what only some have.
    let offered = |control: &HudControl| match &loaded {
        Some(loaded) => control.offered(&loaded.game),
        None => !matches!(control, HudControl::Panel(Panel::Settlements)),
    };
    let mut panel = |up: HudPanel, controls: Vec<(HudControl, String, String)>| {
        let root = (
            up,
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
        root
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
    let panels = PANELS.map(HudControl::Panel).into_iter().filter(offered);
    let always = HudPanel::Always;
    panel(
        always,
        buttons.into_iter().chain(panels).map(plain).collect(),
    );
    panel(always, Idle::ALL.map(HudControl::Idle).map(plain).into());
    // Which offer their own.
    let [menu, object, bar, editor, lines, line, page] = [
        always,
        HudPanel::Object,
        HudPanel::Favourites,
        always,
        always,
        HudPanel::Chat,
        HudPanel::Settlements,
    ]
    .map(|up| panel(up, Vec::new()));
    panel(
        always,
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
    panel(always, operations.map(operation).collect());
    let closes = panel(always, PANELS.map(HudControl::Close).map(plain).into());
    let placing = panel(HudPanel::Settlements, vec![plain(HudControl::AutoPlace)]);
    for page in [page, placing] {
        commands.entity(page).insert(GlobalZIndex(layer::DIALOG));
    }
    (commands.entity(page)).insert(crate::settlements::PageControls);
    commands.entity(menu).insert(actions::ActionMenu);
    commands.entity(object).insert(ObjectControls);
    crate::formations::describe(&mut commands, object);
    commands.entity(bar).insert(FavouriteControls);
    favourites::describe(&mut commands, bar, designs.map_or(0, |d| d.slots()));
    // Its window goes over the rest.
    (commands.entity(editor)).insert((EditorControls, GlobalZIndex(layer::HUD_TOP)));
    (commands.entity(closes)).insert(GlobalZIndex(layer::DIALOG));
    commands.entity(lines).insert(messages::LogControls);
    (commands.entity(line)).insert(GlobalZIndex(layer::CHAT));
    chat::describe(&mut commands, line, &chat);
}

/// How a [`HudControl`] stands.
type Standing = (
    Entity,
    &'static HudControl,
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
    placing: Option<Res<crate::placing::AutoPlacing>>,
    (sim, local): (Option<Res<Sim>>, Res<Local>),
) {
    for (entity, &which, mut visibility, chosen, disabled) in &mut controls {
        let on = match which {
            HudControl::Pause => pause.paused,
            HudControl::SupplyBorder => border.0,
            HudControl::Chat => chat.is_open(),
            HudControl::Panel(panel) => displays.is_open(panel),
            HudControl::AutoPlace => placing.as_ref().is_some_and(|p| p.0),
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
        crate::components::disable(&mut commands.entity(entity), disabled, !usable);
        let there = match which {
            HudControl::Idle(kind) => idle.get(kind),
            HudControl::Close(panel) => displays.is_open(panel),
            _ => true,
        };
        visibility.set_if_neq(crate::ui::visible(there));
    }
}

/// Hides the panels for as long as the letterbox hides the interface. The
/// curtains hide what's drawn only while a frame is, which would leave the
/// controls there to use in between. Those that come and go are there
/// only while they're up.
fn hide(
    sim: Option<Res<Sim>>,
    fixed: Res<Time<Fixed>>,
    shown: Option<Res<actions::Shown>>,
    chat: Res<chat::Chat>,
    displays: Res<Displays>,
    mut panels: Query<(&mut Visibility, &HudPanel)>,
) {
    let up = crate::curtains::interface_up(sim, fixed);
    let favourites = shown.is_some_and(|s| s.favourites.is_some());
    for (mut visibility, panel) in &mut panels {
        let there = match panel {
            HudPanel::Always => true,
            HudPanel::Object => !favourites,
            HudPanel::Favourites => favourites,
            HudPanel::Chat => chat.is_open(),
            HudPanel::Settlements => displays.is_open(Panel::Settlements),
        };
        visibility.set_if_neq(crate::ui::visible(up && there));
    }
}

/// Has `button`, being spawned, draw the match's `which` control, and use
/// it when pressed.
pub(crate) fn draws(button: &mut EntityCommands, which: HudControl) {
    drawn::draws_the(button, which);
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
            .init_resource::<chat::Words>()
            .init_resource::<Displays>()
            .init_resource::<crate::idle::Shown>()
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
    fn whichever_panel_is_up_is_closed_as_its_own_key_does() {
        let mut app = app();
        assert!(components::read(app.world_mut(), "panel.close").is_none());
        for (panel, asks) in [
            (Panel::MessageLog, "MessageLogToggle"),
            (Panel::Objectives, "ObjectivesDisplayClose"),
        ] {
            app.insert_resource(Displays::showing(panel));
            app.update();
            components::activate(app.world_mut(), "panel.close").unwrap();
            assert_eq!(asked(&mut app), [asks]);
        }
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
            sim.0.triggers.letterbox = Some(sim::Slide {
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
        let mut commands = app.world_mut().commands();
        let mut button = commands.spawn_empty();
        draws(&mut button, HudControl::Idle(Idle::Detached));
        let button = button.id();
        let called = |app: &App| {
            let id = app.world().get::<crate::ui::ButtonId>(button);
            id.map(|id| id.0.clone())
        };
        app.update();
        assert_eq!(called(&app), None, "nothing's idle");
        app.insert_resource(crate::idle::Shown::all());
        app.update();
        assert_eq!(called(&app).as_deref(), Some(Idle::Detached.called()));
        app.world_mut().trigger(Activate { entity: button });
        app.world_mut().flush();
        assert_eq!(asked(&mut app), [Idle::Detached.asks()]);
        // Another mouse button's click isn't a use of it.
        let mut held = app.world_mut().entity_mut(button);
        held.insert(crate::intent::NotLeft);
        app.world_mut().trigger(Activate { entity: button });
        app.world_mut().flush();
        assert!(asked(&mut app).is_empty());
    }
}
