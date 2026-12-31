//! The lobby's Game Settings dialog, where a game's host changes its name,
//! password, most players and whether it lets observers in
//! ([game-settings-dialog](../../../../docs/spec/game-settings-dialog.toml)).
//! It's described here, and drawn by [`modern`] or [`original`].

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use super::{FEWEST, Hosting, LONGEST, MOST, Made, Staged};
use crate::components::{Control, ControlOf};
use crate::confirm::{self, Answer};
use crate::drawn::{self, Drawn, Draws};
use crate::fields::{self, Field, Focused};
use crate::hud::Hud;
use crate::ui::{self, Chosen, layer};
use crate::{Screen, lobby};

mod modern;
mod original;

const OBSERVERS: &str = "lobby.settings.observers";
const PLAYERS: &str = "lobby.settings.most";
const OK: &str = "lobby.settings.ok";
const CANCEL: &str = "lobby.settings.cancel";

/// What the dialog says.
pub(super) struct Words {
    title: String,
    name: String,
    password: String,
    most: String,
    observers: String,
    port: String,
    ok: String,
    cancel: String,
}

impl Words {
    pub(super) fn of(strings: &data::Strings) -> Self {
        let said = ui::said(strings);
        Words {
            title: said(
                "multiplayer_options_dialog_TitleLabel_Label_text",
                "Multiplayer Options",
            ),
            name: said(
                "shared_multiplayer_panel_GameNameLabel_Label_text",
                "Game Name",
            ),
            password: said(
                "shared_multiplayer_panel_PasswordLabel_Label_text",
                "Password",
            ),
            most: said(
                "shared_multiplayer_panel_MaxPlayersLabel_Label_text",
                "Max Players",
            ),
            observers: said(
                "shared_multiplayer_panel_AllowObserversLabel_Label_text",
                "Observers",
            ),
            port: said("shared_multiplayer_panel_HostPortLabel_Label_text", "Port"),
            ok: said("multiplayer_options_dialog_OkButton_Client_View_text", "Ok"),
            cancel: said(
                "multiplayer_options_dialog_CancelButton_Client_View_text",
                "Cancel",
            ),
        }
    }
}

/// The dialog while it's up, with what it has chosen so far.
#[derive(Component)]
struct Settings {
    most: usize,
    observers: bool,
    port: u16,
    /// Whether the list of how many players is open.
    open: bool,
}

/// On a control, what's typed for it, which its words are.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
enum Typed {
    Name,
    Password,
}

/// On the control that opens the list of how many players.
#[derive(Component)]
struct MostOpener;

/// On a control, how many players it picks.
#[derive(Component)]
struct MostPick(usize);

/// On the control that lets observers in or doesn't.
#[derive(Component)]
struct Observers;

/// On what's drawn of the list or opens it, for a press anywhere else to
/// close it.
#[derive(Component, Clone)]
struct InList;

/// The dialog, until it's drawn.
type Undrawn = (With<Settings>, Without<Drawn>);

pub(super) struct SettingsPlugin;

impl Plugin for SettingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            escape_list
                .after(bevy::input::InputSystems)
                .before(confirm::Answers),
        )
        .add_systems(
            Update,
            (
                (
                    tab.before(fields::type_in),
                    typed.after(fields::type_in),
                    close_list,
                    offer_most,
                    tell,
                )
                    .chain(),
                drawn::redraw::<Settings>.run_if(resource_changed::<Hud>),
                (modern::draw, modern::most)
                    .chain()
                    .run_if(resource_exists_and_equals(Hud::Modern)),
                (original::draw, original::most)
                    .chain()
                    .run_if(resource_exists_and_equals(Hud::Original)),
            )
                .chain()
                .in_set(lobby::Draw)
                .run_if(in_state(Screen::Lobby)),
        );
    }
}

