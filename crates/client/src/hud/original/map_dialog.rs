//! What the lobby's Scenario Map and Random Map dialogs have in common as
//! the original draws them: a list to pick from, a description of what's
//! picked, the world rules and two buttons
//! ([scenario-map-dialog](../../../../../docs/spec/scenario-map-dialog.toml)).

use bevy::prelude::*;
use data::widgets::{Rect, ViewElement, Widget};

use super::laid::{self, Kit, Laid};
use super::list_box::ListBox;
use super::widgets;
use crate::components::{Described, Part};
use crate::drawn::{self, Drawn, Picture};
use crate::rules;
use crate::saves::Shown;
use crate::ui;

const LIST_PANEL: &str = "SelectPanel";
const LIST: &str = "SelectListBox";
const ABOUT_PANEL: &str = "MapPreviewPanel";
const ABOUT: &str = "MapPreviewLabel";
const RULES: &str = "WorldRulesPanel";
const BUTTONS: [&str; 2] = ["SelectButton", "CancelButton"];

/// How far across the description its values start.
const TAB: f32 = 115.0;

/// Where the picked map is described, how it's lettered and how wide it is.
#[derive(Component)]
pub(crate) struct About {
    label: ViewElement,
    width: f32,
}

/// A dialog that's been drawn, for the rest of it to be added to.
pub(crate) struct Placed {
    pub stage: Entity,
    pub dialog: Widget,
    /// Where it goes on the screen.
    pub at: Rect,
}

/// Draws the dialog described on `root` as `name` in the layout `file`: the
/// list of the controls that `picked` says are picked or not, where what's
/// picked is described and the rules set, and the `buttons`, the one that
/// accepts first.
pub(crate) fn draw(
    commands: &mut Commands,
    (root, described): (Entity, &Described),
    (file, name): (&str, &str),
    picked: impl Fn(Entity) -> Option<bool>,
    buttons: [&str; 2],
    kit: &mut Kit,
) -> Option<Placed> {
    let mut widgets = kit.game().menu_widgets(file).into_iter();
    let Some(dialog) = widgets.find(|w| w.name == name) else {
        warn!("{file}: has no {name}");
        return None;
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
        let picks: Vec<_> = (parts.iter())
            .filter_map(|&part| Some((part, picked(part.entity)?)))
            .collect();
        list(commands, stage, (panel, at), &picks, kit);
    }
    if let Some(panel) = dialog.child(ABOUT_PANEL) {
        about(commands, stage, (panel, at), kit);
    }
    if let Some(panel) = dialog.child(RULES) {
        rules::original::panel(commands, stage, (panel, at), kit);
    }
    for (name, id) in BUTTONS.into_iter().zip(buttons) {
        let part = parts.iter().find(|p| p.control.id == id);
        if let (Some(button), Some(part)) = (dialog.child(name), part) {
            let said = Some(part.control.words.as_str());
            let button = (button, at);
            let mut button = laid::saying(commands, stage, button, id, false, said, kit);
            drawn::draws(&mut button, part.entity);
        }
    }
    Some(Placed { stage, dialog, at })
}

/// Draws the frame `panel` of a dialog `within` it, and a row in it for each
/// of `picks`, with whether it's the one picked.
fn list(
    commands: &mut Commands,
    stage: Entity,
    (panel, within): (&Widget, Rect),
    picks: &[(Part, bool)],
    kit: &mut Kit,
) {
    laid::view(commands, stage, panel, within, kit);
    let Some(list) = panel.child(LIST) else {
        return;
    };
    let size = (picks.len(), picks.iter().position(|&(_, picked)| picked));
    let list = ListBox::draw(commands, stage, (list, panel.bounds(within)), size, kit);
    for (part, _) in picks {
        let mut row = list.row(commands, &part.control.words, Color::WHITE, kit);
        drawn::draws(&mut row, part.entity);
    }
}

/// Draws the frame `panel` of a dialog `within` it, for the picked map to be
/// described in.
fn about(commands: &mut Commands, stage: Entity, (panel, within): (&Widget, Rect), kit: &mut Kit) {
    laid::view(commands, stage, panel, within, kit);
    let at = panel.bounds(within);
    let column = laid::scrolling(commands, stage, panel, at, kit.pictures);
    if let Some(label) = panel.find(ABOUT).and_then(Widget::label_part) {
        commands.entity(column).insert(About {
            label: label.clone(),
            width: laid::items(panel, at).width(),
        });
    }
}

/// Describes what's picked: puts what's `shown` in `column`, in place of what was, with a side's mark
/// as `gem` has it, and a blank line before the sides if they're `apart`.
pub(crate) fn describe(
    commands: &mut Commands,
    (column, about): (Entity, &About),
    (shown, apart): (Shown, bool),
    gem: Option<&Handle<Image>>,
    kit: &mut Kit,
) {
    commands.entity(column).despawn_children();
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
    if apart {
        blank(commands, kit);
    }
    for player in shown.players {
        let line = line(commands, AlignItems::Center);
        if let Some(gem) = gem {
            let colour = Color::srgb_from_array(player.rgb);
            widgets::glyph(commands, line, gem.clone(), colour, kit);
        }
        let name = format!(" {}", player.name);
        laid::label(commands, line, Laid::default(), part, name, kit);
    }
    blank(commands, kit);
    laid::label(commands, column, whole, part, shown.story, kit);
}
