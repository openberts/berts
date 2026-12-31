//! The lobby as our own interface draws it: the team setup over the sides
//! on the left, the map and the buttons on the right.

use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;

use super::listed::{Act, Listed, Pick, Row, Slot, TeamHeader};
use super::{Button, Lobby, Undrawn, drop_slot, side_mark};
use crate::components::Control;
use crate::drawn::{self, Drawn, Draws, Picture};
use crate::lan::Staged;
use crate::ui::{
    self, Dropdown, Font, Hint, Ink, Surface, called, inert, label, padded, panel, text,
};

/// How wide the team setup is shown.
const TEAMS_WIDTH: f32 = 240.0;

/// How wide a side's nation is shown: its flag and its list's arrow,
/// padded.
const NATION_WIDTH: f32 = 76.0;

/// How wide who plays a side is shown.
const WHO_WIDTH: f32 = 180.0;

/// How wide a side's faction is shown.
const FACTION_WIDTH: f32 = 160.0;

/// How wide a side's handicap is shown: its icon, padded.
const HANDICAP_WIDTH: f32 = 64.0;

/// The room between what's shown of a side.
const SLOT_GAP: f32 = 12.0;

/// Where the team setup is shown.
#[derive(Component)]
pub(super) struct Teams;

/// Where the sides are listed.
#[derive(Component)]
pub(super) struct Slots;

/// Where the map is described.
#[derive(Component)]
pub(super) struct About;

/// The buttons down the right, those of a game between machines under a
/// place of their own.
const BUTTONS: [Button; 5] = [
    Button::Random,
    Button::Scenario,
    Button::Saved,
    Button::Score,
    Button::Options,
];
const ALONE: [Button; 2] = [Button::Launch, Button::Exit];

pub(super) fn draw(
    mut commands: Commands,
    screen: Query<Entity, Undrawn>,
    buttons: Query<(
        Entity,
        &Button,
        &Control,
        Has<bevy::ui::InteractionDisabled>,
    )>,
    staged: Option<Res<Staged>>,
) {
    let Ok(screen) = screen.single() else {
        return;
    };
    commands.entity(screen).insert(Drawn);
    let root = commands
        .spawn((
            Picture,
            ChildOf(screen),
            Node {
                width: percent(100),
                height: percent(100),
                padding: UiRect::all(px(16)),
                column_gap: px(16),
                ..default()
            },
        ))
        .id();
    let left = commands
        .spawn((
            ChildOf(root),
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    commands.spawn((
        Teams,
        ChildOf(left),
        Node::default(),
        // Its list opens over the sides.
        GlobalZIndex(ui::layer::RAISED),
    ));
    commands.spawn((
        Slots,
        ChildOf(left),
        panel(
            Surface::Panel,
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12)),
                row_gap: px(4),
                ..default()
            },
        ),
    ));
    crate::staging::draw_log(&mut commands, left, staged.is_some());
    let right = commands
        .spawn((
            ChildOf(root),
            Node {
                width: px(360),
                flex_direction: FlexDirection::Column,
                // Otherwise it grows to fit the list of maps instead of
                // letting it scroll.
                min_height: px(0),
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    commands.spawn((
        About,
        ChildOf(right),
        panel(
            Surface::Panel,
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12)),
                row_gap: px(4),
                ..default()
            },
        ),
    ));
    let mut draw = |which: Button| {
        let mut found = buttons.iter().filter(|(_, b, ..)| **b == which);
        if let Some((entity, _, control, disabled)) = found.next() {
            let part = (entity, control.words.as_str(), disabled);
            button(&mut commands, right, part, Font::Large);
        }
    };
    BUTTONS.into_iter().for_each(&mut draw);
    if staged.is_none() {
        ALONE.into_iter().for_each(&mut draw);
        return;
    }
    commands.spawn((
        ChildOf(right),
        crate::staging::Controls,
        Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(12),
            ..default()
        },
    ));
}

/// Draws a control, by its entity, its words and whether it's disabled, as
/// a button in `parent`.
pub(crate) fn button<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    (control, words, disabled): (Entity, &str, bool),
    size: Font,
) -> EntityCommands<'a> {
    let mut button = commands.spawn(ChildOf(parent));
    match disabled {
        true => _ = button.insert(ui::disabled(words, size)),
        false => _ = button.insert(ui::button(words, size)),
    }
    drawn::draws(&mut button, control);
    button
}