/// Opens the game's settings for whoever runs its host, filled from the
/// game as it is now.
pub(crate) fn open(
    _: On<Activate>,
    mut commands: Commands,
    staged: Option<Res<Staged>>,
    hosting: Option<Res<Hosting>>,
    words: Res<super::Words>,
    mut focused: ResMut<Focused>,
) {
    let (Some(staged), Some(hosting)) = (staged, hosting) else {
        return;
    };
    let Some(game) = hosting.lobby.as_ref().filter(|_| staged.hosting()) else {
        return;
    };
    // The lobby can't be typed in while it's up, nor it until a box is
    // pressed.
    focused.0 = None;
    let staging = game.staging();
    let words = &words.settings;
    let root = commands
        .spawn((
            confirm::Question,
            DespawnOnExit(Screen::Lobby),
            ui::scrim(layer::DIALOG),
            Settings {
                most: staging.most,
                observers: staging.observers,
                port: hosting.port,
                open: false,
            },
        ))
        .id();
    let control = |id: &str, words: &str| (Control::new(id, words), ControlOf(root));
    for (id, words, which) in [
        ("lobby.settings.name", staging.name.as_str(), Typed::Name),
        ("lobby.settings.password", game.password(), Typed::Password),
    ] {
        (commands.spawn((control(id, words), which))).observe(take_keyboard);
    }
    let most = control(PLAYERS, &staging.most.to_string());
    (commands.spawn((most, MostOpener))).observe(
        |_: On<Activate>, mut settings: Single<&mut Settings>| settings.open = !settings.open,
    );
    let observers = control(OBSERVERS, &words.observers);
    (commands.spawn((observers, Observers, Chosen(staging.observers)))).observe(
        |_: On<Activate>, mut settings: Single<&mut Settings>| {
            settings.observers = !settings.observers;
        },
    );
    // Not what Enter does, which is nothing.
    (commands.spawn(control(OK, &words.ok))).observe(change);
    let cancels = Answer {
        cancels: true,
        ..default()
    };
    (commands.spawn((control(CANCEL, &words.cancel), cancels))).observe(
        |_: On<Activate>, mut commands: Commands, dialog: Single<Entity, With<Settings>>| {
            commands.entity(*dialog).despawn();
        },
    );
}

/// Gives the keyboard to the box that draws the control pressed.
fn take_keyboard(
    activate: On<Activate>,
    mut commands: Commands,
    fields: Query<(Entity, &Draws), With<Field>>,
) {
    if let Some((entity, _)) = fields.iter().find(|(_, of)| of.0 == activate.entity) {
        commands.trigger(Activate { entity });
    }
}

/// A box to type `words` in.
fn typing(words: &str) -> Field {
    Field::new(words, LONGEST)
}

/// Moves the keyboard from one box to the other on Tab, selecting what's in
/// it ([game-settings-dialog#keys]).
///
/// [game-settings-dialog#keys]: ../../../../docs/spec/game-settings-dialog.toml
fn tab(
    keys: Res<ButtonInput<KeyCode>>,
    controls: Query<(), With<Typed>>,
    mut boxes: Query<(Entity, &mut Field, &Draws)>,
    mut focused: ResMut<Focused>,
) {
    if !keys.just_pressed(KeyCode::Tab) {
        return;
    }
    let mut boxes = boxes.iter_mut().filter(|(.., of)| controls.contains(of.0));
    let (Some(one), Some(two)) = (boxes.next(), boxes.next()) else {
        return;
    };
    let (mut next, from) = match focused.0 {
        Some(at) if at == one.0 => (two, one),
        Some(at) if at == two.0 => (one, two),
        _ => return,
    };
    focused.0 = Some(next.0);
    next.1.selected = true;
    let mut left = from.1;
    left.selected = false;
}

/// Takes what's typed.
fn typed(
    fields: Query<(&Field, &Draws), Changed<Field>>,
    mut controls: Query<&mut Control, With<Typed>>,
) {
    for (field, of) in &fields {
        if let Ok(mut control) = controls.get_mut(of.0)
            && control.words != field.text
        {
            control.words.clone_from(&field.text);
        }
    }
}

/// Describes how many players there can be, while their list's open.
fn offer_most(
    mut commands: Commands,
    settings: Single<(Entity, &Settings), Changed<Settings>>,
    last: Query<Entity, With<MostPick>>,
) {
    for pick in &last {
        commands.entity(pick).despawn();
    }
    let (dialog, settings) = *settings;
    if !settings.open {
        return;
    }
    for most in FEWEST..=MOST {
        let control = Control::new(format!("{PLAYERS}.{most}"), most.to_string());
        let chosen = Chosen(settings.most == most);
        (commands.spawn((control, ControlOf(dialog), chosen, MostPick(most)))).observe(pick_most);
    }
}

fn pick_most(activate: On<Activate>, picks: Query<&MostPick>, mut settings: Single<&mut Settings>) {
    if let Ok(&MostPick(most)) = picks.get(activate.entity) {
        settings.most = most;
        settings.open = false;
    }
}

/// Keeps each control as what's chosen has it.
fn tell(
    settings: Single<&Settings, Changed<Settings>>,
    mut most: Query<&mut Control, With<MostOpener>>,
    mut observers: Query<&mut Chosen, With<Observers>>,
) {
    let words = settings.most.to_string();
    for mut control in &mut most {
        if control.words != words {
            control.words.clone_from(&words);
        }
    }
    for mut chosen in &mut observers {
        chosen.set_if_neq(Chosen(settings.observers));
    }
}

