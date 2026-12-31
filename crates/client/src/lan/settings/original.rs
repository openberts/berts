//! The Game Settings dialog as the original draws it, from its layout's
//! `MultiplayerOptionsDialog`, as `docs/spec/game-settings-dialog.toml` says.

use bevy::prelude::*;
use data::widgets::{Rect, Widget};

use super::{CANCEL, InList, MostPick, OBSERVERS, OK, PLAYERS, Settings, Undrawn, typing};
use crate::components::{Control, Described};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit};
use crate::hud::original::widgets::{self, Opened, Opens};
use crate::ui::{self, Shown};

const LAYOUT: &str = "UI/Shared/multiplayer_options_dialog.tgi";
const DIALOG: &str = "MultiplayerOptionsDialog";
const PANEL: &str = "OptionsPanel";
const LABELS: [&str; 5] = [
    "GameNameLabel",
    "PasswordLabel",
    "MaxPlayersLabel",
    "AllowObserversLabel",
    "HostPortLabel",
];
const PORT: &str = "HostPortString";
const BOXES: [(&str, &str); 2] = [
    ("GameNameEditbox", "lobby.settings.name"),
    ("PasswordEditbox", "lobby.settings.password"),
];
const MOST: &str = "MaxPlayersDropDown";
const LETS_OBSERVE: &str = "AllowObserversToggleButton";
const BUTTONS: [(&str, &str); 2] = [
    ("MultiplayerOptionsOkButton", OK),
    ("MultiplayerOptionsCancelButton", CANCEL),
];

/// The list of how many players, as drawn.
#[derive(Component)]
pub(super) struct MostList;

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<(Entity, &Settings), Undrawn>,
    described: Described,
    mut drawing: Drawing,
) {
    let Ok((root, settings)) = dialogs.single() else {
        return;
    };
    let commands = &mut commands;
    drawing.draw(|kit| {
        let mut widgets = kit.game().menu_widgets(LAYOUT).into_iter();
        let Some(dialog) = widgets.find(|w| w.name == DIALOG) else {
            warn!("{LAYOUT}: has no {DIALOG}");
            return;
        };
        // Its title never shows, and the lobby isn't darkened behind it.
        let window = (Picture, laid::window(Color::NONE), ChildOf(root));
        let window = commands.spawn(window).id();
        commands.entity(root).insert((Drawn, ui::Surface::Clear));
        let stage = laid::stage(commands, window);
        let at = dialog.bounds(Rect::SCREEN);
        laid::view(commands, stage, &dialog, Rect::SCREEN, kit);
        if let Some(panel) = dialog.child(PANEL) {
            laid::view(commands, stage, panel, at, kit);
            let at = panel.bounds(at);
            for name in LABELS {
                label(commands, stage, (panel.child(name), at), None, kit);
            }
            let port = settings.port.to_string();
            label(commands, stage, (panel.child(PORT), at), Some(&port), kit);
            for (name, id) in BOXES {
                if let (Some(typed), Some(part)) = (panel.child(name), described.control(root, id))
                {
                    let field = typing(&part.control.words);
                    widgets::edit_box(commands, stage, (typed, at), field, kit)
                        .insert(Draws(part.entity));
                }
            }
            if let (Some(toggle), Some(part)) = (
                panel.child(LETS_OBSERVE),
                described.control(root, OBSERVERS),
            ) {
                let toggle = (toggle, toggle.bounds(at));
                let mut toggle = widgets::switch(commands, stage, toggle, None, kit);
                drawn::draws(&mut toggle, part.entity);
            }
            if let (Some(dropdown), Some(part)) =
                (panel.child(MOST), described.control(root, PLAYERS))
            {
                opener(commands, stage, (dropdown, at), part.entity, kit);
            }
        }
        for (name, id) in BUTTONS {
            if let (Some(button), Some(part)) = (dialog.child(name), described.control(root, id)) {
                let said = Some(part.control.words.as_str());
                let mut button = laid::saying(commands, stage, (button, at), id, false, said, kit);
                drawn::draws(&mut button, part.entity);
            }
        }
    });
}

/// Draws a label, saying `said` where it's given in place of its layout's
/// words.
fn label(
    commands: &mut Commands,
    stage: Entity,
    (label, within): (Option<&Widget>, Rect),
    said: Option<&str>,
    kit: &mut Kit,
) {
    if let Some(label) = label
        && let Some(part) = label.label_part()
    {
        let words = match said {
            Some(said) => said.to_string(),
            None => (kit.strings).localized(part.text.as_deref().unwrap_or_default()),
        };
        let at = part.bounds.place(label.bounds(within));
        laid::one_line(commands, stage, at, part, &words, kit);
    }
}

/// Draws the dropdown the most players is chosen from.
fn opener(
    commands: &mut Commands,
    stage: Entity,
    (dropdown, within): (&Widget, Rect),
    control: Entity,
    kit: &mut Kit,
) {
    let at = dropdown.bounds(within);
    let (opener, words) = widgets::dropdown(commands, stage, (dropdown, at), kit);
    if let Some([_, text]) = words {
        commands.entity(text).insert(Reads::Words(control));
    }
    let opens = Opens {
        stage,
        dropdown: dropdown.clone(),
        at,
    };
    let mut opener = commands.entity(opener);
    opener.insert((InList, opens));
    drawn::draws(&mut opener, control);
}

/// Draws the list of how many players under what opened it, and takes it
/// down as it closes.
pub(super) fn most(
    mut commands: Commands,
    settings: Single<Ref<Settings>>,
    opener: Single<(Ref<Opens>, &mut Opened), With<InList>>,
    picks: Query<(Entity, &Control, &MostPick)>,
    drawn: Query<Entity, With<MostList>>,
    mut drawing: Drawing,
) {
    let (opens, mut opened) = opener.into_inner();
    if !settings.is_changed() && !opens.is_added() {
        return;
    }
    for list in &drawn {
        commands.entity(list).despawn();
    }
    let up = settings.open;
    opened.set_if_neq(Opened(up));
    if !up {
        return;
    }
    let offered: Vec<(Entity, Shown)> = (picks.iter())
        .map(|(pick, control, _)| (pick, control.words.as_str().into()))
        .collect();
    let under = (&opens.dropdown, opens.at);
    let list = drawing.draw(|kit| {
        let offered = (offered.as_slice(), 0);
        widgets::list(&mut commands, opens.stage, under, offered, InList, kit)
    });
    if let Some(list) = list.flatten() {
        commands.entity(list).insert(MostList);
    }
}
