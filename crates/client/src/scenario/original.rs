//! The scenario map dialog as the original draws it, from its layout's
//! `StagingFileDialog`, as `docs/spec/scenario-map-dialog.toml` says.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::OverrideClip;
use data::RuleKind;
use data::widgets::{Bounds, Rect, ViewElement, Widget};

use super::{CANCEL, LOAD, MapPick, Picking, Undrawn};
use crate::Data;
use crate::components::{Control, Described, Level};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Laid};
use crate::hud::original::list_box::ListBox;
use crate::hud::original::widgets::{self, List, Opened};
use crate::rules::{self, InList, Pick, RuleChoices, Sets, WorldRules};
use crate::ui::{self, Chosen, Hint, Shown};

const FILE: &str = "UI/Shared/staging_file_dialog.tgi";
const DIALOG: &str = "StagingFileDialog";
const LIST_PANEL: &str = "SelectPanel";
const LIST: &str = "SelectListBox";
const ABOUT_PANEL: &str = "MapPreviewPanel";
const ABOUT: &str = "MapPreviewLabel";
const RULES: &str = "WorldRulesPanel";
/// A line of the rules' panel, and the halves a rule goes in.
const LINE: &str = "WorldRuleSlot";
const HALVES: [&str; 2] = ["Left", "Right"];
/// How a rule is drawn, by what sets it.
const CHOICE: &str = "WorldRuleEnum";
const TYPED: &str = "WorldRuleFixed";
const SLID: &str = "WorldRuleSlider";

/// How far across the description its values start
/// ([scenario-map-dialog#description-look]).
///
/// [scenario-map-dialog#description-look]: ../../../../docs/spec/scenario-map-dialog.toml
const TAB: f32 = 115.0;

/// Where the picked map is described, how it's lettered and how wide it is.
#[derive(Component)]
pub(super) struct About {
    label: ViewElement,
    width: f32,
}

/// Where the rules are set, and how that's laid out.
#[derive(Component)]
pub(super) struct Rules {
    panel: Widget,
    width: f32,
}

/// On what opens a rule's list, where that's drawn, apart from what scrolls,
/// under the dropdown at its place.
#[derive(Component)]
pub(super) struct Lists {
    apart: Entity,
    dropdown: Widget,
    at: Rect,
}

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<Entity, Undrawn>,
    maps: Query<&Chosen, With<MapPick>>,
    described: Described,
    mut drawing: Drawing,
) {
    let Ok(root) = dialogs.single() else {
        return;
    };
    let commands = &mut commands;
    drawing.draw(|kit| {
        let mut widgets = kit.game().menu_widgets(FILE).into_iter();
        let Some(dialog) = widgets.find(|w| w.name == DIALOG) else {
            warn!("{FILE}: has no {DIALOG}");
            return;
        };
        // The lobby isn't darkened behind it.
        let window = (Picture, laid::window(Color::NONE), ChildOf(root));
        let window = commands.spawn(window).id();
        commands.entity(root).insert((Drawn, ui::Surface::Clear));
        let stage = laid::stage(commands, window);
        let at = dialog.bounds(Rect::SCREEN);
        laid::view(commands, stage, &dialog, Rect::SCREEN, kit);
        let parts = described.controls(root);
        if let Some(panel) = dialog.child(LIST_PANEL) {
            laid::view(commands, stage, panel, at, kit);
            let maps: Vec<_> = (parts.iter())
                .filter_map(|part| Some((part, maps.get(part.entity).ok()?.0)))
                .collect();
            let size = (maps.len(), maps.iter().position(|(_, chosen)| *chosen));
            if let Some(list) = panel.child(LIST) {
                let list = ListBox::draw(commands, stage, (list, panel.bounds(at)), size, kit);
                for (part, _) in maps {
                    let mut row = list.row(commands, &part.control.words, Color::WHITE, kit);
                    drawn::draws(&mut row, part.entity);
                }
            }
        }
        if let Some(panel) = dialog.child(ABOUT_PANEL) {
            laid::view(commands, stage, panel, at, kit);
            let panel_at = panel.bounds(at);
            let column = laid::scrolling(commands, stage, panel, panel_at, kit.pictures);
            if let Some(label) = panel.find(ABOUT).and_then(Widget::label_part) {
                commands.entity(column).insert(About {
                    label: label.clone(),
                    width: laid::items(panel, panel_at).width(),
                });
            }
        }
        if let Some(panel) = dialog.child(RULES) {
            laid::view(commands, stage, panel, at, kit);
            let panel_at = panel.bounds(at);
            let column = laid::scrolling(commands, stage, panel, panel_at, kit.pictures);
            commands.entity(column).insert(Rules {
                panel: panel.clone(),
                width: laid::items(panel, panel_at).width(),
            });
        }
        for (name, id) in [("SelectButton", LOAD), ("CancelButton", CANCEL)] {
            let part = parts.iter().find(|p| p.control.id == id);
            if let (Some(button), Some(part)) = (dialog.child(name), part) {
                let said = Some(part.control.words.as_str());
                let button = (button, at);
                let mut button = laid::saying(commands, stage, button, id, false, said, kit);
                drawn::draws(&mut button, part.entity);
            }
        }
    });
}

