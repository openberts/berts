//! The world rules as the original draws them, in a panel of the dialog's
//! layout, as `docs/spec/scenario-map-dialog.toml` says.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::OverrideClip;
use data::RuleKind;
use data::widgets::{Bounds, Rect, Widget};

use super::{InList, Pick, RuleChoices, Sets, WorldRules};
use crate::components::{Control, Level};
use crate::drawn::{self, Draws, Reads};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Laid};
use crate::hud::original::widgets::{self, Opened};
use crate::ui::{Hint, Shown};

/// A line of the rules' panel, and the halves a rule goes in.
const LINE: &str = "WorldRuleSlot";
const HALVES: [&str; 2] = ["Left", "Right"];
/// How a rule is drawn, by what sets it.
const CHOICE: &str = "WorldRuleEnum";
const TYPED: &str = "WorldRuleFixed";
const SLID: &str = "WorldRuleSlider";

/// Where the rules are set, and how that's laid out.
#[derive(Component)]
pub(crate) struct Panel {
    panel: Widget,
    width: f32,
}

/// On what opens a rule's list, where that's drawn, apart from what scrolls,
/// under the dropdown at its place.
#[derive(Component)]
pub(crate) struct Lists {
    apart: Entity,
    dropdown: Widget,
    at: Rect,
}

/// The rule's list that's open, as drawn.
#[derive(Component)]
pub(crate) struct List;

/// Draws the frame `panel` of a dialog `within` it, for the rules to be
/// laid out in.
pub(crate) fn panel(
    commands: &mut Commands,
    stage: Entity,
    (panel, within): (&Widget, Rect),
    kit: &mut Kit,
) {
    laid::view(commands, stage, panel, within, kit);
    let at = panel.bounds(within);
    let column = laid::scrolling(commands, stage, panel, at, kit.pictures);
    commands.entity(column).insert(Panel {
        panel: panel.clone(),
        width: laid::items(panel, at).width(),
    });
}

/// Lays out what sets each rule as they're described, as many to a line as
/// the layout has places side by side.
pub(super) fn draw(
    mut commands: Commands,
    choices: Single<&RuleChoices>,
    panel: Single<(Entity, &Panel)>,
    world_rules: Res<WorldRules>,
    controls: Query<(Entity, &Sets, &Control, Option<&Level>)>,
    mut drawn: Local<Option<(Entity, u32)>>,
    mut drawing: Drawing,
) {
    let (column, &Panel { ref panel, width }) = *panel;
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
    let at = line.bounds(Rect {
        bottom: Rect::SCREEN.bottom,
        ..Rect::sized(width, 0.0)
    });
    let halves = side_by_side(
        HALVES
            .iter()
            .filter_map(|h| Some(line.child(h)?.bounds(at))),
    );
    if halves.is_empty() {
        return;
    }
    drawing.draw(|kit| {
        for pair in offered.chunks(halves.len()) {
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
            for ((rule, control), &half) in pair.iter().zip(&halves) {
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

/// Those of a line's `places` that start clear of the one before: a layout
/// that has the first take the whole line has a rule to a line.
fn side_by_side(places: impl Iterator<Item = Rect>) -> Vec<Rect> {
    let mut clear: Vec<Rect> = Vec::new();
    for place in places {
        if clear.last().is_none_or(|last| place.left >= last.right) {
            clear.push(place);
        }
    }
    clear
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
            let field = super::number_box(&said.words, *max);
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
pub(super) fn lists(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_whose_first_place_takes_it_all_holds_one_rule() {
        let place = |left, right| Rect {
            left,
            right,
            ..Rect::sized(0.0, 30.0)
        };
        let [first, second] = [place(0.0, 50.0), place(50.0, 100.0)];
        assert_eq!(side_by_side([first, second].into_iter()).len(), 2);
        let whole = place(0.0, 100.0);
        assert_eq!(side_by_side([whole, second].into_iter()), [whole]);
    }
}
