//! The lobby as the original interface draws it, from its layout, fitted to
//! the window at the layouts' 4:3 shape. `docs/spec/multiplayer.toml` says
//! how, under "The slot action panel", "The map summary and side buttons"
//! and "Lobby chat".

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::{OverrideClip, Pressed, ScrollPosition};
use bevy::ui_widgets::Activate;
use data::Id;
use data::widgets::{Rect, ViewElement, Widget};
use map::Brief;

use super::listed::{Act, Heading, List, Listed, Pick, Row, Slot, TeamHeader};
use super::{Button, Lobby, Open, Undrawn, drop_slot};
use crate::Data;
use crate::background::Background;
use crate::components::Control;
use crate::connection::Look;
use crate::drawn::{self, Drawn, Picture};
use crate::fields::Field;
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Laid};
use crate::hud::original::list_box::ListBox;
use crate::hud::original::widgets::{self, Opened};
use crate::lan::Staged;
use crate::staging::{self, ChatBox, Log, Others, SendButton, Standing, Talk};
use crate::ui::{self, Chosen, Click, Hint, LastClick, Shown, called};

const FILE: &str = "UI/Menus/staging.tgi";
const MENU: &str = "StagingMenu";
/// The rows of the list of sides: a team's header, a side, and someone
/// watching.
const HEADER: &str = "TeamSlot";
const SIDE: &str = "PlayerSlot";
const WATCHER: &str = "ObserverSlot";

/// The buttons down the right, by what they do; one of nothing this project
/// has is greyed.
const BUTTONS: [(&str, Option<Button>); 11] = [
    ("DetailsButton", None),
    ("ScoreButton", Some(Button::Score)),
    ("GameOptionsButton", Some(Button::Settings)),
    ("OptionsButton", Some(Button::Options)),
    ("RMCButton", Some(Button::Random)),
    ("MapButton", Some(Button::Scenario)),
    ("SaveButton", Some(Button::Saved)),
    ("FilmButton", None),
    ("LaunchButton", Some(Button::Launch)),
    ("AbortLaunchButton", Some(Button::Abort)),
    ("ReadyToggle", Some(Button::Ready)),
];
const EXIT: (&str, Option<Button>) = ("ExitButton", Some(Button::Exit));

/// Which row of the list of sides is selected: always one, by its place in
/// the list ([multiplayer#lobby-row-selection]).
///
/// [multiplayer#lobby-row-selection]: ../../../../docs/spec/multiplayer.toml
#[derive(Resource, Default)]
pub(super) struct Selected(usize);

impl Selected {
    fn select(selected: &mut ResMut<Selected>, row: usize) {
        if selected.0 != row {
            selected.0 = row;
        }
    }
}

/// The last row clicked, for a second click on it to be a double-click.
#[derive(Resource, Default)]
pub(super) struct Clicked(LastClick<usize>);

/// The screen as drawn: its layout, and where what changes goes.
#[derive(Component)]
pub(super) struct Places {
    menu: Arc<Widget>,
    stage: Entity,
    teams: Entity,
    info: Entity,
    rows: Entity,
    map: Entity,
    log: Entity,
    people: Entity,
}

/// A row of the list of sides, by its place in it.
#[derive(Component)]
pub(super) struct Listing(usize);

/// A row's bars, the last whose states hold being the one drawn
/// ([multiplayer#lobby-row-bars]).
///
/// [multiplayer#lobby-row-bars]: ../../../../docs/spec/multiplayer.toml
#[derive(Component)]
pub(super) struct Bars(Vec<(ViewElement, Entity)>);

/// The buttons for the row selected.
#[derive(Component)]
pub(super) struct ActionPanel;

/// Drawn only while its control's there.
#[derive(Component)]
pub(super) struct Follows(Entity);

/// What's pressed of an open list, and what opens one.
#[derive(Component, Clone)]
pub(super) struct InList;

/// An open list, by its id in what's listed.
#[derive(Component)]
pub(super) struct OpenList(String);

/// How far the open list is scrolled, for it to stay so as it's drawn
/// again.
#[derive(SystemParam)]
pub(super) struct Kept<'w, 's> {
    open: Query<'w, 's, &'static OpenList>,
    rows: Query<'w, 's, (&'static ChildOf, &'static laid::Rows)>,
}

impl Kept<'_, '_> {
    /// Its id, and the first row it shows.
    fn first(&self) -> Option<(String, usize)> {
        self.rows.iter().find_map(|(of, rows)| {
            let OpenList(id) = self.open.get(of.parent()).ok()?;
            Some((id.clone(), rows.first()))
        })
    }
}

/// Starts on the first row.
pub(super) fn enter(mut selected: ResMut<Selected>, mut clicked: ResMut<Clicked>) {
    *selected = Selected::default();
    *clicked = Clicked::default();
}

/// Whether the game's lobby is over the menus' background
/// ([campaigns#menu-background-screens]).
///
/// [campaigns#menu-background-screens]: ../../../../docs/spec/campaigns.toml
pub(crate) fn has_background(game: &data::GameData) -> bool {
    let menu = game.screen_widget(FILE, MENU);
    menu.is_some_and(|m| m.fields.flag("show_menu_background") == Some(true))
}

/// Whether the screen's to be drawn, over that background.
pub(super) fn wants_background(undrawn: Query<(), Undrawn>, data: Option<Res<Data>>) -> bool {
    !undrawn.is_empty() && data.is_some_and(|d| has_background(&d.0))
}

/// Closes the open list on a click that neither starts on it nor on what
/// opens one, once it's let go, for what's clicked to have it first.
pub(super) fn close_list(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    lists: Query<&Hovered, With<InList>>,
    mut lobby: ResMut<Lobby>,
    mut off: Local<bool>,
) {
    let Some(mouse) = mouse else {
        return;
    };
    if mouse.just_pressed(MouseButton::Left) {
        *off = !lists.is_empty() && !lists.iter().any(|h| h.get());
    }
    if mouse.just_released(MouseButton::Left)
        && std::mem::take(&mut *off)
        && lobby.open != Open::Nothing
    {
        lobby.open = Open::Nothing;
    }
}

/// The widget called `name` among those `widget`, placed `within`, holds,
/// and what it's placed within in turn; none if it isn't shown.
fn place<'w>(widget: &'w Widget, within: Rect, name: &str) -> Option<(&'w Widget, Rect)> {
    let at = widget.bounds(within);
    let shown = || widget.children.iter().filter(|c| c.visible);
    shown()
        .find(|c| c.name == name)
        .map(|c| (c, at))
        .or_else(|| shown().find_map(|c| place(c, at, name)))
}

