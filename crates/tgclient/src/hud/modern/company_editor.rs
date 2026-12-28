//! The company editor in our interface: a window over the match with a row
//! for each position of the design, and what the design comes to beside
//! them. What it shows, and what each part does, is [`company_editor`]'s.

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui_widgets::Button;
use tgdata::Id;

use super::actions::{GAP, PAD, write};
use crate::actions::{Said, Tip};
use crate::company_editor::{
    self, Candidate, Candidates, Drafted, Editor, Filling, Listed, Looks, Model, Open, Panel,
    Placed, RecruitButton, Shell, UnitIcon,
};
use crate::intent::{Asks, LeftOnly};
use crate::ui::{self, Blocks, Edge, Font, Ink, Shade, Surface, label};

/// The size of a unit's button, of the primary position's model, and of
/// the box beside the panels: small enough for the window to end above the
/// favourites, which designs are saved to.
const UNIT: Vec2 = Vec2::new(36.0, 38.0);
const MODEL: Vec2 = Vec2::new(78.0, 78.0);
const BESIDE: f32 = 280.0;
/// How wide the arrows are, and the clear button.
const ARROWS: f32 = 24.0;
/// How far below the window's top it hangs, clear of what's along there.
const TOP: f32 = 56.0;

/// The box saying what the design comes to, or what's under the pointer,
/// and what it says.
#[derive(Component, Default)]
pub(crate) struct Sheet(Option<Tip>);

/// Puts up the editor's window, for [`fill`] to fill.
pub(crate) fn frame(
    mut commands: Commands,
    looks: Res<Looks>,
    editor: Res<Editor>,
    shells: Query<(Entity, &Shell)>,
) {
    let open = editor.0.as_ref();
    let missing = company_editor::clear_away(&mut commands, open, &shells);
    let Some(open) = open.filter(|_| missing) else {
        return;
    };
    commands
        .spawn((
            open.shape(),
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                right: px(0),
                top: px(TOP),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Pickable::IGNORE,
            GlobalZIndex(ui::layer::HUD_TOP),
            DespawnOnExit(super::DRAWN),
        ))
        .with_children(|root| {
            let window = ui::panel(
                Surface::Hud,
                Node {
                    column_gap: px(PAD * 2.0),
                    padding: UiRect::all(px(PAD * 2.0)),
                    ..default()
                },
            );
            root.spawn((Blocks, RelativeCursorPosition::default(), window))
                .with_children(|window| {
                    window.spawn(column(PAD)).with_children(|panels| {
                        for panel in &open.panels {
                            position(panels, panel);
                        }
                    });
                    beside(window, &looks);
                });
        });
}

fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    }
}

/// The box for what the design comes to, over the editor's own buttons.
fn beside(window: &mut ChildSpawnerCommands, looks: &Looks) {
    let node = Node {
        width: px(BESIDE),
        ..column(PAD)
    };
    window.spawn(node).with_children(|beside| {
        let sheet = Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            padding: UiRect::all(px(PAD)),
            overflow: Overflow::clip(),
            ..column(GAP)
        };
        beside.spawn((Sheet::default(), ui::panel(Surface::Slot, sheet)));
        for (words, id, asks) in [
            (&looks.recruit, "editor.recruit", company_editor::RECRUIT),
            (&looks.save, "editor.save", company_editor::SAVE),
            (&looks.cancel, "editor.cancel", company_editor::CLOSE),
        ] {
            let button = ui::button(words.clone(), Font::Small);
            let mut button = beside.spawn((button, ui::called(id), Asks::new(asks)));
            if asks == company_editor::RECRUIT {
                button.insert(RecruitButton);
            }
        }
    });
}

/// The row for a position: its name over its candidates, then what's in it.
fn position(panels: &mut ChildSpawnerCommands, panel: &Panel) {
    let slot = panel.slot;
    let [builders, others] = panel.places.columns();
    let lines = panel.places.lines as f32;
    let columns = (builders + others) as f32;
    panels.spawn(column(GAP)).with_children(|row| {
        row.spawn(label(panel.name.clone(), Font::Small, Ink::Help));
        let node = Node {
            column_gap: px(PAD),
            align_items: AlignItems::Center,
            ..default()
        };
        row.spawn(node).with_children(|row| {
            let list = Node {
                width: px(columns * (UNIT.x + GAP) + GAP + ARROWS),
                height: px(lines * (UNIT.y + GAP) - GAP),
                ..default()
            };
            let candidates = Candidates { slot, shown: None };
            row.spawn((candidates, Hovered::default(), list));
            let placed = Node {
                width: px(MODEL.x),
                min_height: px(UNIT.y),
                flex_wrap: FlexWrap::Wrap,
                justify_content: JustifyContent::Center,
                column_gap: px(GAP),
                row_gap: px(GAP),
                ..default()
            };
            row.spawn((Filling { slot, shown: None }, placed));
            let clear = Node {
                width: px(ARROWS),
                height: px(ARROWS),
                ..small()
            };
            if panel.required {
                row.spawn(clear);
                return;
            }
            row.spawn((
                ui::shaped_button("×", Font::Small, clear),
                ui::called(panel.part("clear")),
                Asks::new(panel.clear()),
            ));
        });
    });
}

/// A button with one mark on it.
fn small() -> Node {
    Node {
        justify_content: JustifyContent::Center,
        align_items: AlignItems::Center,
        ..default()
    }
}

