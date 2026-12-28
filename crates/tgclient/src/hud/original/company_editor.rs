//! The company editor as the original draws it, from its layout's
//! `GameOrganizationEditor` at its own rect
//! ([recruiting#editor-on-screen]). What it shows, and what each part does,
//! is [`company_editor`]'s.
//!
//! [recruiting#editor-on-screen]: ../../../../../docs/spec/recruiting.toml

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use tgdata::widgets::{Rect, Widget};

use super::laid::{self, Kit, Laid, Pushed};
use super::{Drawing, moved, tips, windows};
use crate::Loaded;
use crate::company_editor::{
    self, Candidate, Candidates, Editor, Filling, Listed, Model, Open, Panel, Placed,
    RecruitButton, Shell, UnitIcon, WIDGET,
};
use crate::intent::{Asks, LeftOnly};

/// The editor's layout, read as the interface goes up.
#[derive(Resource)]
pub(super) struct Look(Widget);

pub(super) fn read(mut commands: Commands, loaded: Res<Loaded>) {
    let widgets = loaded.game.game_widgets();
    if let Some(widget) = widgets.iter().find(|w| w.name == WIDGET).cloned() {
        commands.insert_resource(Look(widget));
    }
}

/// Forgets the editor's layout as the original's interface comes down.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}

/// Puts up the editor's frame, its buttons and its panels, for [`fill`] to
/// fill.
pub(super) fn frame(
    mut commands: Commands,
    look: Res<Look>,
    editor: Res<Editor>,
    mut drawing: Drawing,
    shells: Query<(Entity, &Shell)>,
) {
    let open = editor.0.as_ref();
    let missing = company_editor::clear_away(&mut commands, open, &shells);
    let Some(open) = open.filter(|_| missing) else {
        return;
    };
    drawing.draw(|kit| put_up(&mut commands, &look.0, open, kit));
}

fn put_up(commands: &mut Commands, widget: &Widget, open: &Open, kit: &mut Kit) {
    let stage = windows::window(commands, widget, Display::default(), kit)
        .insert((open.shape(), GlobalZIndex(crate::ui::layer::HUD_TOP)))
        .id();
    let at = widget.bounds(Rect::SCREEN);
    let number = |key: &str| widget.fields.number::<f32>(key).unwrap_or(0.0);
    let mut down = number("definition_panel_primary_vertical_offset");
    for panel in &open.panels {
        let Some(slot) = widget.child(&panel.widget()) else {
            continue;
        };
        let placed = slot.bounds(at);
        let placed = moved(placed, 0.0, down);
        down += placed.height() + number("definition_panel_vertical_offset");
        position(commands, stage, (slot, placed), panel, kit);
    }
    if let Some(panel) = widget.child("ToolTipPanel") {
        tips::drafts(commands, stage, (panel, at), kit);
    }
    for (name, id, asks) in [
        ("RecruitButton", "editor.recruit", company_editor::RECRUIT),
        ("SaveToFavoritesButton", "editor.save", company_editor::SAVE),
        ("CancelButton", "editor.cancel", company_editor::CLOSE),
    ] {
        let Some(button) = widget.child(name) else {
            continue;
        };
        let mut button = laid::button(commands, stage, (button, at), id, false, kit);
        button.insert(Asks::new(asks));
        if asks == company_editor::RECRUIT {
            button.insert(RecruitButton);
        }
    }
}

/// The rectangle as big as `at` that what's in it is placed in.
fn own(at: Rect) -> Rect {
    moved(at, -at.left, -at.top)
}