/// Shows the team setup, and while picking, those to choose from.
pub(super) fn teams(
    mut commands: Commands,
    listed: Res<Listed>,
    places: Query<(Entity, Ref<Teams>)>,
) {
    for (place, added) in &places {
        if !listed.is_changed() && !added.is_added() {
            continue;
        }
        commands.entity(place).despawn_children();
        if let Some(teams) = &listed.teams {
            pick(&mut commands, place, teams, TEAMS_WIDTH);
        }
    }
}

/// Lists the sides by team, each with who plays it, and those watching.
pub(super) fn slots(
    mut commands: Commands,
    listed: Res<Listed>,
    places: Query<(Entity, Ref<Slots>)>,
    controls: Query<&Control>,
    gem: Res<ui::Gem>,
    (look, words): (Res<crate::connection::Look>, Res<crate::staging::Words>),
) {
    for (place, added) in &places {
        if !listed.is_changed() && !added.is_added() {
            continue;
        }
        commands.entity(place).despawn_children();
        if let Some(why) = &listed.missing {
            commands.spawn((ChildOf(place), text(why.clone(), Font::Body)));
        }
        let commands = &mut commands;
        for row in &listed.rows {
            match row {
                Row::Team(team) => team_header(commands, place, team, &controls),
                Row::Slot(slot) => {
                    let row = slot_row(commands, place, slot, &gem);
                    if let Some(guest) = &slot.guest {
                        crate::staging::marks(commands, row, guest, &look, &words);
                    }
                    actions(commands, row, slot, &controls);
                }
            }
        }
    }
}

/// A line of the slots list, its contents in its middle.
fn slot_line() -> Node {
    Node {
        column_gap: px(SLOT_GAP),
        align_items: AlignItems::Center,
        ..default()
    }
}

/// A cell `width` wide in a line of the slots list.
fn slot_cell(width: f32) -> Node {
    Node {
        width: px(width),
        justify_content: JustifyContent::Start,
        ..padded()
    }
}

/// A team's heading, with the button to join it.
fn team_header(
    commands: &mut Commands,
    place: Entity,
    team: &TeamHeader,
    controls: &Query<&Control>,
) {
    let margin = match team.team {
        Some(_) => UiRect::ZERO,
        None => UiRect::top(px(8)),
    };
    let header = commands
        .spawn((
            ChildOf(place),
            Node {
                margin,
                ..slot_line()
            },
            children![text(team.heading.clone(), Font::Heading)],
        ))
        .id();
    if let Some((id, row)) = &team.team {
        (commands.entity(header))
            .insert((row.clone(), called(id.clone())))
            .observe(drop_slot);
    }
    let words = controls.get(team.join).map_or("", |c| c.words.as_str());
    let join = (team.join, words, !team.joinable);
    let mut join = button(commands, header, join, Font::Body);
    if team.joinable {
        join.insert(Hint("Switch to this team".into()));
    }
}

/// The row of `slot`: who's there and what they play.
fn slot_row(commands: &mut Commands, place: Entity, slot: &Slot, gem: &ui::Gem) -> Entity {
    let Some(side) = &slot.side else {
        let row = commands.spawn((ChildOf(place), slot_line())).id();
        pick(commands, row, &slot.who, WHO_WIDTH);
        return row;
    };
    // Its controls all as tall as its tallest, whether they show words, a
    // picture or nothing, and framed or not; what isn't one is in its
    // middle.
    let line = Node {
        align_items: AlignItems::Stretch,
        ..slot_line()
    };
    let row = commands
        .spawn((
            ChildOf(place),
            line,
            children![side_mark(gem, side.rgb)],
            side.row.clone(),
            called(side.called.clone()),
        ))
        .observe(drop_slot)
        .id();
    pick(commands, row, &slot.who, WHO_WIDTH);
    match &slot.plays {
        Some([nation, faction]) => {
            pick(commands, row, nation, NATION_WIDTH);
            pick(commands, row, faction, FACTION_WIDTH);
        }
        // Its other buttons line up with the rest.
        None => {
            let gaps = 2.0 * SLOT_GAP;
            let width = NATION_WIDTH + FACTION_WIDTH + HANDICAP_WIDTH + gaps;
            let spacer = Node {
                width: px(width),
                ..default()
            };
            commands.spawn((ChildOf(row), spacer));
        }
    }
    if let Some(handicap) = &slot.handicap {
        pick(commands, row, handicap, HANDICAP_WIDTH);
    }
    row
}