/// Somewhere over all of `parent` for what changes to be drawn in.
fn layer(commands: &mut Commands, parent: Entity) -> Entity {
    let over = Laid::over(Rect::SCREEN, Vec2::ZERO);
    (commands.spawn((over, Node::default(), Pickable::IGNORE, ChildOf(parent)))).id()
}

/// What `widget` tells of itself.
fn tooltip(widget: &Widget, kit: &Kit) -> Option<String> {
    widget
        .tooltip(kit.strings)
        .1
        .filter(|said| !said.is_empty())
}

/// Draws a decal: its view, or the picture that's its own.
fn decal(
    commands: &mut Commands,
    parent: Entity,
    (widget, within): (&Widget, Rect),
    kit: &mut Kit,
) {
    laid::view(commands, parent, widget, within, kit);
    let at = widget.bounds(within);
    for part in &widget.parts {
        laid::elements(commands, parent, part, at, kit);
    }
}

/// Draws a label's view, and it saying `words` on one line.
fn says(
    commands: &mut Commands,
    parent: Entity,
    (label, within): (&Widget, Rect),
    words: &str,
    kit: &mut Kit,
) {
    laid::view(commands, parent, label, within, kit);
    if let Some(part) = label.label_part() {
        let at = part.bounds.place(label.bounds(within));
        laid::one_line(commands, parent, at, part, words, kit);
    }
}

/// Draws the screen but for what [`Places`] has places for.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    screen: Query<Entity, Undrawn>,
    buttons: Query<(Entity, &Button)>,
    talks: Query<(Entity, &Talk)>,
    send: Query<Entity, With<SendButton>>,
    staged: Option<Res<Staged>>,
    background: Res<Background>,
    mut drawing: Drawing,
) {
    let Ok(screen) = screen.single() else {
        return;
    };
    commands.entity(screen).insert(Drawn);
    let commands = &mut commands;
    let window = (Picture, laid::window(Color::BLACK), ChildOf(screen));
    let window = commands.spawn(window).id();
    let stage = laid::stage(commands, window);
    let control = |which: Button| {
        let mut found = buttons.iter().filter(|(_, b)| **b == which);
        found.next().map(|(entity, _)| entity)
    };
    drawing.draw(|kit| {
        let Some(menu) = kit.game().screen_widget(FILE, MENU) else {
            warn!("{FILE}: has no {MENU}");
            return;
        };
        if menu.fields.flag("show_menu_background") == Some(true)
            && let Some(background) = &background.0
        {
            commands.spawn(laid::pictured(stage, Rect::SCREEN, background.clone()));
        }
        laid::view(commands, stage, &menu, Rect::SCREEN, kit);
        let find = |name: &str| place(&menu, Rect::SCREEN, name);
        let view = |commands: &mut Commands, name: &str, kit: &mut Kit| {
            if let Some(placed) = find(name) {
                decal(commands, stage, placed, kit);
            }
        };
        view(commands, "InfoPanel", kit);
        if kit.game().lobby_teams_label()
            && let Some(label) = find("TeamFormatLabel")
        {
            let words = label.0.label_part().and_then(|p| p.text.as_deref());
            let words = kit.strings.localized(words.unwrap_or_default());
            says(commands, stage, label, &words, kit);
        }
        let info = layer(commands, stage);
        // Pressed for the game's settings, over what it's drawn as.
        if let (Some(bar), Some(control)) = (find("GameSettingsButton"), control(Button::Bar)) {
            let mut bar = laid::button(commands, stage, bar, "", false, kit);
            drawn::draws(&mut bar, control);
        }
        let teams = layer(commands, stage);
        view(commands, "ActionPanel", kit);
        for (name, which) in BUTTONS.into_iter().chain([EXIT]) {
            let Some(placed) = find(name) else {
                continue;
            };
            let there = which.and_then(control);
            // Alone, nobody's to be ready, and nothing counts down.
            if there.is_none() && matches!(which, Some(Button::Abort | Button::Ready)) {
                continue;
            }
            let id = format!("lobby.{}", ui::slug(name));
            let mut button = laid::button(commands, stage, placed, &id, there.is_none(), kit);
            if which == Some(Button::Ready) {
                button.insert(Click::TOGGLE);
            }
            if let Some(said) = tooltip(placed.0, kit) {
                button.insert(Hint(said));
            }
            if let Some(control) = there {
                button.insert(Follows(control));
                drawn::draws(&mut button, control);
            }
        }
        view(commands, "MapPreviewPanel", kit);
        view(commands, "MapPreviewPanelSeparation", kit);
        let map = find("MapPreviewPanel").map(|(panel, within)| {
            laid::scrolling(commands, stage, panel, panel.bounds(within), kit.pictures)
        });
        view(commands, "WorldParamsPanel", kit);
        view(commands, "ActionPanelSeparation", kit);
        let rows = find("WorldParamsPanel").map(|(panel, within)| {
            laid::scrolling(commands, stage, panel, panel.bounds(within), kit.pictures)
        });
        view(commands, "StagingChatPanel", kit);
        view(commands, "MessageLogPanel", kit);
        let log = find("MessageLogPanel").map(|(panel, within)| {
            laid::scrolling(commands, stage, panel, panel.bounds(within), kit.pictures)
        });
        // Its lines stand on the bottom of its box.
        if let Some(log) = log {
            (commands.entity(log).entry::<Node>()).and_modify(|mut node| {
                node.min_height = percent(100);
                node.justify_content = JustifyContent::End;
            });
        }
        view(commands, "MessageLogSeparation", kit);
        if let Some(placed) = find("MessageEditbox") {
            let field = Field::new("", staging::SAID_LONGEST);
            widgets::edit_box(commands, stage, placed, field, kit)
                .insert((ChatBox, called("lobby.chat")))
                .observe(staging::send_entered);
        }
        if let (Some(placed), Ok(control)) = (find("SendButton"), send.single()) {
            let mut button = laid::button(commands, stage, placed, "", false, kit);
            drawn::draws(&mut button, control);
        }
        // Alone, there's nobody to list.
        if staged.is_some() {
            view(commands, "PlayersListboxPanel", kit);
        }
        let people = layer(commands, stage);
        if staged.is_some() {
            view(commands, "PlayersListboxSeparation", kit);
            view(commands, "FilterPanel", kit);
            for (control, to) in &talks {
                let name = match to {
                    Talk::All => "AllToggle",
                    Talk::Whisper => "WhisperToggle",
                    Talk::Team => "TeamToggle",
                };
                let Some(placed) = find(name) else {
                    continue;
                };
                let mut toggle = laid::button(commands, stage, placed, "", false, kit);
                toggle.insert(Click::TOGGLE);
                if let Some(said) = tooltip(placed.0, kit) {
                    toggle.insert(Hint(said));
                }
                drawn::draws(&mut toggle, control);
            }
        }
        let mut or_nowhere = |place: Option<Entity>| match place {
            Some(place) => place,
            None => layer(commands, stage),
        };
        let (rows, map, log) = (or_nowhere(rows), or_nowhere(map), or_nowhere(log));
        commands.spawn((
            Places {
                stage,
                teams,
                info,
                rows,
                map,
                log,
                people,
                menu: Arc::new(menu),
            },
            ChildOf(stage),
        ));
    });
}

