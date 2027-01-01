//! What the windows and dialogs drawn from the layouts over the match
//! share: the [`Stage`] each is drawn on, a window's frame, and its close
//! buttons.

use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;
use data::widgets::{Rect, Widget};

use super::DRAWN;
use super::laid::{self, Kit, Laid, Stage};
use crate::displays::Panel;
use crate::hud::controls::{self, HudControl};

/// The close button in the top corner and the "Close" button at the
/// bottom.
const CLOSES: [&str; 2] = ["ButtonClose", "SecondaryButtonClose"];

/// A [`Stage`] under `parent`, taken down with the original's interface.
pub(super) fn stage(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            Stage,
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            DespawnOnExit(DRAWN),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

/// Puts `widget` up as a window over the match, `display` as it starts:
/// its own [`Stage`] with its frame drawn, and clicks on it kept off the
/// map.
pub(super) fn window<'c>(
    commands: &'c mut Commands,
    widget: &Widget,
    display: Display,
    kit: &mut Kit,
) -> EntityCommands<'c> {
    window_in(commands, widget, Rect::SCREEN, display, kit)
}

/// [`window`], for a `widget` placed `within` another rather than against
/// the whole screen.
pub(super) fn window_in<'c>(
    commands: &'c mut Commands,
    widget: &Widget,
    within: Rect,
    display: Display,
    kit: &mut Kit,
) -> EntityCommands<'c> {
    let window = commands
        .spawn((
            Stage,
            Node {
                position_type: PositionType::Absolute,
                display,
                ..default()
            },
            GlobalZIndex(crate::ui::layer::DIALOG),
            DespawnOnExit(DRAWN),
            Pickable::IGNORE,
        ))
        .id();
    commands.spawn((
        Laid::over(widget.bounds(within), Vec2::ZERO),
        Node::default(),
        crate::ui::Blocks,
        ChildOf(window),
    ));
    laid::view(commands, window, widget, within, kit);
    commands.entity(window)
}

/// Draws `child` of a window `at` as one of its close buttons, closing
/// `panel`, if it's one; says whether it was.
pub(super) fn close(
    commands: &mut Commands,
    window: Entity,
    (child, at): (&Widget, Rect),
    panel: Panel,
    kit: &mut Kit,
) -> bool {
    if !CLOSES.contains(&child.name.as_str()) {
        return false;
    }
    let mut close = laid::button(commands, window, (child, at), "", false, kit);
    controls::draws(&mut close, HudControl::Close(panel));
    true
}