/// Describes the picked map: its title, then each label and its value at a
/// tab, the sides, and what the map says of itself.
pub(super) fn details(
    mut commands: Commands,
    picking: Single<Ref<Picking>>,
    about: Single<(Entity, Ref<About>)>,
    gem: Res<ui::Gem>,
    data: Res<Data>,
    mut drawing: Drawing,
) {
    let (column, about) = &*about;
    if !picking.is_changed() && !about.is_added() {
        return;
    }
    let column = *column;
    let commands = &mut commands;
    commands.entity(column).despawn_children();
    let shown = picking.shown(&data.0);
    let part = &about.label;
    let wide = |width: f32| Laid {
        width: Some(width),
        ..default()
    };
    let whole = wide(about.width);
    let line = |commands: &mut Commands, align_items: AlignItems| {
        let node = Node {
            align_items,
            flex_shrink: 0.0,
            ..default()
        };
        commands
            .spawn((whole, node, Pickable::IGNORE, ChildOf(column)))
            .id()
    };
    drawing.draw(|kit| {
        // A space, as an empty line would take no height.
        let blank = |commands: &mut Commands, kit: &mut Kit| {
            laid::label(commands, column, whole, part, " ".into(), kit);
        };
        laid::label(commands, column, whole, part, shown.title, kit);
        for (what, value) in shown.lines {
            let line = line(commands, AlignItems::Start);
            laid::label(commands, line, wide(TAB), part, what, kit);
            laid::label(commands, line, wide(about.width - TAB), part, value, kit);
        }
        blank(commands, kit);
        for player in shown.players {
            let line = line(commands, AlignItems::Center);
            if let Some(gem) = &gem.0 {
                let colour = Color::srgb_from_array(player.rgb);
                widgets::glyph(commands, line, gem.clone(), colour, kit);
            }
            let name = format!(" {}", player.name);
            laid::label(commands, line, Laid::default(), part, name, kit);
        }
        blank(commands, kit);
        laid::label(commands, column, whole, part, shown.story, kit);
    });
}

/// Lays out what sets each rule, two to a line, as they're described.
pub(super) fn rules(
    mut commands: Commands,
    choices: Single<&RuleChoices>,
    rules: Single<(Entity, &Rules)>,
    world_rules: Res<WorldRules>,
    controls: Query<(Entity, &Sets, &Control, Option<&Level>)>,
    mut drawn: Local<Option<(Entity, u32)>>,
    mut drawing: Drawing,
) {
    let (column, &Rules { ref panel, width }) = *rules;
    let now = Some((column, choices.started()));
    if *drawn == now {
        return;
    }
    *drawn = now;
    let commands = &mut commands;
    commands.entity(column).despawn_children();
    let Some(line) = panel.child(LINE) else {
        return;
    };
    let offered: Vec<_> = (world_rules.iter())
        .filter_map(|rule| Some((rule, controls.iter().find(|(_, s, ..)| s.0 == rule.id)?)))
        .collect();
    drawing.draw(|kit| {
        for pair in offered.chunks(HALVES.len()) {
            let at = line.bounds(Rect {
                bottom: Rect::SCREEN.bottom,
                ..Rect::sized(width, 0.0)
            });
            let over = Laid {
                width: Some(at.width()),
                height: Some(at.height()),
                ..default()
            };
            let node = Node {
                flex_shrink: 0.0,
                ..default()
            };
            let row = commands.spawn((over, node, ChildOf(column))).id();
            for ((rule, control), half) in pair.iter().zip(HALVES) {
                let Some(half) = line.child(half).map(|h| h.bounds(at)) else {
                    continue;
                };
                let half_node = (Laid::over(half, Vec2::ZERO), Node::default(), ChildOf(row));
                let mut cell = commands.spawn(half_node);
                if let Some(said) = &rule.description {
                    cell.insert(Hint(said.clone()));
                }
                let cell = cell.id();
                let name = match rule.kind {
                    RuleKind::Choice(_) => CHOICE,
                    RuleKind::Typed { .. } => TYPED,
                    RuleKind::Slid { .. } => SLID,
                };
                if let Some(widget) = panel.child(name) {
                    let at = widget.bounds(half.own());
                    if let Some(name) = widget.child("Name")
                        && let Some(part) = name.label_part()
                    {
                        let at = part.bounds.place(name.bounds(at));
                        laid::one_line(commands, cell, at, part, &rule.name, kit);
                    }
                    set(commands, cell, (widget, at), &rule.kind, *control, kit);
                }
            }
        }
    });
}