/// Draws the list of team setups.
pub(super) fn teams(
    mut commands: Commands,
    listed: Res<Listed>,
    places: Query<Ref<Places>>,
    kept: Kept,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if !listed.is_changed() && !places.is_added() {
        return;
    }
    let kept = kept.first();
    commands.entity(places.teams).despawn_children();
    let placed = place(&places.menu, Rect::SCREEN, "TeamFormatDropdown");
    if let (Some(placed), Some(teams)) = (placed, &listed.teams) {
        drawing.draw(|kit| {
            let teams = (&teams.shown, teams.list.as_ref(), &kept);
            choose(&mut commands, places.teams, placed, teams, kit)
        });
    }
}

/// Draws what's `shown` as a dropdown's choice, with its `list` while that's
/// open, scrolled as it was `kept`. One that isn't the viewer's to choose
/// looks the same but does nothing. Gives what opens it.
fn choose(
    commands: &mut Commands,
    parent: Entity,
    (dropdown, within): (&Widget, Rect),
    (shown, list, kept): (&Shown, Option<&List>, &Option<(String, usize)>),
    kit: &mut Kit,
) -> Option<Entity> {
    let at = dropdown.bounds(within);
    let (opener, words) = widgets::dropdown(commands, parent, (dropdown, at), kit);
    if let Some([line, text]) = words {
        let said = shown.words.clone();
        (commands.entity(text).entry::<Text>()).and_modify(move |mut text| text.0 = said);
        if let Some(icon) = &shown.icon {
            widgets::glyph(commands, line, icon.clone(), Color::WHITE, kit);
        }
    }
    let Some(list) = list else {
        commands
            .entity(opener)
            .remove::<(bevy::ui_widgets::Button, Click, Opened, Hovered)>()
            .insert(Pickable::IGNORE);
        return None;
    };
    let mut button = commands.entity(opener);
    button.insert((InList, Opened(list.choices.is_some())));
    if let Some(said) = tooltip(dropdown, kit) {
        button.insert(Hint(said));
    }
    drawn::draws(&mut button, list.opener);
    if let Some(choices) = &list.choices {
        // Kept out of what it's drawn in, which would scroll to show it all.
        let none = Laid::over(Rect::sized(0.0, 0.0), Vec2::ZERO);
        let apart = Node {
            overflow: Overflow::clip(),
            ..default()
        };
        let apart = (none, apart, Pickable::IGNORE, ChildOf(parent));
        let apart = commands.spawn(apart).id();
        let choices: Vec<_> = (choices.iter())
            .map(|offer| (offer.control, offer.shown.clone()))
            .collect();
        let first = kept.as_ref().filter(|(id, _)| *id == list.id);
        let choices = (&*choices, first.map_or(0, |(_, first)| *first));
        let frame = widgets::list(commands, apart, (dropdown, at), choices, InList, kit);
        if let Some(frame) = frame {
            // Its scroll bar is over what's under its rows, so the whole of it
            // tells whether the pointer's on it.
            let whole = (InList, Hovered::default());
            (commands.entity(frame)).insert((OverrideClip, OpenList(list.id.clone()), whole));
        }
    }
    Some(opener)
}

/// What drawing a row needs besides its layout.
struct Drawer<'a> {
    gem: &'a ui::Gem,
    look: &'a Look,
    words: &'a staging::Words,
    /// Whether nations are shown by their flags.
    flags: bool,
    kept: Option<(String, usize)>,
}

/// Lists the sides afresh, under their teams' headers, and those watching.
pub(super) fn rows(
    mut commands: Commands,
    listed: Res<Listed>,
    places: Query<Ref<Places>>,
    mut selected: ResMut<Selected>,
    kept: Kept,
    (gem, look, words): (Res<ui::Gem>, Res<Look>, Res<staging::Words>),
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if !listed.is_changed() && !places.is_added() {
        return;
    }
    let kept = kept.first();
    let commands = &mut commands;
    commands.entity(places.rows).despawn_children();
    let last = listed.rows.len().saturating_sub(1);
    if selected.0 > last {
        selected.0 = last;
    }
    let Some((items, within)) = place(&places.menu, Rect::SCREEN, "Slots")
        .and_then(|(slots, within)| Some((slots.child("ItemPanel")?, slots.bounds(within))))
    else {
        return;
    };
    let at = items.bounds(within);
    drawing.draw(|kit| {
        let drawer = Drawer {
            gem: &gem,
            look: &look,
            words: &words,
            flags: kit.game().lobby_flags(),
            kept,
        };
        if let Some(why) = &listed.missing
            && let Some(part) = (items.child(HEADER))
                .and_then(|h| h.child("TeamName"))
                .and_then(Widget::label_part)
        {
            let laid = Laid {
                width: Some(at.width()),
                ..default()
            };
            laid::label(commands, places.rows, laid, part, why.clone(), kit);
        }
        for (i, row) in listed.rows.iter().enumerate() {
            let name = match row {
                Row::Team(_) => HEADER,
                Row::Slot(slot) if slot.side.is_some() => SIDE,
                Row::Slot(_) => WATCHER,
            };
            let Some(widget) = items.child(name) else {
                continue;
            };
            let row_at = widget.bounds(at);
            let chosen = Chosen(i == selected.0);
            let drawn = bar(commands, places.rows, (widget, row_at), at.left, kit);
            commands.entity(drawn).insert((Listing(i), chosen));
            let own = row_at.own();
            match row {
                Row::Team(team) => header(commands, drawn, (widget, own), team, kit),
                Row::Slot(slot) => {
                    let openers = side(commands, drawn, (widget, own), slot, &drawer, kit);
                    for opener in openers {
                        commands.entity(opener).observe(
                            move |_: On<Activate>, mut selected: ResMut<Selected>| {
                                Selected::select(&mut selected, i);
                            },
                        );
                    }
                }
            }
        }
    });
}