/// The buttons for what can be done with `slot`, in its `row`, and the mark
/// of an offer to trade sides, which is with those that answer it.
fn actions(commands: &mut Commands, row: Entity, slot: &Slot, controls: &Query<&Control>) {
    for &(act, control) in &slot.actions {
        let words = controls.get(control).map_or("", |c| c.words.as_str());
        let mut button = button(commands, row, (control, words, false), Font::Body);
        if let Some(hint) = act.hint() {
            button.insert(Hint(hint.into()));
        }
        if act == Act::Whisper && slot.offered {
            let middle = Node {
                align_self: AlignSelf::Center,
                ..default()
            };
            commands.spawn((
                ChildOf(row),
                label("Swap Pending", Font::Body, Ink::Muted),
                middle,
                Hint("Slot Swap Offer Pending".into()),
            ));
        }
    }
}

/// What's picked in `row`, with the list to pick another from where the
/// viewer can.
fn pick(commands: &mut Commands, row: Entity, pick: &Pick, width: f32) {
    let Some(list) = &pick.list else {
        let cell = commands.spawn((ChildOf(row), inert(slot_cell(width)))).id();
        pick.shown.clone().spawn(commands, cell);
        return;
    };
    let dropdown = Dropdown {
        id: list.id.clone(),
        row,
        width: px(width),
        label: pick.shown.clone(),
        open: list.choices.is_some(),
    };
    let choices = (list.choices.iter().flatten())
        .map(|offer| (offer.key.clone(), Draws(offer.control), offer.shown.clone()));
    dropdown.spawn(
        commands,
        Draws(list.opener),
        drawn::presses,
        choices,
        drawn::presses,
    );
}

/// Describes the chosen map: its name, size and sides, and the time of
/// day it's played at.
pub(super) fn about(
    mut commands: Commands,
    lobby: Res<Lobby>,
    gem: Res<ui::Gem>,
    places: Query<(Entity, Ref<About>)>,
    rules: Option<Res<crate::scenario::WorldRules>>,
    (setups, words): (
        Option<Res<crate::random_map::Setups>>,
        Res<crate::random_map::Words>,
    ),
) {
    let Some((about, _)) = places
        .iter()
        .find(|(_, added)| lobby.is_changed() || added.is_added())
    else {
        return;
    };
    commands.entity(about).despawn_children();
    let Ok(brief) = &lobby.brief else {
        commands.spawn((
            ChildOf(about),
            text(data::map_title(&lobby.map), Font::Large),
        ));
        return;
    };
    commands.spawn((ChildOf(about), text(brief.name.clone(), Font::Large)));
    if let Some([w, h]) = brief.size {
        commands.spawn((ChildOf(about), text(format!("{w}x{h}"), Font::Body)));
    }
    let recommended = (lobby.random.as_ref()).and_then(|r| setups?.recommended(r));
    if let Some(sides) = recommended {
        let said = words.recommended(sides);
        commands.spawn((ChildOf(about), text(said, Font::Body)));
    }
    if brief.sides().next().is_none() {
        commands.spawn((
            ChildOf(about),
            label("No sides to play", Font::Body, Ink::Muted),
        ));
    }
    let sides = brief.sides().count();
    if sides > 0 {
        let marks = commands
            .spawn((
                ChildOf(about),
                Node {
                    column_gap: px(8),
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![text(format!("{sides} sides"), Font::Body)],
            ))
            .id();
        for player in brief.sides() {
            commands.spawn((ChildOf(marks), side_mark(&gem, player.rgb)));
        }
    }
    let shown = rules.map(|r| r.shown(&lobby.rules)).unwrap_or_default();
    for (i, (rule, chosen)) in shown.into_iter().enumerate() {
        let gap = if i == 0 { 8.0 } else { 0.0 };
        commands.spawn((
            ChildOf(about),
            Node {
                margin: UiRect::top(px(gap)),
                ..default()
            },
            children![text(format!("{rule}: {chosen}"), Font::Body)],
        ));
    }
}