/// Draws the candidates and the placed units that have changed.
pub(crate) fn fill(
    mut commands: Commands,
    editor: Res<Editor>,
    mut lists: Query<(Entity, &mut Candidates)>,
    mut fillings: Query<(Entity, &mut Filling)>,
) {
    let Some(open) = &editor.0 else {
        return;
    };
    let panel = |slot: usize| open.panels.iter().find(|p| p.slot == slot);
    for (entity, mut list) in &mut lists {
        let Some(panel) = panel(list.slot) else {
            continue;
        };
        let showing = (open.listed(panel), panel.pages());
        if list.shown.as_ref() != Some(&showing) {
            (commands.entity(entity).despawn_children())
                .with_children(|list| candidates(list, panel, &showing));
            list.shown = Some(showing);
        }
    }
    for (entity, mut filling) in &mut fillings {
        let Some(panel) = panel(filling.slot) else {
            continue;
        };
        let unit = open.placed(panel).cloned();
        if filling.shown.as_ref() != Some(&unit) {
            (commands.entity(entity).despawn_children())
                .with_children(|filling| placed(filling, open, panel));
            filling.shown = Some(unit);
        }
    }
}

/// A unit's button, `size` big, for its icon to be put in.
fn unit_button(node: Node, size: Vec2) -> impl Bundle {
    let node = Node {
        width: px(size.x),
        height: px(size.y),
        border: UiRect::all(px(2)),
        ..node
    };
    let press = (Button, Hovered::default(), LeftOnly);
    (node, press, Surface::Slot, Edge::Clear)
}

fn filling() -> Node {
    Node {
        width: percent(100),
        height: percent(100),
        ..default()
    }
}

fn icon(unit: &Id, grey: bool) -> impl Bundle {
    let unit = unit.clone();
    (UnitIcon { unit, grey }, Shade::Full, filling())
}

/// The candidates showing, builders apart from the rest, and the arrows
/// that scroll them.
fn candidates(
    list: &mut ChildSpawnerCommands,
    panel: &Panel,
    (listed, pages): &(Vec<Listed>, [bool; 2]),
) {
    let builders = panel.places.columns()[0];
    let step = UNIT + Vec2::splat(GAP);
    // The builders' columns stand apart by a gap more than the others do.
    let across = |column: usize| {
        let apart = if builders > 0 && column >= builders {
            GAP
        } else {
            0.0
        };
        column as f32 * step.x + apart
    };
    let at = |x: f32, y: f32| Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        ..default()
    };
    for candidate in listed {
        let Listed { unit, offered, .. } = candidate;
        let place = at(across(candidate.column), candidate.row as f32 * step.y);
        list.spawn((
            unit_button(place, UNIT),
            ui::called(panel.part(unit.as_str())),
            Asks::new(panel.place(unit)),
            Candidate {
                unit: unit.clone(),
                offered: *offered,
            },
        ))
        .with_children(|button| {
            button.spawn(icon(unit, !offered));
        });
    }
    if builders > 0 {
        let line = Node {
            width: px(1),
            height: percent(100),
            ..at(across(builders) - GAP, 0.0)
        };
        list.spawn((line, Surface::Track, Pickable::IGNORE));
    }
    for n in (0..2).filter(|&n| pages[n]) {
        // One line has room for both side by side at most.
        let single = panel.places.lines == 1;
        let (right, top) = match (single, n) {
            (true, 0) => (ARROWS, 0.0),
            (_, 0) => (0.0, 0.0),
            (true, _) => (0.0, 0.0),
            _ => (0.0, step.y),
        };
        let arrow = Node {
            position_type: PositionType::Absolute,
            right: px(right),
            top: px(top + (UNIT.y - ARROWS) / 2.0),
            width: px(ARROWS),
            height: px(ARROWS),
            ..small()
        };
        list.spawn((
            ui::shaped_button("›", Font::Small, arrow),
            // The font has no arrows up or down.
            UiTransform::from_rotation(Rot2::degrees([-90.0, 90.0][n])),
            ui::called(panel.part(["up", "down"][n])),
            Asks::new(panel.scroll(n == 1)),
        ));
    }
}

/// What's placed in `panel`: the primary position's model, or an icon for
/// each of the others' units.
fn placed(filling_in: &mut ChildSpawnerCommands, open: &Open, panel: &Panel) {
    let Some(unit) = open.placed(panel) else {
        return;
    };
    if panel.primary {
        let called = ui::called(panel.part("placed"));
        let button = (
            unit_button(Node::default(), MODEL),
            Placed(panel.slot),
            called,
        );
        filling_in.spawn(button).with_children(|button| {
            button.spawn((Model, filling()));
        });
        return;
    }
    for n in 0..panel.number {
        let button = (unit_button(Node::default(), UNIT), Placed(panel.slot));
        let mut button = filling_in.spawn(button);
        if n == 0 {
            button.insert(ui::called(panel.part("placed")));
        }
        button.with_children(|button| {
            button.spawn(icon(unit, false));
        });
    }
}

/// Lights the units' buttons under the pointer.
#[allow(clippy::type_complexity)]
pub(crate) fn light(
    mut buttons: Query<(&Hovered, &mut Edge), Or<(With<Candidate>, With<Placed>)>>,
) {
    for (hovered, mut edge) in &mut buttons {
        edge.set_if_neq(Edge::lit(false, hovered.get(), Edge::Clear));
    }
}

/// Says beside the panels what's under the pointer, or else what the design
/// comes to.
pub(crate) fn say(
    mut commands: Commands,
    said: Res<Said>,
    drafted: Res<Drafted>,
    mut sheets: Query<(Entity, &mut Sheet)>,
) {
    let tip = said.0.as_ref().or(drafted.0.as_ref());
    for (entity, mut sheet) in &mut sheets {
        if sheet.0.as_ref() == tip {
            continue;
        }
        let mut lines = commands.entity(entity);
        lines.despawn_children();
        if let Some(tip) = tip {
            lines.with_children(|lines| write(lines, tip));
        }
        sheet.0 = tip.cloned();
    }
}
