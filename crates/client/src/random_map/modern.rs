//! The random map dialog as our own interface draws it: the types over what
//! the one picked is on the left, and the size, terrain and world rules on
//! the right, as the game lays it out.

use bevy::prelude::*;
use bevy::ui_widgets::ScrollArea;

use super::{
    CANCEL, InSizes, OK, Picked, Rolling, SIZE, Setups, SizePick, Slides, TypePick, Undrawn, Words,
};
use crate::components::{Control, Described, Level};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::ui::{self, Dropdown, Font, Ink, Surface, button, label, layer, panel, switch, text};
use crate::{Data, rules, scenario};

/// Where the size is chosen.
#[derive(Component)]
pub(super) struct SizeCell;

/// Where the sliders are.
#[derive(Component)]
pub(super) struct SliderList;

/// Where the picked type is described.
#[derive(Component)]
pub(super) struct Details;

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<Entity, Undrawn>,
    types: Query<(), With<TypePick>>,
    described: Described,
    words: Res<Words>,
) {
    let Ok(root) = dialogs.single() else {
        return;
    };
    commands
        .entity(root)
        .insert((Drawn, ui::scrim(layer::DIALOG)));
    let parts = described.controls(root);
    let dialog = commands
        .spawn((
            ChildOf(root),
            Picture,
            panel(
                Surface::Panel,
                Node {
                    width: px(960),
                    max_width: percent(95),
                    height: percent(90),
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
    let columns = commands
        .spawn((
            ChildOf(dialog),
            Node {
                flex_grow: 1.0,
                min_height: px(0),
                column_gap: px(24),
                ..default()
            },
        ))
        .id();
    let column = |commands: &mut Commands| {
        let node = Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            flex_direction: FlexDirection::Column,
            min_height: px(0),
            row_gap: px(6),
            ..default()
        };
        commands.spawn((ChildOf(columns), node)).id()
    };
    let heading = |commands: &mut Commands, parent: Entity, words: &str| {
        let words = label(words.to_string(), Font::Body, Ink::Muted);
        commands.spawn((ChildOf(parent), words));
    };
    // As the game lays it out: the types over the description on the
    // left, the size, terrain and world rules on the right.
    let left = column(&mut commands);
    heading(&mut commands, left, &words.types);
    let list = commands
        .spawn((
            ChildOf(left),
            ScrollArea,
            pane(Node {
                // Tall enough for AA's types, as the game's list is.
                flex_shrink: 0.0,
                max_height: percent(45),
                overflow: Overflow::scroll_y(),
                row_gap: px(2),
                ..default()
            }),
        ))
        .id();
    for part in parts.iter().filter(|p| types.contains(p.entity)) {
        // Close set, as the game's list is.
        let row = Node {
            justify_content: JustifyContent::Start,
            padding: UiRect::axes(px(12), px(2)),
            ..ui::padded()
        };
        let name = text(part.control.words.clone(), Font::Body);
        let mut row = commands.spawn((ChildOf(list), switch(row), children![name]));
        drawn::draws(&mut row, part.entity);
    }
    heading(&mut commands, left, &words.description);
    commands.spawn((
        ChildOf(left),
        Details,
        ScrollArea,
        pane(Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            min_height: px(0),
            overflow: Overflow::scroll_y(),
            row_gap: px(4),
            ..default()
        }),
    ));
    let right = column(&mut commands);
    commands.spawn((
        ChildOf(right),
        Node {
            column_gap: px(16),
            align_items: AlignItems::Center,
            ..default()
        },
        // Its list opens over the sliders.
        GlobalZIndex(layer::DIALOG + 2),
        children![
            (
                label(words.map_size.clone(), Font::Body, Ink::Muted),
                Node {
                    width: px(120),
                    ..default()
                },
            ),
            (SizeCell, Node::default()),
        ],
    ));
    heading(&mut commands, right, &words.terrain);
    commands.spawn((
        ChildOf(right),
        SliderList,
        ScrollArea,
        pane(Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            min_height: px(0),
            overflow: Overflow::scroll_y(),
            row_gap: px(8),
            ..default()
        }),
    ));
    heading(&mut commands, right, &words.world_rules);
    commands.spawn((
        ChildOf(right),
        rules::modern::panel(
            1,
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12)),
                row_gap: px(8),
                ..default()
            },
        ),
    ));
    let buttons = commands
        .spawn((
            ChildOf(dialog),
            Node {
                justify_content: JustifyContent::End,
                column_gap: px(16),
                ..default()
            },
        ))
        .id();
    for id in [OK, CANCEL] {
        if let Some(part) = parts.iter().find(|p| p.control.id == id) {
            let said = button(&part.control.words, Font::Large);
            let mut button = commands.spawn((ChildOf(buttons), said));
            drawn::draws(&mut button, part.entity);
        }
    }
}