/// A row of the list, over `at` in the list that starts at `left`, with
/// its bars drawn.
fn bar(
    commands: &mut Commands,
    list: Entity,
    (widget, at): (&Widget, Rect),
    left: f32,
    kit: &mut Kit,
) -> Entity {
    let row = commands
        .spawn((
            Laid {
                width: Some(at.width()),
                height: Some(at.height()),
                margin: Vec2::new(at.left - left, 0.0),
                ..default()
            },
            // Stacked by the list, each its own height.
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            bevy::ui_widgets::Button,
            Hovered::default(),
            ui::Blocks,
            ChildOf(list),
        ))
        .observe(|on: On<Activate>, commands: Commands| click(on.entity, commands))
        .observe(|on: On<PointerClick>, commands: Commands| {
            if on.button == PointerButton::Secondary {
                click(on.entity, commands);
            }
        })
        .id();
    if let Some(click) = laid::pressed(widget, Click::PUSH) {
        commands.entity(row).insert(click);
    }
    let own = at.own();
    let mut bars = Vec::new();
    for element in widget.view.iter().flat_map(|v| &v.children) {
        let placed = element.bounds.place(own);
        let Some((image, placed)) = laid::picture(element, placed, kit.pictures) else {
            continue;
        };
        let picture = (laid::pictured(row, placed, image), Visibility::Hidden);
        bars.push((element.clone(), commands.spawn(picture).id()));
    }
    commands.entity(row).insert(Bars(bars));
    row
}

/// Selects a row clicked, and on a double-click does its move.
fn click(row: Entity, mut commands: Commands) {
    commands.run_system_cached_with(clicked, row);
}

#[allow(clippy::too_many_arguments)]
fn clicked(
    In(row): In<Entity>,
    mut commands: Commands,
    time: Res<Time<Real>>,
    rows: Query<&Listing>,
    listed: Res<Listed>,
    mut selected: ResMut<Selected>,
    mut last: ResMut<Clicked>,
    staged: Option<ResMut<Staged>>,
) {
    let Ok(&Listing(i)) = rows.get(row) else {
        return;
    };
    Selected::select(&mut selected, i);
    if !last.0.again(i, time.elapsed()) {
        return;
    }
    match listed.rows.get(i).map(moved) {
        Some(Move::Use(entity)) => commands.trigger(Activate { entity }),
        Some(Move::Ask(side)) => {
            if let Some(mut staged) = staged {
                staged.choose(host::Choice::Side(Some(side)));
            }
        }
        Some(Move::None) | None => {}
    }
}

/// What double-clicking a row does.
#[derive(Debug, PartialEq)]
enum Move {
    None,
    /// Uses this control.
    Use(Entity),
    /// Asks the host for this side, which it refuses
    /// ([multiplayer#lobby-double-click]).
    ///
    /// [multiplayer#lobby-double-click]: ../../../../docs/spec/multiplayer.toml
    Ask(u32),
}

fn moved(row: &Row) -> Move {
    match row {
        Row::Team(team) if team.joinable => Move::Use(team.join),
        Row::Team(_) => Move::None,
        Row::Slot(slot) => {
            let mut moves = slot.actions.iter();
            let to = moves.find(|(act, _)| matches!(act, Act::MoveHere | Act::SwapWithComputer));
            match (to, &slot.side) {
                (Some(&(_, control)), _) => Move::Use(control),
                (None, Some(side)) if !slot.own => Move::Ask(side.row.id),
                _ => Move::None,
            }
        }
    }
}

/// Shows each row's bar for how it stands.
pub(super) fn bars(
    rows: Query<(&Bars, &Hovered, Has<Pressed>, &Chosen)>,
    mut shown: Query<&mut Visibility>,
) {
    for (bars, hovered, pressed, chosen) in &rows {
        let on = bar_of(&bars.0, hovered.get(), pressed, chosen.0);
        for (i, &(_, picture)) in bars.0.iter().enumerate() {
            if let Ok(mut shown) = shown.get_mut(picture) {
                shown.set_if_neq(ui::visible(on == Some(i)));
            }
        }
    }
}

/// Which of `bars` a row in those states has: the last that's for them all.
fn bar_of<T>(
    bars: &[(ViewElement, T)],
    hovered: bool,
    pressed: bool,
    chosen: bool,
) -> Option<usize> {
    let either = |on: bool, yes, no| if on { yes } else { no };
    let holding = [
        "ENABLED",
        either(hovered, "FOCUSED", "UNFOCUSED"),
        either(pressed, "PRESSED", "UNPRESSED"),
        either(chosen, "SELECTED", "UNSELECTED"),
    ];
    bars.iter().rposition(|(bar, _)| bar.shown(&holding))
}

/// Draws a team's name on its header's row.
fn header(
    commands: &mut Commands,
    row: Entity,
    (widget, own): (&Widget, Rect),
    team: &TeamHeader,
    kit: &mut Kit,
) {
    let said = ui::said(kit.strings);
    let heading = match team.kind {
        Heading::Team => team.heading.clone(),
        Heading::NoTeam => said("team_management_no_Team_label", "Independent"),
        Heading::Observers => {
            let key = "staging_WorldParamsPanel_kingdom_option_observer_text";
            said(key, "Observer")
        }
    };
    if let Some(name) = widget.child("TeamName") {
        says(commands, row, (name, own), &heading, kit);
    }
    if let Some((id, team)) = &team.team {
        (commands.entity(row))
            .insert((team.clone(), called(id.clone())))
            .observe(drop_slot);
    } else {
        commands.entity(row).insert(called("lobby.team.observers"));
    }
}