/// Puts up `panel`, laid out by `widget` over `at`: its border, its name
/// and its clear button, with places for the rest.
fn position(
    commands: &mut Commands,
    stage: Entity,
    (widget, at): (&Widget, Rect),
    panel: &Panel,
    kit: &mut Kit,
) {
    let within = own(at);
    let place = Laid::over(at, Vec2::ZERO);
    let node = (place, Node::default(), Hovered::default(), ChildOf(stage));
    let holder = commands.spawn(node).id();
    if let Some(view) = &widget.view {
        laid::lit(commands, holder, view, within, kit);
    }
    if let Some(label) = widget.child("Label")
        && let Some(part) = label.label_part()
    {
        let at = part.bounds.place(label.bounds(within));
        let words = panel.name.clone();
        laid::label(
            commands,
            holder,
            Laid::over(at, Vec2::ZERO),
            part,
            words,
            kit,
        );
    }
    if let Some(clear) = widget.child("ButtonClear").filter(|_| !panel.required) {
        let id = panel.part("clear");
        let mut button = laid::button(commands, holder, (clear, within), &id, false, kit);
        let button = button.insert(Asks::new(panel.clear())).id();
        if let Some(client) = clear.child("Client")
            && let Some(view) = &client.view
        {
            let at = client.bounds(own(clear.bounds(within)));
            let place = (Laid::over(at, Vec2::ZERO), Pushed::on(clear, at));
            let node = (place, Node::default(), Pickable::IGNORE, ChildOf(button));
            let cross = commands.spawn(node).id();
            for child in &view.children {
                laid::elements(commands, cross, child, view.bounds.place(own(at)), kit);
            }
        }
    }
    let slot = panel.slot;
    if let Some(list) = widget.child("CandidateElementPanel") {
        let place = Laid::over(list.bounds(within), Vec2::ZERO);
        let candidates = Candidates { slot, shown: None };
        let node = (Node::default(), Hovered::default(), ChildOf(holder));
        commands.spawn((candidates, place, node));
    }
    if let Some(definition) = widget.child("DefinitionElementPanel") {
        let place = Laid::over(definition.bounds(within), Vec2::ZERO);
        let filling = Filling { slot, shown: None };
        commands.spawn((filling, place, Node::default(), ChildOf(holder)));
    }
}

/// Draws the candidates and the placed units that have changed.
pub(super) fn fill(
    mut commands: Commands,
    look: Res<Look>,
    editor: Res<Editor>,
    mut drawing: Drawing,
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
        if list.shown.as_ref() == Some(&showing) {
            continue;
        }
        commands.entity(entity).despawn_children();
        if let Some(widget) = part(&look.0, panel, "CandidateElementPanel") {
            drawing.draw(|kit| {
                candidates(&mut commands, entity, widget, panel, &showing, kit);
            });
        }
        list.shown = Some(showing);
    }
    for (entity, mut filling) in &mut fillings {
        let Some(panel) = panel(filling.slot) else {
            continue;
        };
        let unit = open.placed(panel).cloned();
        if filling.shown.as_ref() == Some(&unit) {
            continue;
        }
        commands.entity(entity).despawn_children();
        if let (Some(unit), Some(widget)) = (&unit, part(&look.0, panel, "DefinitionElementPanel"))
        {
            drawing.draw(|kit| placed(&mut commands, entity, widget, panel, unit, kit));
        }
        filling.shown = Some(unit);
    }
}

/// The part of `panel`'s widget called `name`.
fn part<'w>(editor: &'w Widget, panel: &Panel, name: &str) -> Option<&'w Widget> {
    editor.child(&panel.widget())?.child(name)
}

/// How far apart `of` things `size` long are, spread to both ends of
/// `room`.
fn apart(of: usize, size: f32, room: f32) -> f32 {
    match of {
        0 | 1 => 0.0,
        _ => (room - size) / (of - 1) as f32,
    }
}