/// Closes the list on the cancel key, which then does nothing else
/// ([interface#dropdown-choosing-closing]).
///
/// [interface#dropdown-choosing-closing]: ../../../../docs/spec/interface.toml
fn escape_list(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    chords: Res<confirm::Keys>,
    mut settings: Single<&mut Settings>,
) {
    if settings.open && confirm::take_cancel(&mut keys, &chords) {
        settings.open = false;
    }
}

/// Closes the list on a press anywhere but on it or on what opens it.
fn close_list(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut settings: Single<&mut Settings>,
    list: Query<&Hovered, With<InList>>,
) {
    let pressed = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if pressed && settings.open && !list.iter().any(|h| h.get()) {
        settings.open = false;
    }
}

/// Asks for the game's settings as the dialog has them, keeping all but
/// the name for the next game created, and takes it down
/// ([multiplayer#game-settings-ok], [multiplayer#game-settings-kept]).
///
/// [multiplayer#game-settings-ok]: ../../../../docs/spec/multiplayer.toml
/// [multiplayer#game-settings-kept]: ../../../../docs/spec/multiplayer.toml
fn change(
    _: On<Activate>,
    mut commands: Commands,
    settings: Single<(Entity, &Settings)>,
    controls: Query<(&Typed, &Control)>,
    staged: Option<ResMut<Staged>>,
    mut made: ResMut<Made>,
) {
    let (dialog, settings) = *settings;
    commands.entity(dialog).despawn();
    let Some(mut staged) = staged else {
        return;
    };
    let said = |which| {
        let typed = controls.iter().find(|(typed, _)| **typed == which);
        typed.map(|(_, c)| c.words.clone()).unwrap_or_default()
    };
    let password = said(Typed::Password);
    for choice in [
        host::Choice::GameName(said(Typed::Name)),
        host::Choice::Password(password.clone()),
        host::Choice::Most(settings.most),
        host::Choice::Observers(settings.observers),
    ] {
        staged.choose(choice);
    }
    made.password = password;
    made.most = settings.most;
    made.observers = settings.observers;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            most: 4,
            observers: true,
            port: super::super::PORT,
            open: false,
        }
    }

    #[test]
    fn the_list_offers_every_number_of_players_while_its_open() {
        let mut app = App::new();
        app.add_systems(Update, offer_most);
        let world = app.world_mut();
        let dialog = world.spawn(settings()).id();
        let offered = |app: &mut App| {
            app.update();
            let world = app.world_mut();
            let mut picks = world.query::<(&MostPick, &Chosen)>();
            let picks = picks.iter(world);
            let mut picks: Vec<_> = picks.map(|(p, c)| (p.0, c.0)).collect();
            picks.sort();
            picks
        };
        let open = |app: &mut App, open| {
            app.world_mut().get_mut::<Settings>(dialog).unwrap().open = open;
        };
        assert_eq!(offered(&mut app), []);
        open(&mut app, true);
        let all: Vec<_> = (FEWEST..=MOST).map(|n| (n, n == 4)).collect();
        assert_eq!(offered(&mut app), all);
        open(&mut app, false);
        assert_eq!(offered(&mut app), []);
    }

    #[test]
    fn tab_moves_between_the_boxes_selecting_what_theyre_moved_to() {
        let mut app = App::new();
        let mut keys = ButtonInput::default();
        keys.press(KeyCode::Tab);
        app.insert_resource(keys)
            .init_resource::<Focused>()
            .add_systems(Update, tab);
        let world = app.world_mut();
        let mut typed = |which| {
            let control = world.spawn(which).id();
            world.spawn((typing("a"), Draws(control))).id()
        };
        let [name, password] = [Typed::Name, Typed::Password].map(&mut typed);
        let other = world.spawn(typing("chat")).id();
        let mut tabbed = |from| {
            app.world_mut().resource_mut::<Focused>().0 = from;
            app.update();
            let world = app.world();
            let lit = |b| world.get::<Field>(b).unwrap().selected;
            (world.resource::<Focused>().0, lit(name), lit(password))
        };
        assert_eq!(tabbed(None), (None, false, false));
        assert_eq!(tabbed(Some(other)), (Some(other), false, false));
        assert_eq!(tabbed(Some(name)), (Some(password), false, true));
        assert_eq!(tabbed(Some(password)), (Some(name), true, false));
    }

    #[test]
    fn whats_typed_is_what_its_control_says() {
        let mut app = App::new();
        app.add_systems(Update, typed);
        let world = app.world_mut();
        let control = Control::new("lobby.settings.name", "Mine");
        let control = world.spawn((control, Typed::Name)).id();
        world.spawn((typing("Ours"), Draws(control)));
        app.update();
        assert_eq!(app.world().get::<Control>(control).unwrap().words, "Ours");
    }
}