/// Draws what sets a rule of `kind`, among what `widget` holds.
fn set(
    commands: &mut Commands,
    cell: Entity,
    (widget, within): (&Widget, Rect),
    kind: &RuleKind,
    (control, _, said, level): (Entity, &Sets, &Control, Option<&Level>),
    kit: &mut Kit,
) {
    match kind {
        RuleKind::Choice(_) => {
            let Some(dropdown) = widget.child("Dropdown") else {
                return;
            };
            let at = dropdown.bounds(within);
            // Kept out of what scrolls, which would scroll to show it all.
            let none = Laid::over(Rect::sized(0.0, 0.0), Vec2::ZERO);
            let apart = Node {
                overflow: Overflow::clip(),
                ..default()
            };
            let apart = (none, apart, Pickable::IGNORE, ChildOf(cell));
            let apart = commands.spawn(apart).id();
            let (opener, words) = widgets::dropdown(commands, cell, (dropdown, at), kit);
            if let Some([_, text]) = words {
                commands.entity(text).insert(Reads::Words(control));
            }
            let mut opener = commands.entity(opener);
            let lists = Lists {
                apart,
                dropdown: dropdown.clone(),
                at,
            };
            opener.insert((InList, lists));
            drawn::draws(&mut opener, control);
        }
        RuleKind::Typed { max } => {
            let Some(typed) = widget.child("Editbox") else {
                return;
            };
            // Over all of where it goes, as that's worked out already.
            let at = typed.bounds(within);
            let mut typed = typed.clone();
            if let Some(view) = &mut typed.view {
                view.bounds = Bounds::default();
            }
            let field = rules::number_box(&said.words, *max);
            widgets::edit_box(commands, cell, (&typed, at), field, kit).insert(Draws(control));
        }
        RuleKind::Slid { .. } => {
            if let (Some(slider), Some(level)) = (widget.child("RangeSlider"), level) {
                let at = slider.bounds(within);
                widgets::slider(
                    commands,
                    cell,
                    (slider, at),
                    (control, level, &Default::default()),
                    kit,
                );
            }
        }
    }
}

/// Draws the open list under what opened it, and takes it down as it
/// closes.
pub(super) fn list(
    mut commands: Commands,
    choices: Single<Ref<RuleChoices>>,
    mut openers: Query<(Ref<Lists>, &Draws, &mut Opened)>,
    sets: Query<&Sets>,
    picks: Query<(Entity, &Control), With<Pick>>,
    drawn: Query<Entity, With<List>>,
    mut drawing: Drawing,
) {
    if !choices.is_changed() && !openers.iter().any(|(lists, ..)| lists.is_added()) {
        return;
    }
    for list in &drawn {
        commands.entity(list).despawn();
    }
    let offered: Vec<(Entity, Shown)> = (picks.iter())
        .map(|(pick, control)| (pick, control.words.as_str().into()))
        .collect();
    for (lists, of, mut opened) in &mut openers {
        let up = choices.open().is_some() && choices.open() == sets.get(of.0).ok().map(|s| &s.0);
        opened.set_if_neq(Opened(up));
        if !up {
            continue;
        }
        let under = (&lists.dropdown, lists.at);
        let list = drawing.draw(|kit| {
            widgets::list(
                &mut commands,
                lists.apart,
                under,
                (&offered, 0),
                InList,
                kit,
            )
        });
        if let Some(list) = list.flatten() {
            // Its scroll bar is over what's under its rows, so the whole of
            // it tells whether the pointer's on it.
            let whole = (InList, Hovered::default());
            commands.entity(list).insert((List, OverrideClip, whole));
        }
    }
}
