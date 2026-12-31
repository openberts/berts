//! The Game Settings dialog as our own interface draws it.

use bevy::prelude::*;

use super::{CANCEL, InList, MostPick, OBSERVERS, OK, PLAYERS, Settings, Typed, Undrawn, typing};
use crate::components::{Control, Described};
use crate::drawn::{self, Drawn, Draws, Picture};
use crate::fields::field;
use crate::lan::Words;
use crate::ui::{self, Dropdown, Font, Ink, Surface, label, layer, panel, text};

/// Where the most players is chosen.
#[derive(Component)]
pub(super) struct MostCell;

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<(Entity, &Settings), Undrawn>,
    typed: Query<&Typed>,
    described: Described,
    words: Res<Words>,
) {
    let Ok((root, settings)) = dialogs.single() else {
        return;
    };
    let words = &words.settings;
    (commands.entity(root)).insert((Drawn, ui::scrim(layer::DIALOG)));
    let node = Node {
        width: px(480),
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(32)),
        row_gap: px(8),
        border: UiRect::all(px(1)),
        ..default()
    };
    let dialog = (Picture, panel(Surface::Panel, node), ui::Edge::Card);
    let dialog = commands.spawn((ChildOf(root), dialog)).id();
    let title = Node {
        align_self: AlignSelf::Center,
        margin: UiRect::bottom(px(16)),
        ..default()
    };
    let title = (text(words.title.clone(), Font::Question), title);
    commands.spawn((ChildOf(dialog), title));
    let parts = described.controls(root);
    for part in &parts {
        let Ok(which) = typed.get(part.entity) else {
            continue;
        };
        let name = match which {
            Typed::Name => &words.name,
            Typed::Password => &words.password,
        };
        commands.spawn((ChildOf(dialog), label(name.clone(), Font::Body, Ink::Muted)));
        let field = field(typing(&part.control.words), percent(100));
        commands.spawn((ChildOf(dialog), field, Draws(part.entity)));
    }
    let row = Node {
        column_gap: px(12),
        align_items: AlignItems::Center,
        ..default()
    };
    commands.spawn((
        ChildOf(dialog),
        row,
        // Its list opens over what's below.
        GlobalZIndex(layer::DIALOG + 2),
        children![
            label(words.most.clone(), Font::Body, Ink::Muted),
            (MostCell, Node::default()),
        ],
    ));
    let named = |id: &str| parts.iter().find(|p| p.control.id == id);
    if let Some(part) = named(OBSERVERS) {
        let node = Node {
            align_self: AlignSelf::Start,
            ..default()
        };
        let tick = ui::checkbox(node, part.control.words.clone(), Font::Body);
        let mut tick = commands.spawn((ChildOf(dialog), tick));
        drawn::draws(&mut tick, part.entity);
    }
    let port = format!("{} {}", words.port, settings.port);
    commands.spawn((ChildOf(dialog), label(port, Font::Body, Ink::Muted)));
    let row = Node {
        column_gap: px(32),
        margin: UiRect::top(px(16)),
        ..default()
    };
    let row = commands.spawn((ChildOf(dialog), row)).id();
    for part in [OK, CANCEL].into_iter().filter_map(named) {
        let node = Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            ..ui::padded()
        };
        let said = ui::shaped_button(part.control.words.clone(), Font::Large, node);
        let mut button = commands.spawn((ChildOf(row), said));
        drawn::draws(&mut button, part.entity);
    }
}

/// Shows the most players chosen, with its list while that's open.
pub(super) fn most(
    mut commands: Commands,
    settings: Single<Ref<Settings>>,
    cell: Single<(Entity, Ref<MostCell>)>,
    controls: Query<(Entity, &Control)>,
    picks: Query<(Entity, &Control), With<MostPick>>,
) {
    let (cell, added) = &*cell;
    if !settings.is_changed() && !added.is_added() {
        return;
    }
    let Some((opener, said)) = controls.iter().find(|(_, c)| c.id == PLAYERS) else {
        return;
    };
    commands.entity(*cell).despawn_children();
    let offered = picks.iter().map(|(pick, control)| {
        let drawn = (Draws(pick), InList);
        (control.words.clone(), drawn, control.words.clone())
    });
    let list = Dropdown {
        id: PLAYERS.into(),
        row: *cell,
        width: px(80),
        label: said.words.as_str().into(),
        open: settings.open,
    };
    let opens = (Draws(opener), InList);
    let list = list.spawn(
        &mut commands,
        opens,
        drawn::presses,
        offered,
        drawn::presses,
    );
    if let Some(list) = list {
        // Short enough to end on the screen, starting halfway down it.
        (commands.entity(list).entry::<Node>()).and_modify(|mut node| node.max_height = vh(40));
    }
}
