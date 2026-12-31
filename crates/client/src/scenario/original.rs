//! The scenario map dialog as the original draws it, from its layout's
//! `StagingFileDialog`, as `docs/spec/scenario-map-dialog.toml` says.

use bevy::prelude::*;

use super::{CANCEL, LOAD, MapPick, Picking, Undrawn};
use crate::Data;
use crate::components::Described;
use crate::hud::original::Drawing;
use crate::hud::original::map_dialog::{self, About};
use crate::ui::{self, Chosen};

const LAYOUT: (&str, &str) = ("UI/Shared/staging_file_dialog.tgi", "StagingFileDialog");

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
    let dialog = (root, &described);
    let picked = |map| maps.get(map).ok().map(|chosen| chosen.0);
    drawing.draw(|kit| {
        map_dialog::draw(&mut commands, dialog, LAYOUT, picked, [LOAD, CANCEL], kit);
    });
}

/// Describes the picked map.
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
    let shown = picking.shown(&data.0);
    drawing.draw(|kit| {
        map_dialog::describe(
            &mut commands,
            (*column, about),
            (shown, true),
            gem.0.as_ref(),
            kit,
        );
    });
}