/// Draws who's in a slot, what they play and how they stand on its row.
/// Gives what opens each of its lists.
fn side(
    commands: &mut Commands,
    row: Entity,
    (widget, own): (&Widget, Rect),
    slot: &Slot,
    drawer: &Drawer,
    kit: &mut Kit,
) -> Vec<Entity> {
    let part = |name: &str| (widget.child(name).filter(|w| w.visible)).map(|w| (w, own));
    let mut openers = Vec::new();
    if let Some(side) = &slot.side {
        (commands.entity(row))
            .insert((side.row.clone(), called(side.called.clone())))
            .observe(drop_slot);
        if let (Some(placed), Some(gem)) = (part("KingdomColorIcon"), &drawer.gem.0) {
            let colour = Color::srgb_from_array(side.rgb);
            glyph(commands, row, placed, (gem.clone(), colour), kit);
        }
    }
    let mut pick = |commands: &mut Commands,
                    [dropdown, label]: [&str; 2],
                    (shown, of): (&Shown, &Pick),
                    kit: &mut Kit| {
        if !of.settled {
            if let Some(placed) = part(dropdown) {
                openers.extend(choose(
                    commands,
                    row,
                    placed,
                    (shown, of.list.as_ref(), &drawer.kept),
                    kit,
                ));
            }
        } else if let Some(placed) = part(label) {
            says(commands, row, placed, &shown.words, kit);
        }
    };
    if slot.who.list.is_some() {
        pick(
            commands,
            ["AddAI", "Name"],
            (&slot.who.shown, &slot.who),
            kit,
        );
    } else if let Some(name) = part("Name") {
        says(commands, row, name, &slot.who.shown.words, kit);
    }
    if let Some([nation, faction]) = &slot.plays {
        let flag = nation.shown.icon.as_ref().filter(|_| drawer.flags);
        // By name where it isn't by its flag, which is told of by it.
        let name = nation.shown.hint.as_ref().filter(|_| flag.is_none());
        let shown = Shown::from(name.cloned().unwrap_or_default());
        pick(commands, ["Nation", "NationLabel"], (&shown, nation), kit);
        // Over the dropdown's choice, clicks going through it.
        if let (Some((decal, own)), Some(flag)) = (part("NationFlagDecalIcon"), flag) {
            let at = decal.bounds(own);
            let at = decal.parts.first().map_or(at, |p| p.bounds.place(at));
            commands.spawn(laid::pictured(row, at, flag.clone()));
        }
        pick(
            commands,
            ["Faction", "FactionLabel"],
            (&faction.shown, faction),
            kit,
        );
    }
    if let Some(handicap) = &slot.handicap {
        pick(commands, ["Handicap"; 2], (&handicap.shown, handicap), kit);
    }
    marks(commands, row, (widget, own), slot, drawer, kit);
    openers
}

/// Draws one of the font's pictures as `label` would its words.
fn glyph(
    commands: &mut Commands,
    parent: Entity,
    (label, within): (&Widget, Rect),
    (image, colour): (Handle<Image>, Color),
    kit: &mut Kit,
) {
    let at = label.bounds(within);
    let at = label.label_part().map_or(at, |p| p.bounds.place(at));
    let holder = (
        Laid::over(at, Vec2::ZERO),
        Node::default(),
        Pickable::IGNORE,
        ChildOf(parent),
    );
    let holder = commands.spawn(holder).id();
    widgets::glyph(commands, holder, image, colour, kit);
}

/// Draws how whoever's in a slot stands: running the game or ready, how
/// much of the map they have, how fast their link is, and an offer to trade
/// sides ([multiplayer#person-slot]).
///
/// [multiplayer#person-slot]: ../../../../docs/spec/multiplayer.toml
fn marks(
    commands: &mut Commands,
    row: Entity,
    (widget, own): (&Widget, Rect),
    slot: &Slot,
    drawer: &Drawer,
    kit: &mut Kit,
) {
    // Something told of where it's drawn.
    let mark = |commands: &mut Commands, name: &str, said: Option<String>, kit: &Kit| {
        let part = widget.child(name).filter(|w| w.visible)?;
        let at = part.bounds(own);
        let mut node = commands.spawn((Laid::over(at, Vec2::ZERO), Node::default(), ChildOf(row)));
        if let Some(said) = said.or_else(|| tooltip(part, kit)) {
            node.insert(Hint(said));
        }
        Some((node.id(), part, at))
    };
    let drawn = |commands: &mut Commands, name: &str, kit: &mut Kit| {
        if let Some((node, part, at)) = mark(commands, name, None, kit) {
            // Its bounds are its node's, whatever its view says of its own.
            let elements = part
                .view
                .iter()
                .flat_map(|v| &v.children)
                .chain(&part.parts);
            for element in elements {
                laid::elements(commands, node, element, at.own(), kit);
            }
        }
    };
    if slot.offered {
        drawn(commands, "SwapRequest", kit);
    }
    let receiving = (slot.guest.as_ref()).and_then(|g| g.receiving.filter(|_| !g.host));
    if let Some(percent) = receiving {
        if let Some((node, part, at)) = mark(commands, "Progress", None, kit)
            && let Some(label) = part.label_part()
        {
            let at = label.bounds.place(at.own());
            let words = drawer.words.receiving(percent);
            laid::one_line(commands, node, at, label, &words, kit);
        }
    } else if slot.side.is_some() && slot.runs {
        drawn(commands, "HostIcon", kit);
    } else if slot.side.is_some()
        && let Some(guest) = &slot.guest
        && let Some((node, part, at)) = mark(commands, "Ready", None, kit)
    {
        let state = if guest.ready {
            "SELECTED"
        } else {
            "UNSELECTED"
        };
        for element in part.view.iter().flat_map(|v| &v.children) {
            if element.shown(&["ENABLED", "UNFOCUSED", "UNPRESSED", state])
                && let Some((image, at)) =
                    laid::picture(element, element.bounds.place(at.own()), kit.pictures)
            {
                commands.spawn(laid::pictured(node, at, image));
            }
        }
    }
    if let Some(guest) = &slot.guest {
        // The host's own measure, so its own slot is always quick.
        let ping = guest.ping.unwrap_or(0);
        let said = ui::said(kit.strings)("ui_tooltip_item_title_ping|d", "Ping: %d");
        let said = crate::messages::filled(&said, &[&ping.to_string()]);
        if let Some(image) = drawer.look.ping_glyph(ping)
            && let Some((node, ..)) = mark(commands, "Ping", Some(said), kit)
        {
            widgets::glyph(commands, node, image, Color::WHITE, kit);
        }
    }
}