/// Draws the candidates in `list` and the arrows that scroll them.
fn candidates(
    commands: &mut Commands,
    parent: Entity,
    widget: &Widget,
    panel: &Panel,
    (listed, pages): &(Vec<Listed>, [bool; 2]),
    kit: &mut Kit,
) {
    let area = own(widget.bounds(Rect::SCREEN));
    let arrows = ["ButtonScrollUp", "ButtonScrollDown"].map(|name| widget.child(name));
    let arrow = arrows[0].map_or(0.0, |a| a.bounds(area).width());
    let gap = widget.fields.number::<f32>("separation_buttons_scroll");
    let room = area.width() - arrow - gap.unwrap_or(0.0);
    let columns = panel.places.columns();
    if let Some(button) = widget.child("CandidateButton") {
        let size = own(button.bounds(area));
        let across = apart(columns[0] + columns[1], size.width(), room);
        let down = apart(panel.places.lines, size.height(), area.height());
        for candidate in listed {
            let Listed { unit, offered, .. } = candidate;
            let (x, y) = (candidate.column as f32, candidate.row as f32);
            let at = moved(size, x * across, y * down);
            let id = commands
                .spawn((
                    Laid::over(at, Vec2::ZERO),
                    Node::default(),
                    Button,
                    Hovered::default(),
                    crate::ui::called(panel.part(unit.as_str())),
                    Asks::new(panel.place(unit)),
                    LeftOnly,
                    Candidate {
                        unit: unit.clone(),
                        offered: *offered,
                    },
                    ChildOf(parent),
                ))
                .id();
            picture(commands, id, (button, size), unit, !offered, kit);
        }
        if columns[0] > 0
            && let Some(divider) = widget.child("BuilderDivider")
            && let Some(image) =
                (divider.parts.first()).and_then(|p| kit.pictures.sized(p.texture.as_deref()?))
        {
            let line = divider.bounds(area);
            // Halfway across the gap after the builders.
            let x = (columns[0] - 1) as f32 * across + (size.width() + across) / 2.0;
            commands.spawn((
                Laid::over(moved(line, x - line.left, 0.0), Vec2::ZERO),
                Node::default(),
                ImageNode::new(image.0).with_mode(NodeImageMode::Stretch),
                Pickable::IGNORE,
                ChildOf(parent),
            ));
        }
    }
    for (n, arrow) in arrows.into_iter().enumerate() {
        let Some(arrow) = arrow.filter(|_| pages[n]) else {
            continue;
        };
        // Flush with the right.
        let at = arrow.bounds(area);
        let right = moved(area, area.width() - at.right, 0.0);
        let id = panel.part(["up", "down"][n]);
        let mut button = laid::button(commands, parent, (arrow, right), &id, false, kit);
        button.insert(Asks::new(panel.scroll(n == 1)));
    }
}

/// Draws `button`'s frame, `at` its own corner, and `unit`'s icon in it.
fn picture(
    commands: &mut Commands,
    parent: Entity,
    (button, at): (&Widget, Rect),
    unit: &tgdata::Id,
    grey: bool,
    kit: &mut Kit,
) {
    if let Some(view) = &button.view {
        laid::lit(commands, parent, view, at, kit);
    }
    let icon = button.child("Decal").map_or(at, |decal| decal.bounds(at));
    commands.spawn((
        UnitIcon {
            unit: unit.clone(),
            grey,
        },
        ImageNode::default().with_mode(NodeImageMode::Stretch),
        Laid::over(icon, Vec2::ZERO),
        Pushed::on(button, icon),
        Node::default(),
        ChildOf(parent),
    ));
}

/// Draws the `unit` placed in `panel` ([recruiting#editor-placed-picture]).
///
/// [recruiting#editor-placed-picture]: ../../../../../docs/spec/recruiting.toml
fn placed(
    commands: &mut Commands,
    parent: Entity,
    widget: &Widget,
    panel: &Panel,
    unit: &tgdata::Id,
    kit: &mut Kit,
) {
    let area = own(widget.bounds(Rect::SCREEN));
    let button = |commands: &mut Commands, at: Rect| {
        let place = (Laid::over(at, Vec2::ZERO), Node::default());
        let press = (Button, Hovered::default(), LeftOnly, Placed(panel.slot));
        commands.spawn((place, press, ChildOf(parent))).id()
    };
    if panel.primary {
        let Some(model) = widget.child("ButtonModel") else {
            return;
        };
        let at = model.bounds(area);
        let id = button(commands, at);
        let within = model.child("Model").map_or(own(at), |m| m.bounds(own(at)));
        commands
            .entity(id)
            .insert(crate::ui::called(panel.part("placed")));
        commands.spawn((
            Laid::over(within, Vec2::ZERO),
            Node::default(),
            BackgroundColor(Color::BLACK),
            Pickable::IGNORE,
            ChildOf(id),
        ));
        commands.spawn((
            Model,
            Laid::over(within, Vec2::ZERO),
            Node::default(),
            ChildOf(id),
        ));
        return;
    }
    let Some(decal) = widget.child("ButtonDecal") else {
        return;
    };
    let size = own(decal.bounds(area));
    let lines = widget.fields.number::<usize>("lines").unwrap_or(1).max(1);
    let columns = panel.number.div_ceil(lines);
    let across = apart(columns, size.width(), area.width());
    let down = apart(lines, size.height(), area.height());
    for n in 0..panel.number {
        let (x, y) = ((n % columns) as f32, (n / columns) as f32);
        let id = button(commands, moved(size, x * across, y * down));
        if n == 0 {
            commands
                .entity(id)
                .insert(crate::ui::called(panel.part("placed")));
        }
        picture(commands, id, (decal, size), unit, false, kit);
    }
}
