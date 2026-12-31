//! The loading screen as the original interface draws it, from its layout,
//! fitted to the window at the layouts' 4:3 shape. `docs/spec/match-start.toml`
//! says how under "Loading pictures".

use bevy::prelude::*;
use data::widgets::{Rect, Widget};

use super::{Continue, LoadingStatus, Pending, PicturePlace};
use crate::drawn;
use crate::hud::original::laid::{self, Kit, Laid};

const FILE: &str = "UI/Loading/loading_screen.tgi";
const PICTURES: [&str; 2] = ["LoadingTextureLeft", "LoadingTextureRight"];
const NAME: &str = "MapNameLabel";
const DESCRIPTION: &str = "MapDescriptionLabel";
const STATUS: &str = "StatusLabel";
const CONTINUE: &str = "ReadyButton";

/// Draws the screen on `root`, saying `status`, with a button for the
/// control `go_on`. Its objectives list stays out, as
/// [campaigns#loading-screen-no-objectives] has it.
///
/// [campaigns#loading-screen-no-objectives]: ../../../../docs/spec/campaigns.toml
pub(super) fn draw(
    commands: &mut Commands,
    root: Entity,
    pending: &Pending,
    status: &str,
    go_on: Entity,
    kit: &mut Kit,
) {
    let widgets = kit.game().menu_widgets(FILE);
    let widget = |name: &str| widgets.iter().find(|w| w.name == name);
    let stage = laid::stage(commands, root);
    // The pictures go under the words, though the layout has them after
    // ([match-start#loading-pictures-under-panels]).
    for (side, name) in PICTURES.into_iter().enumerate() {
        if let Some(widget) = widget(name) {
            commands.spawn((
                PicturePlace(side),
                Laid::over(widget.bounds(Rect::SCREEN), Vec2::ZERO),
                Node::default(),
                Pickable::IGNORE,
                ChildOf(stage),
            ));
        }
    }
    for (name, words) in [(NAME, &pending.title), (DESCRIPTION, &pending.description)] {
        if let Some(widget) = widget(name) {
            label(commands, stage, widget, words, kit);
        }
    }
    let status = widget(STATUS).and_then(|widget| label(commands, stage, widget, status, kit));
    if let Some(status) = status {
        commands.entity(status).insert(LoadingStatus);
    }
    if let Some(button) = widget(CONTINUE) {
        let placed = (button, Rect::SCREEN);
        let mut button = laid::button(commands, stage, placed, "", false, kit);
        button.insert((Continue, Visibility::Hidden));
        drawn::draws(&mut button, go_on);
    }
}

/// Draws `widget`, a label saying `words`, which are cut off at its edges
/// ([interface#text-from-top]). Gives the text.
///
/// [interface#text-from-top]: ../../../../docs/spec/interface.toml
fn label(
    commands: &mut Commands,
    stage: Entity,
    widget: &Widget,
    words: &str,
    kit: &mut Kit,
) -> Option<Entity> {
    laid::view(commands, stage, widget, Rect::SCREEN, kit);
    let part = widget.label_part()?;
    let at = part.bounds.place(widget.bounds(Rect::SCREEN));
    let at = Laid::over(at, Vec2::ZERO);
    let (holder, text) = laid::lettered(commands, stage, at, part, words.to_string(), kit);
    (commands.entity(holder).entry::<Node>())
        .and_modify(|mut node| node.overflow = Overflow::clip());
    Some(text)
}