/// What a layout calls the button for `act`.
fn button_of(act: Act) -> &'static str {
    match act {
        Act::Rename => "ChangeName",
        Act::Kick => "Kick",
        Act::Whisper => "Whisper",
        Act::AcceptSwap => "AcceptSwap",
        Act::RejectSwap => "RejectSwap",
        Act::CancelSwap => "CancelSwap",
        Act::OfferSwap => "OfferSwap",
        Act::Observe => "Observer",
        Act::MoveHere => "MoveHere",
        Act::SwapWithComputer => "SwapWithAI",
    }
}

/// Draws the buttons for the row selected, on it or where the layout has
/// them ([multiplayer#action-panel-place]).
///
/// [multiplayer#action-panel-place]: ../../../../docs/spec/multiplayer.toml
#[allow(clippy::too_many_arguments)]
pub(super) fn actions(
    mut commands: Commands,
    listed: Res<Listed>,
    selected: Res<Selected>,
    places: Query<Ref<Places>>,
    mut rows: Query<(Entity, &Listing, &mut Chosen)>,
    mut controls: Query<&mut Visibility, With<Control>>,
    drawn: Query<Entity, With<ActionPanel>>,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if !listed.is_changed() && !selected.is_changed() && !places.is_added() {
        return;
    }
    let commands = &mut commands;
    for panel in &drawn {
        commands.entity(panel).try_despawn();
    }
    let mut on = None;
    for (entity, listing, mut chosen) in &mut rows {
        let here = listing.0 == selected.0;
        chosen.set_if_neq(Chosen(here));
        if here {
            on = Some(entity);
        }
    }
    // Those for the other rows aren't there until they're selected.
    for (i, row) in listed.rows.iter().enumerate() {
        let of = match row {
            Row::Team(team) => vec![team.join],
            Row::Slot(slot) => slot.actions.iter().map(|&(_, control)| control).collect(),
        };
        for control in of {
            if let Ok(mut there) = controls.get_mut(control) {
                there.set_if_neq(ui::visible(i == selected.0));
            }
        }
    }
    let (Some(row), Some(on)) = (listed.rows.get(selected.0), on) else {
        return;
    };
    let (panel, row_name) = match row {
        Row::Team(_) => ("TeamActionPanel", HEADER),
        Row::Slot(slot) if slot.side.is_some() => ("KingdomActionPanel", SIDE),
        Row::Slot(_) => ("KingdomActionPanel", WATCHER),
    };
    let Some((panel, within)) = place(&places.menu, Rect::SCREEN, panel) else {
        return;
    };
    let at = panel.bounds(within);
    drawing.draw(|kit| {
        let (parent, corner) = match kit.game().lobby_buttons_on_rows() {
            true => {
                let row = place(&places.menu, Rect::SCREEN, row_name);
                let left = row.map_or(at.left, |(row, within)| row.bounds(within).left);
                (on, Vec2::new(left, at.top))
            }
            false => (places.stage, Vec2::ZERO),
        };
        let holder = (
            ActionPanel,
            Laid::over(at, corner),
            Node::default(),
            Pickable::IGNORE,
            ChildOf(parent),
        );
        let holder = commands.spawn(holder).id();
        let own = at.own();
        for element in panel.view.iter().flat_map(|v| &v.children) {
            laid::elements(commands, holder, element, own, kit);
        }
        let mut button = |name: &str, control: Entity, usable: bool, hint: Option<&str>| {
            let Some(widget) = panel.child(name).filter(|w| w.visible) else {
                return;
            };
            let said = tooltip(widget, kit).or_else(|| hint.map(str::to_string));
            let mut button = laid::button(commands, holder, (widget, own), "", !usable, kit);
            if let Some(said) = said {
                button.insert(Hint(said));
            }
            drawn::draws(&mut button, control);
        };
        match row {
            Row::Team(team) => {
                let hint = Some("Switch to this team");
                button("ChangeTeamButton", team.join, team.joinable, hint);
            }
            Row::Slot(slot) => {
                for &(act, control) in &slot.actions {
                    button(button_of(act), control, true, act.hint());
                }
            }
        }
    });
}

/// The lines over the map's sides, which sum up what's chosen
/// ([multiplayer#lobby-map-summary]): what it's called, its `size`, what a
/// random one recommends, and the world `rules` set otherwise than usual.
///
/// [multiplayer#lobby-map-summary]: ../../../../docs/spec/multiplayer.toml
fn summary(
    name: String,
    size: Option<String>,
    recommended: Option<String>,
    random: bool,
    rules: Vec<String>,
    comma: &str,
) -> Vec<String> {
    let mut lines = vec![name];
    let more = size.into_iter().chain(recommended);
    lines.extend(more.map(|line| match random {
        true => line + comma,
        false => line,
    }));
    let last = rules.len().saturating_sub(1);
    lines.extend(
        (rules.into_iter().enumerate()).map(|(i, rule)| match i < last {
            true => rule + comma,
            false => rule,
        }),
    );
    lines
}

/// The sides the map summary names: those the team setup keeps that a
/// person may play, or all of a save's.
fn summed<'b>(brief: &'b Brief, lobby: &Lobby) -> Vec<&'b map::Player> {
    let kept: BTreeSet<u32> = (lobby.teams().into_iter()).flat_map(|(_, t)| t).collect();
    let all = lobby.saved().is_some();
    (brief.sides())
        .filter(|p| p.playable && (all || kept.contains(&p.id)))
        .collect()
}

