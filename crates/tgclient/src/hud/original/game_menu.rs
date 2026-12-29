//! The game menu as the original draws it, from its layout's
//! `GameMenuDialog`: its tiled panel and a button in each of its slots.
//! What's offered, and what each entry does, is the menu both interfaces
//! share ([`pause`](crate::pause)); this says which slot each fills.

use bevy::prelude::*;
use tgdata::widgets::{Rect, Widget};

use super::laid::{self, Kit};
use super::{Drawing, windows};
use crate::Loaded;
use crate::components::{Described, Part};
use crate::drawn::{self, Drawn, Picture};
use crate::pause::{Role, Undrawn};
use crate::ui::{ButtonId, Surface};

const WIDGET: &str = "GameMenuDialog";

/// Each of the layout's slots, and the entry that fills it.
const SLOTS: [(&str, Role); 7] = [
    ("ButtonOptions", Role::Options),
    ("ButtonLoad", Role::Load),
    ("ButtonSave", Role::Save),
    ("ButtonConnectionStatus", Role::Connection),
    (LEAVE, Role::Leave),
    ("ButtonQuit", Role::Quit),
    ("ButtonReturnToGame", Role::Return),
];

/// The slot whose words are the entry's own, as they're worked out as the
/// menu opens, rather than the layout's.
const LEAVE: &str = "ButtonFinished";

/// The menu's layout, read as the interface goes up.
#[derive(Resource)]
pub(super) struct Look(Widget);

pub(super) fn read(mut commands: Commands, loaded: Res<Loaded>) {
    let widgets = loaded.game.game_widgets();
    // Without the menu in its layout, it keeps our look.
    if let Some(widget) = widgets.iter().find(|w| w.name == WIDGET).cloned() {
        commands.insert_resource(Look(widget));
    }
}

/// Which of `menu`'s entries fills `slot`.
fn filling<'a>(slot: &str, menu: Entity, described: &'a Described) -> Option<Part<'a>> {
    let (_, role) = SLOTS.iter().find(|(s, _)| s.eq_ignore_ascii_case(slot))?;
    described.control(menu, role.id())
}

/// Draws each menu that's up and not drawn yet in the original's look,
/// its buttons pressing its entries.
pub(super) fn draw(
    mut commands: Commands,
    look: Res<Look>,
    mut drawing: Drawing,
    menus: Query<Entity, Undrawn>,
    described: Described,
) {
    if menus.is_empty() {
        return;
    }
    drawing.draw(|kit| {
        for overlay in &menus {
            slots(&mut commands, overlay, &look.0, &described, kit);
            commands.entity(overlay).insert((Drawn, Surface::Clear));
        }
    });
}

/// Draws the menu over `overlay`, a button in each slot pressing the entry
/// that fills it, greyed where none does or it's greyed.
fn slots(
    commands: &mut Commands,
    overlay: Entity,
    widget: &Widget,
    described: &Described,
    kit: &mut Kit,
) {
    let stage = windows::stage(commands, overlay);
    commands.entity(stage).insert(Picture);
    if let Some(view) = &widget.view {
        laid::elements(commands, stage, view, Rect::SCREEN, kit);
    }
    let at = widget.bounds(Rect::SCREEN);
    for slot in (widget.children.iter()).filter(|c| c.name.as_str().starts_with("Button")) {
        let entry = filling(slot.name.as_str(), overlay, described);
        let id = entry.map_or("", |e| e.control.id.as_str());
        let greyed = entry.is_none_or(|e| e.disabled);
        let said = (entry.filter(|_| slot.name == LEAVE)).map(|e| e.control.words.as_str());
        let mut button = laid::saying(commands, stage, (slot, at), id, greyed, said, kit);
        match entry {
            Some(entry) => drawn::draws(&mut button, entry.entity),
            // It's for nothing, so there's nothing to call it by.
            None => _ = button.remove::<ButtonId>(),
        }
    }
}

/// Forgets the menu's layout as the original's interface comes down.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;

    use super::*;
    use crate::pause;

    #[test]
    fn each_entry_fills_its_own_slot() {
        let mut world = World::new();
        let menu = world.spawn_empty().id();
        let mut commands = world.commands();
        pause::grey(&mut commands, menu, Role::Leave, "Resign");
        pause::grey(&mut commands, menu, Role::Quit, "Quit");
        world.flush();
        let fills = move |described: Described| {
            [LEAVE, "ButtonQuit", "ButtonOptions", "ButtonSeparator"]
                .map(|slot| filling(slot, menu, &described).map(|e| e.control.words.clone()))
        };
        let filled = world.run_system_once(fills).unwrap();
        let words = |w: &str| Some(w.to_string());
        assert_eq!(filled, [words("Resign"), words("Quit"), None, None]);
    }
}
