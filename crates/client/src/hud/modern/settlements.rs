//! Our Settlement Management page: one of the [display
//! panels](crate::displays), opened by its button on the minimap's rim,
//! whose window lists the shared [rows](crate::settlements::Listed).

use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui_widgets::ScrollArea;

use super::object_display::EconomyLine;
use crate::Loaded;
use crate::displays::{self, Displays, Panel, Window};
use crate::hud::controls::{self, HudControl};
use crate::object_display::{Detail, Shows, ShowsFrom, Status, Structure, picture_node};
use crate::settlements::{self, AUTO_PLACE_SAYS, AUTO_PLACE_TIP, Along, Listed, Part, Row, TITLE};
use crate::ui::{self, Font, Hint, Ink, Shade, Surface, checkbox, coloured, framed, label};

/// The box in the window holding the rows.
#[derive(Component)]
pub struct List;

/// How its places go along a row, each as tall as it's wide.
const ALONG: Along = Along {
    width: 370.0,
    place: 40.0,
    border: 4.0,
    gap: 16.0,
};
/// How tall the line its places are on is.
const LINE: f32 = 48.0;
/// Within a place, how far in its picture is.
const INSET: f32 = 2.0;
/// How wide a row's name may be before its economy.
const NAME: f32 = 145.0;
/// What a settlement under siege is marked in.
const BESIEGED: Color = Color::srgb(1.0, 0.0, 0.0);

/// Spawns the page's window, its rows to be drawn, where the game has it.
pub fn spawn(mut commands: Commands, loaded: Res<Loaded>, displays: Res<Displays>) {
    if !settlements::offered(&loaded.game) {
        return;
    }
    let strings = loaded.game.strings();
    let said = ui::said(&strings);
    let open = ui::display(displays.is_open(Panel::Settlements));
    let (window, contents) = displays::spawn_window(
        &mut commands,
        Window {
            panel: Panel::Settlements,
            title: said(TITLE, "Settlement Management"),
            at: Vec2::new(321.0, 53.0),
            size: Vec2::new(385.0, 513.0),
            pane: false,
        },
    );
    commands
        .entity(window)
        .insert(DespawnOnExit(super::DRAWN))
        // Up already where it was open in the interface before, and as wide
        // as a row whatever the window's shape.
        .entry::<Node>()
        .and_modify(move |mut node| {
            node.display = open;
            node.min_width = px(ALONG.width + 42.0);
        });
    commands.spawn((
        List,
        ScrollArea,
        ScrollPosition::default(),
        displays::pane(Node {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_height: px(0),
            row_gap: px(8),
            overflow: Overflow::scroll_y(),
            ..default()
        }),
        ChildOf(contents),
    ));
    let words = said(AUTO_PLACE_SAYS, "Structure Auto Place");
    let mut switch = commands.spawn((
        checkbox(Node::default(), words, Font::Hud),
        Hint(said(
            AUTO_PLACE_TIP,
            "Toggles automatic structure placement.",
        )),
        RelativeCursorPosition::default(),
        ChildOf(contents),
    ));
    controls::draws(&mut switch, HudControl::AutoPlace);
}

/// Draws the rows afresh whenever they change.
pub fn show(
    mut commands: Commands,
    listed: Res<Listed>,
    lists: Query<(Entity, Ref<List>)>,
    mut from: ShowsFrom,
) {
    for (list, added) in &lists {
        if !listed.is_changed() && !added.is_added() {
            continue;
        }
        let detail = Detail::default();
        let mut shows = from.shows(&detail);
        commands.entity(list).despawn_children();
        commands.entity(list).with_children(|list| {
            for (r, row) in listed.0.iter().enumerate() {
                draw(list, (r, row), &mut shows);
            }
        });
    }
}

fn draw(list: &mut ChildSpawnerCommands, (r, row): (usize, &Row), shows: &mut Shows) {
    let holder = Node {
        flex_direction: FlexDirection::Column,
        flex_shrink: 0.0,
        row_gap: px(2),
        ..default()
    };
    list.spawn((holder, Pickable::IGNORE))
        .with_children(|held| {
            let top = Node {
                align_items: AlignItems::Center,
                ..default()
            };
            held.spawn((top, Pickable::IGNORE)).with_children(|top| {
                let name = Node {
                    width: px(NAME),
                    flex_shrink: 0.0,
                    overflow: Overflow::clip_x(),
                    ..default()
                };
                top.spawn((name, Pickable::IGNORE))
                    .with_children(|name| match row.besieged {
                        true => _ = name.spawn(coloured(row.name.clone(), Font::Small, BESIEGED)),
                        false => _ = name.spawn(label(row.name.clone(), Font::Small, Ink::Body)),
                    });
                let figures = Node {
                    align_items: AlignItems::Center,
                    column_gap: px(6),
                    ..default()
                };
                let status = Status::Building(row.centre.building);
                top.spawn((figures, EconomyLine::default(), status, Pickable::IGNORE));
            });
            let line = Node {
                width: px(ALONG.width),
                height: px(LINE),
                ..default()
            };
            held.spawn((ui::backed(Surface::Track, line), Pickable::IGNORE))
                .with_children(|line| {
                    let centre = Some(&row.centre);
                    let tint = row.besieged.then_some(BESIEGED);
                    place(line, ALONG.border, (Part::Centre(r), centre), tint, shows);
                    for (i, held) in row.places.iter().enumerate() {
                        let across = ALONG.structure(i, 1.0);
                        place(
                            line,
                            across,
                            (Part::Place(r, i), held.as_ref()),
                            None,
                            shows,
                        );
                    }
                });
        });
}

/// A place `across` the line: its structure's picture, or blank.
fn place(
    line: &mut ChildSpawnerCommands,
    across: f32,
    (part, held): (Part, Option<&Structure>),
    tint: Option<Color>,
    shows: &mut Shows,
) {
    let node = Node {
        position_type: PositionType::Absolute,
        left: px(across),
        top: px((LINE - ALONG.place) / 2.0),
        width: px(ALONG.place),
        height: px(ALONG.place),
        padding: UiRect::all(px(INSET)),
        ..default()
    };
    let mut card = line.spawn(framed(node));
    shows.hook_structure(&mut card, part, held);
    let Some(s) = held else {
        return;
    };
    let mut picture = picture_node(shows.picture(s.template.as_str()));
    let fill = Node {
        width: percent(100),
        height: percent(100),
        ..default()
    };
    card.with_children(|card| {
        // A tint and a shade both set the picture's colour.
        match tint {
            Some(tint) => {
                picture.color = tint;
                card.spawn((fill, picture, Pickable::IGNORE));
            }
            None => {
                let shade = match s.going_up {
                    true => Shade::Dimmed,
                    false => Shade::Full,
                };
                card.spawn((fill, picture, shade, Pickable::IGNORE));
            }
        }
    });
}