/// Sums up what's chosen, over the sides that may be played.
pub(super) fn about(
    mut commands: Commands,
    lobby: Res<Lobby>,
    gem: Res<ui::Gem>,
    places: Query<Ref<Places>>,
    setups: Option<Res<crate::random_map::Setups>>,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if !lobby.is_changed() && !places.is_added() {
        return;
    }
    let commands = &mut commands;
    commands.entity(places.map).despawn_children();
    let label = place(&places.menu, Rect::SCREEN, "MapPreviewLabel");
    let Some((label, within)) = label else {
        return;
    };
    let Some(part) = label.label_part() else {
        return;
    };
    let line = Laid {
        width: Some(part.bounds.place(label.bounds(within)).width()),
        ..default()
    };
    drawing.draw(|kit| {
        let Ok(brief) = &lobby.brief else {
            let name = data::map_title(lobby.map()).to_string();
            laid::label(commands, places.map, line, part, name, kit);
            return;
        };
        let said = ui::said(kit.strings);
        use crate::messages::filled as fill;
        let name = match lobby.saved() {
            Some(_) => {
                let save = said("staging_map_preview_append_save|s", "%s (Save)");
                fill(&save, &[&brief.name])
            }
            None => brief.name.clone(),
        };
        let size = brief
            .size
            .filter(|_| lobby.saved().is_none())
            .map(|[w, h]| {
                let size = said("staging_map_preview_map_size_format_string|dd", "%dx%d");
                fill(&size, &[&w.to_string(), &h.to_string()])
            });
        let random = lobby.random();
        let recommended = random.and_then(|r| setups.as_ref()?.recommended(r));
        let recommended = recommended.map(|(low, high)| {
            let range = said("staging_map_preview_recommended_range|dd", "%d-%d");
            let sides = match low == high {
                true => low.to_string(),
                false => fill(&range, &[&low.to_string(), &high.to_string()]),
            };
            let recommended = said("staging_map_preview_recommended_mini|s", "%s Recommended");
            fill(&recommended, &[&sides])
        });
        let comma = said("grammatical_element_separator", ", ");
        let rules = kit.game().rules_summed(lobby.rules());
        let random = random.is_some();
        for words in summary(name, size, recommended, random, rules, &comma) {
            laid::label(commands, places.map, line, part, words, kit);
        }
        // A space, as an empty line would take no height.
        laid::label(commands, places.map, line, part, " ".into(), kit);
        let font = kit.font(part);
        for player in summed(brief, &lobby) {
            let row = (
                line,
                Node {
                    align_items: AlignItems::Center,
                    flex_shrink: 0.0,
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(places.map),
            );
            let row = commands.spawn(row).id();
            if let Some(gem) = &gem.0 {
                let colour = Color::srgb_from_array(player.rgb);
                widgets::glyph(commands, row, gem.clone(), colour, kit);
            }
            let name = format!(" {}", brief.title(player));
            commands.spawn((kit.letters.text(&font, &name, Color::WHITE), ChildOf(row)));
        }
    });
}

/// Says what the game between machines is called, how full it is, and
/// whether it takes a password.
pub(super) fn info(
    mut commands: Commands,
    places: Query<Ref<Places>>,
    standing: Res<Standing>,
    words: Res<staging::Words>,
    staged: Option<Res<Staged>>,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if staged.is_none() || !standing.is_changed() && !places.is_added() {
        return;
    }
    let commands = &mut commands;
    commands.entity(places.info).despawn_children();
    let find = |name: &str| place(&places.menu, Rect::SCREEN, name);
    drawing.draw(|kit| {
        if let Some(label) = find("GameNameLabel") {
            says(commands, places.info, label, &standing.name, kit);
        }
        if let Some(label) = find("NumPlayersLabel") {
            says(commands, places.info, label, &standing.players(&words), kit);
        }
        if let Some((lock, within)) = find("PasswordIndicatorDecal").filter(|_| standing.locked) {
            decal(commands, places.info, (lock, within), kit);
            if let Some(said) = tooltip(lock, kit) {
                commands.spawn((
                    Laid::over(lock.bounds(within), Vec2::ZERO),
                    Node::default(),
                    Hint(said),
                    ChildOf(places.info),
                ));
            }
        }
    });
}

/// A log line's words as the text and its spans, each in one colour.
fn runs(words: &crate::messages::Words) -> Vec<(String, Color)> {
    let mut runs = Vec::new();
    let mut from = 0;
    let mut colour = Color::WHITE;
    for ink in &words.inks {
        if ink.at > from {
            runs.push((words.text[from..ink.at].to_string(), colour));
            from = ink.at;
        }
        colour = ink.rgb.map_or(Color::WHITE, Color::srgb_from_array);
    }
    if from < words.text.len() {
        runs.push((words.text[from..].to_string(), colour));
    }
    runs
}

/// Lists the log, scrolled to its newest line
/// ([multiplayer#lobby-message-log]).
///
/// [multiplayer#lobby-message-log]: ../../../../docs/spec/multiplayer.toml
pub(super) fn log(
    mut commands: Commands,
    places: Query<Ref<Places>>,
    log: Res<Log>,
    parents: Query<&ChildOf>,
    mut icons: Local<Option<HashMap<Id, String>>>,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if !log.is_changed() && !places.is_added() {
        return;
    }
    let commands = &mut commands;
    commands.entity(places.log).despawn_children();
    let line = place(&places.menu, Rect::SCREEN, "MessageLogPanel")
        .and_then(|(panel, within)| place(panel, within, "MessageWidget"));
    let Some((line, within)) = line else {
        return;
    };
    let own = line.bounds(within).own();
    let from = |(widget, within): (&Widget, Rect)| widget.bounds(within);
    // Placed within the row as if that were on the screen's corner.
    let moved = Widget {
        view: None,
        ..line.clone()
    };
    let icon_at = place(&moved, own, "MessageWidgetButtonDecal").map(from);
    let words = place(&moved, own, "MessageWidgetText");
    let Some((part, words_at)) = words.and_then(|w| Some((w.0.label_part()?, from(w)))) else {
        return;
    };
    drawing.draw(|kit| {
        let icons = icons.get_or_insert_with(|| {
            let kinds = kit.game().message_kinds().into_iter();
            kinds.filter_map(|k| Some((k.id, k.icon?))).collect()
        });
        let font = kit.font(part);
        for line in &log.lines {
            let icon = icons.get(&line.kind);
            let icon = icon.and_then(|path| Some(kit.pictures.sized(path)?.0));
            let icon = icon_at.map(|at| (at, icon));
            let across = icon_at.map_or(0.0, |at| at.right);
            let row = laid::line(commands, places.log, 0.0, icon, None, kit.letters);
            let holder = Laid {
                width: Some(words_at.width()),
                margin: Vec2::new(words_at.left - across, words_at.top),
                ..default()
            };
            let holder = (holder, Node::default(), Pickable::IGNORE, ChildOf(row));
            let holder = commands.spawn(holder).id();
            let mut runs = runs(&line.words).into_iter();
            let (first, colour) = runs.next().unwrap_or_default();
            let layout = TextLayout::new(Justify::Left, LineBreak::WordOrCharacter);
            let text = kit.letters.text(&font, &first, colour);
            let text = commands.spawn((text, layout, ChildOf(holder))).id();
            for (words, colour) in runs {
                let font = kit.letters.font(&font);
                commands.spawn((TextSpan(words), font, TextColor(colour), ChildOf(text)));
            }
        }
    });
    // Layout holds it to the end.
    if let Ok(area) = parents.get(places.log) {
        (commands.entity(area.parent())).insert(ScrollPosition(Vec2::new(0.0, f32::MAX)));
    }
}

/// Lists the people there are to whisper to.
pub(super) fn people(
    mut commands: Commands,
    places: Query<Ref<Places>>,
    others: Res<Others>,
    staged: Option<Res<Staged>>,
    mut drawing: Drawing,
) {
    let Ok(places) = places.single() else {
        return;
    };
    if staged.is_none() || !others.is_changed() && !places.is_added() {
        return;
    }
    let commands = &mut commands;
    commands.entity(places.people).despawn_children();
    let Some(placed) = place(&places.menu, Rect::SCREEN, "PlayersListbox") else {
        return;
    };
    drawing.draw(|kit| {
        let list = ListBox::draw(commands, places.people, placed, (others.0.len(), None), kit);
        for (control, name) in &others.0 {
            let mut row = list.row(commands, name, Color::WHITE, kit);
            drawn::draws(&mut row, *control);
        }
    });
}

/// Draws each button only while its control's there.
pub(super) fn follow(
    controls: Query<&Visibility, Without<Follows>>,
    mut buttons: Query<(&Follows, &mut Visibility)>,
) {
    for (of, mut shown) in &mut buttons {
        let there = controls.get(of.0) != Ok(&Visibility::Hidden);
        shown.set_if_neq(ui::visible(there));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rows_bar_is_the_last_that_fits_how_it_stands() {
        let bar = |when: &[&str]| {
            let when = when.iter().map(|w| w.to_string()).collect();
            let element = ViewElement {
                name: "Bar".into(),
                kind: None,
                bounds: default(),
                when,
                texture: None,
                colour: [1.0; 3],
                text: None,
                font: None,
                justify: None,
                tiles: None,
                scenes: Vec::new(),
                children: Vec::new(),
                fields: data::widgets::Fields(Vec::new()),
            };
            (element, ())
        };
        let bars = [
            bar(&["ENABLED", "UNFOCUSED", "UNSELECTED"]),
            bar(&["ENABLED", "FOCUSED"]),
            bar(&["ENABLED", "PRESSED"]),
            bar(&["ENABLED", "SELECTED"]),
            bar(&["DISABLED"]),
        ];
        let of = |hovered, pressed, chosen| bar_of(&bars, hovered, pressed, chosen);
        assert_eq!(of(false, false, false), Some(0));
        assert_eq!(of(true, false, false), Some(1));
        assert_eq!(of(true, true, false), Some(2));
        // As it's selected, the pointer changes nothing.
        assert_eq!(of(true, false, true), Some(3));
        assert_eq!(of(false, false, true), Some(3));
        // K2's headers have none at rest.
        assert_eq!(bar_of(&bars[1..], false, false, false), None);
    }

    #[test]
    fn a_click_off_an_open_list_closes_it_once_let_go() {
        let mut app = App::new();
        app.insert_resource(super::super::tests::field_lobby())
            .init_resource::<ButtonInput<MouseButton>>()
            .add_systems(Update, close_list);
        let list = app.world_mut().spawn((InList, Hovered(true))).id();
        let click = |app: &mut App| {
            app.world_mut().resource_mut::<Lobby>().open = Open::Presets;
            let mut mouse = ButtonInput::default();
            mouse.press(MouseButton::Left);
            app.insert_resource(mouse.clone());
            app.update();
            assert!(app.world().resource::<Lobby>().open == Open::Presets);
            mouse.clear();
            mouse.release(MouseButton::Left);
            app.insert_resource(mouse);
            app.update();
            app.world().resource::<Lobby>().open == Open::Nothing
        };
        assert!(!click(&mut app));
        app.world_mut().entity_mut(list).insert(Hovered(false));
        assert!(click(&mut app));
    }

    #[test]
    fn double_clicking_a_row_does_its_move() {
        let control = |n| Entity::from_raw_u32(n).unwrap();
        let header = |joinable| {
            Row::Team(TeamHeader {
                heading: "Team 1".into(),
                join: control(1),
                joinable,
                kind: Heading::Team,
                team: None,
            })
        };
        assert_eq!(moved(&header(true)), Move::Use(control(1)));
        assert_eq!(moved(&header(false)), Move::None);
        let slot = |own, actions| {
            Row::Slot(Box::new(Slot {
                side: Some(super::super::listed::Place {
                    called: "lobby.side1".into(),
                    rgb: [1.0; 3],
                    row: super::super::SlotRow {
                        id: 7,
                        movable: true,
                    },
                }),
                own,
                actions,
                ..default()
            }))
        };
        let here = vec![(Act::MoveHere, control(2))];
        assert_eq!(moved(&slot(false, here)), Move::Use(control(2)));
        // One held on another machine is asked for all the same.
        let offer = vec![(Act::OfferSwap, control(3))];
        assert_eq!(moved(&slot(false, offer)), Move::Ask(7));
        let own = vec![(Act::Observe, control(4))];
        assert_eq!(moved(&slot(true, own)), Move::None);
    }

    #[test]
    fn a_map_is_summed_up_a_line_to_each_thing() {
        let sum = |random, recommended: Option<&str>, rules: &[&str]| {
            let rules = rules.iter().map(|r| r.to_string()).collect();
            let (size, recommended) = ("448x448".to_string(), recommended.map(String::from));
            summary("A Map".into(), Some(size), recommended, random, rules, ", ")
        };
        let rules = ["0 Starting Experience", "Fog of War None"];
        assert_eq!(
            sum(false, None, &rules),
            [
                "A Map",
                "448x448",
                "0 Starting Experience, ",
                "Fog of War None"
            ]
        );
        // A random map's lines each end in a comma, even with none after.
        assert_eq!(
            sum(true, Some("6-8 Recommended"), &[]),
            ["A Map", "448x448, ", "6-8 Recommended, "]
        );
    }

    #[test]
    fn a_log_line_is_lettered_in_a_run_for_each_colour() {
        let (name, said) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        let fills = [
            crate::messages::Fill::inked("Ann".to_string(), name),
            crate::messages::Fill::inked("hi".to_string(), said),
        ];
        let words = crate::messages::fill_all("%s: %s", &fills);
        let runs = runs(&words);
        let text: Vec<_> = runs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(text.concat(), "Ann: hi");
        assert_eq!(runs.first().unwrap().1, Color::srgb_from_array(name));
        assert_eq!(
            runs.last().unwrap(),
            &("hi".into(), Color::srgb_from_array(said))
        );
        assert_eq!(super::runs(&"plain".to_string().into()).len(), 1);
    }
}
