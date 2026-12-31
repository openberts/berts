//! The scenario map dialog as our own interface draws it: the maps beside
//! what the one picked is, over the world rules.

use bevy::prelude::*;
use bevy::ui_widgets::ScrollArea;

use super::{CANCEL, LOAD, MapPick, Picking, Undrawn};
use crate::components::Described;
use crate::drawn::{self, Drawn, Picture};
use crate::saves::Shown;
use crate::ui::{self, Font, Ink, Surface, button, label, layer, panel, switch, text};
use crate::{Data, lobby, rules};

/// Where the picked map is described.
#[derive(Component)]
pub(super) struct Details;

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<Entity, Undrawn>,
    maps: Query<(), With<MapPick>>,
    described: Described,
) {
    let Ok(root) = dialogs.single() else {
        return;
    };
    commands
        .entity(root)
        .insert((Drawn, ui::scrim(layer::DIALOG)));
    let dialog = commands
        .spawn((
            ChildOf(root),
            Picture,
            panel(
                Surface::Panel,
                Node {
                    width: px(960),
                    max_width: percent(95),
                    height: percent(85),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(24)),
                    row_gap: px(16),
                    border: UiRect::all(px(1)),
                    ..default()
                },
            ),
            ui::Edge::Card,
        ))
        .id();
    let top = Node {
        flex_grow: 1.0,
        min_height: px(0),
        column_gap: px(16),
        ..default()
    };
    let top = commands.spawn((ChildOf(dialog), top)).id();
    let half = Node {
        flex_grow: 1.0,
        flex_basis: px(0),
        flex_direction: FlexDirection::Column,
        overflow: Overflow::scroll_y(),
        min_height: px(0),
        padding: UiRect::all(px(12)),
        ..default()
    };
    let list = Node {
        row_gap: px(2),
        ..half.clone()
    };
    let list = (ChildOf(top), ScrollArea, panel(Surface::Panel, list));
    let list = commands.spawn(list).id();
    let parts = described.controls(root);
    for part in parts.iter().filter(|p| maps.contains(p.entity)) {
        let row = Node {
            justify_content: JustifyContent::Start,
            ..ui::padded()
        };
        let words = text(part.control.words.clone(), Font::Body);
        let mut row = commands.spawn((ChildOf(list), switch(row), children![words]));
        drawn::draws(&mut row, part.entity);
    }
    let about = Node {
        row_gap: px(4),
        ..half
    };
    let about = (Details, ScrollArea, panel(Surface::Panel, about));
    commands.spawn((ChildOf(top), about));
    let node = Node {
        flex_wrap: FlexWrap::Wrap,
        padding: UiRect::all(px(12)),
        row_gap: px(8),
        ..default()
    };
    // Two to a line, as the game has them.
    commands.spawn((ChildOf(dialog), rules::modern::panel(2, node)));
    let buttons = Node {
        justify_content: JustifyContent::End,
        column_gap: px(16),
        ..default()
    };
    let buttons = commands.spawn((ChildOf(dialog), buttons)).id();
    for id in [LOAD, CANCEL] {
        if let Some(part) = parts.iter().find(|p| p.control.id == id) {
            let said = button(&part.control.words, Font::Large);
            let mut button = commands.spawn((ChildOf(buttons), said));
            drawn::draws(&mut button, part.entity);
        }
    }
}

/// Describes the picked map.
pub(super) fn details(
    mut commands: Commands,
    picking: Single<Ref<Picking>>,
    details: Single<(Entity, Ref<Details>)>,
    gem: Res<ui::Gem>,
    data: Res<Data>,
) {
    let (details, added) = &*details;
    if !picking.is_changed() && !added.is_added() {
        return;
    }
    describe(&mut commands, *details, picking.shown(&data.0), &gem);
}

/// Puts what's `shown` of a map in `details`, in place of what was.
pub(crate) fn describe(commands: &mut Commands, details: Entity, shown: Shown, gem: &ui::Gem) {
    commands.entity(details).despawn_children();
    commands.spawn((ChildOf(details), text(shown.title, Font::Large)));
    for (name, value) in shown.lines {
        let row = Node {
            column_gap: px(16),
            ..default()
        };
        let width = Node {
            width: px(160),
            ..default()
        };
        let name = (label(name, Font::Body, Ink::Muted), width);
        let value = text(value, Font::Body);
        commands.spawn((ChildOf(details), row, children![name, value]));
    }
    let marks = Node {
        flex_direction: FlexDirection::Column,
        margin: UiRect::vertical(px(8)),
        row_gap: px(2),
        ..default()
    };
    let marks = commands.spawn((ChildOf(details), marks)).id();
    for player in shown.players {
        let line = Node {
            column_gap: px(8),
            align_items: AlignItems::Center,
            ..default()
        };
        let mark = lobby::side_mark(gem, player.rgb);
        let name = text(player.name, Font::Body);
        commands.spawn((ChildOf(marks), line, children![mark, name]));
    }
    if !shown.story.is_empty() {
        commands.spawn((ChildOf(details), text(shown.story, Font::Body)));
    }
}