/// One of the dialog's framed panes, laid out down it.
fn pane(node: Node) -> impl Bundle {
    panel(
        Surface::Panel,
        Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12)),
            ..node
        },
    )
}

/// Shows the size chosen, with its list while that's open.
pub(super) fn size(
    mut commands: Commands,
    rolling: Single<Ref<Rolling>>,
    cell: Single<(Entity, Ref<SizeCell>)>,
    controls: Query<(Entity, &Control)>,
    sizes: Query<(Entity, &Control), With<SizePick>>,
) {
    let (cell, added) = &*cell;
    if !rolling.is_changed() && !added.is_added() {
        return;
    }
    let Some((opener, said)) = controls.iter().find(|(_, c)| c.id == SIZE) else {
        return;
    };
    commands.entity(*cell).despawn_children();
    let offered = sizes.iter().map(|(pick, control)| {
        let key = control.id.rsplit('.').next().unwrap_or_default();
        let drawn = (Draws(pick), InSizes);
        (key.to_string(), drawn, control.words.clone())
    });
    let list = Dropdown {
        id: SIZE.into(),
        row: *cell,
        width: px(160),
        label: said.words.as_str().into(),
        open: rolling.sizes_open,
    };
    let opens = (Draws(opener), InSizes);
    list.spawn(
        &mut commands,
        opens,
        drawn::presses,
        offered,
        drawn::presses,
    );
}

/// Lays the sliders out as they're described.
pub(super) fn sliders(
    mut commands: Commands,
    dialog: Single<(Entity, &Rolling)>,
    list: Single<Entity, With<SliderList>>,
    sliders: Query<(Entity, &Slides, &Level)>,
    described: Described,
    mut drawn: Local<Option<(Entity, u32)>>,
) {
    let (dialog, rolling) = *dialog;
    let now = Some((*list, rolling.started));
    if *drawn == now {
        return;
    }
    *drawn = now;
    commands.entity(*list).despawn_children();
    for part in described.controls(dialog) {
        let Ok((control, slides, level)) = sliders.get(part.entity) else {
            continue;
        };
        let ink = if part.disabled { Ink::Muted } else { Ink::Body };
        let row = Node {
            column_gap: px(16),
            align_items: AlignItems::Center,
            ..default()
        };
        let width = Node {
            width: px(180),
            ..default()
        };
        let name = label(part.control.words.clone(), Font::Body, ink);
        let row = (ChildOf(*list), row, children![(name, width)]);
        let row = commands.spawn(row).id();
        let node = Node {
            flex_grow: 1.0,
            ..default()
        };
        let mut slider = commands.spawn((ChildOf(row), ui::slider(node, level.share)));
        drawn::slides(&mut slider, control);
        if matches!(slides, Slides::Group(_)) {
            let width = Node {
                width: px(24),
                ..default()
            };
            let said = text(level.words.clone(), Font::Body);
            commands.spawn((ChildOf(row), Reads::Level(control), said, width));
        }
    }
}

/// Describes the picked type, at the size chosen.
pub(super) fn details(
    mut commands: Commands,
    rolling: Single<Ref<Rolling>>,
    details: Single<(Entity, Ref<Details>)>,
    gem: Res<ui::Gem>,
    (data, setups, words): (Res<Data>, Res<Setups>, Res<Words>),
    mut shown: Local<Option<Picked>>,
) {
    let (details, added) = &*details;
    let now = Some(rolling.picked());
    if *shown == now && !added.is_added() {
        return;
    }
    *shown = now;
    if let Some(shown) = rolling.shown(&data.0, &setups, &words) {
        scenario::modern::describe(&mut commands, *details, shown, &gem);
    }
}
