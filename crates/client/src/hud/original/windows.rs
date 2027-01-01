//! What the windows and dialogs drawn from the layouts over the match
//! share: the [`Stage`] each is drawn on, a window's frame, and its close
//! buttons.

use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;
use data::GameData;
use data::widgets::{InterfaceFlags, Rect, Widget};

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

/// What a game with a side panel places its display panels within.
const SIDE_PANEL: &str = "SidePanel";

/// The side panel among the layouts' `widgets`, if the game has one.
pub(super) fn side_panel(flags: InterfaceFlags, widgets: &[Widget]) -> Option<&Widget> {
    widgets
        .iter()
        .find(|w| flags.side_panel && w.name == SIDE_PANEL)
}

/// What the display panels are placed within: the side panel, or the whole
/// screen in a game without one.
pub(super) fn panels_within(game: &GameData, widgets: &[Widget]) -> Rect {
    side_panel(game.interface_flags(), widgets)
        .map_or(Rect::SCREEN, |side| side.bounds(Rect::SCREEN))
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

/// The box `panel`, in a window, scrolls its items in, over its viewport
/// `at`. Gives the column they go in. In a side panel's page the mouse wheel
/// steps through them: [interface](../../../../docs/spec/interface.toml#side-panel-plays-on).
pub(super) fn scrolling(
    commands: &mut Commands,
    window: Entity,
    (panel, at): (&Widget, Rect),
    kit: &mut Kit,
) -> Entity {
    let column = laid::scrolling(commands, window, panel, at, kit.pictures);
    if kit.pictures.game.interface_flags().side_panel {
        laid::step_by_wheel(commands, column);
    }
    column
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_go_in_the_side_panel_only_where_the_game_uses_one() {
        // `interface#side-panel-placement`
        let widget = |name: &str| Widget {
            name: name.into(),
            kind: None,
            visible: true,
            view: None,
            parts: Vec::new(),
            children: Vec::new(),
            videos: Vec::new(),
            fields: data::widgets::Fields::default(),
        };
        let widgets = [widget("TechnologyDisplay"), widget(SIDE_PANEL)];
        let mut flags = InterfaceFlags::default();
        assert!(side_panel(flags, &widgets).is_none());
        flags.side_panel = true;
        assert!(side_panel(flags, &widgets) == Some(&widgets[1]));
        assert!(side_panel(flags, &widgets[..1]).is_none());
    }
}
