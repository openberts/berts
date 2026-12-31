//! The random map dialog as the original draws it, from its layout's
//! `RandomMapDialog`, as `docs/spec/random-map-dialog.toml` says.

use bevy::prelude::*;
use data::widgets::{Rect, Widget};

use super::{
    CANCEL, InSizes, OK, Picked, Rolling, SIZE, Setups, SizePick, Slides, TypePick, Undrawn, Words,
};
use crate::Data;
use crate::components::{Control, Described, Level, Part};
use crate::drawn::{self, Reads};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Laid};
use crate::hud::original::map_dialog::{self, About, Placed};
use crate::hud::original::widgets::{self, Opened, Opens};
use crate::ui::{self, Chosen, Shown};

const LAYOUT: (&str, &str) = ("UI/Shared/random_map_dialog.tgi", "RandomMapDialog");
const SIZE_PANEL: &str = "MapSizePanel";
const SIZE_NAME: &str = "MapSizeLabel";
const SIZES: &str = "MapSizeDropDown";
/// Each frame of sliders, the box they scroll in, and what each is drawn as.
const TERRAINS: [&str; 3] = ["TerrainsSlidersPanel", "TerrainsSliders", "Slider"];
const OBJECTS: [&str; 3] = ["ObjectsSlidersPanel", "ObjectsSliders", "ObjectSlider"];

/// What a slider says at its ends, where its layout has it.
const ENDS: [&str; 2] = ["-", "+"];
const GRIP: &str = "Grip";
/// The field of a slider's row naming its grip's picture while it's locked.
const LOCKED: &str = "disabled_locked_texture";

/// Where a frame's sliders go, how each looks, and whether they're the
/// groups' rather than the terrain's.
#[derive(Component)]
pub(super) struct Sliders {
    look: Widget,
    width: f32,
    groups: bool,
}

/// The list of sizes, as drawn.
#[derive(Component)]
pub(super) struct SizeList;

pub(super) fn draw(
    mut commands: Commands,
    dialogs: Query<Entity, Undrawn>,
    types: Query<&Chosen, With<TypePick>>,
    described: Described,
    mut drawing: Drawing,
) {
    let Ok(root) = dialogs.single() else {
        return;
    };
    let commands = &mut commands;
    let dialog = (root, &described);
    let picked = |setup| types.get(setup).ok().map(|chosen| chosen.0);
    drawing.draw(|kit| {
        let placed = map_dialog::draw(commands, dialog, LAYOUT, picked, [OK, CANCEL], kit);
        let Some(Placed { stage, dialog, at }) = placed else {
            return;
        };
        for (names, groups) in [(TERRAINS, false), (OBJECTS, true)] {
            sliders_panel(commands, stage, (&dialog, at), (names, groups), kit);
        }
        let opener = described.control(root, SIZE);
        if let (Some(panel), Some(opener)) = (dialog.child(SIZE_PANEL), opener) {
            laid::view(commands, stage, panel, at, kit);
            let at = panel.bounds(at);
            if let Some(name) = panel.child(SIZE_NAME)
                && let Some(part) = name.label_part()
                && let Some(words) = &part.text
            {
                let words = kit.strings.localized(words);
                let at = part.bounds.place(name.bounds(at));
                laid::one_line(commands, stage, at, part, &words, kit);
            }
            if let Some(dropdown) = panel.child(SIZES) {
                size(commands, stage, (dropdown, at), opener.entity, kit);
            }
        }
    });
}

/// Draws the dropdown the size is chosen from.
fn size(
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
    opener.insert((InSizes, opens));
    drawn::draws(&mut opener, control);
}

/// Draws one of the `dialog`'s frames for sliders, for them to be laid out
/// in.
fn sliders_panel(
    commands: &mut Commands,
    stage: Entity,
    (dialog, within): (&Widget, Rect),
    ([panel, group, look], groups): ([&str; 3], bool),
    kit: &mut Kit,
) {
    let Some(panel) = dialog.child(panel) else {
        return;
    };
    let at = panel.bounds(within);
    // One the layout leaves no room for.
    if at.width() <= 0.0 || at.height() <= 0.0 {
        return;
    }
    laid::view(commands, stage, panel, within, kit);
    let Some(look) = panel.child(group).and_then(|g| g.find(look)) else {
        return;
    };
    let column = laid::scrolling(commands, stage, panel, at, kit.pictures);
    commands.entity(column).insert(Sliders {
        look: look.clone(),
        width: laid::items(panel, at).width(),
        groups,
    });
}

/// Lays the sliders out as they're described.
pub(super) fn sliders(
    mut commands: Commands,
    dialog: Single<(Entity, &Rolling)>,
    panels: Query<(Entity, &Sliders)>,
    sliders: Query<(&Slides, &Level)>,
    described: Described,
    mut drawn: Local<Option<(Entity, u32)>>,
    mut drawing: Drawing,
) {
    let (dialog, rolling) = *dialog;
    let Some((first, _)) = panels.iter().next() else {
        return;
    };
    let now = Some((first, rolling.started));
    if *drawn == now {
        return;
    }
    *drawn = now;
    let commands = &mut commands;
    drawing.draw(|kit| {
        for (column, panel) in &panels {
            commands.entity(column).despawn_children();
            for part in described.controls(dialog) {
                let Ok((slides, level)) = sliders.get(part.entity) else {
                    continue;
                };
                if matches!(slides, Slides::Group(_)) == panel.groups {
                    slider_row(commands, column, panel, (part, level), kit);
                }
            }
        }
    });
}

/// A slider and its name, on a line of its own.
fn slider_row(
    commands: &mut Commands,
    column: Entity,
    panel: &Sliders,
    (part, level): (Part, &Level),
    kit: &mut Kit,
) {
    let at = panel.look.bounds(Rect {
        bottom: Rect::SCREEN.bottom,
        ..Rect::sized(panel.width, 0.0)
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
    let at = at.own();
    if let Some(label) = panel.look.child("NameLabel")
        && let Some(lettered) = label.label_part()
    {
        let at = lettered.bounds.place(label.bounds(at));
        laid::one_line(commands, row, at, lettered, &part.control.words, kit);
    }
    if let Some(slider) = panel.look.child("RangeSlider") {
        let at = slider.bounds(at);
        let slid = (part.entity, level, &ENDS.map(String::from));
        let locked = (panel.look.fields.image(LOCKED))
            .filter(|grip| part.disabled && kit.pictures.sized(grip).is_some())
            .map(|grip| locked(slider, &grip));
        let slider = locked.as_ref().unwrap_or(slider);
        widgets::slider(commands, row, (slider, at), slid, kit);
    }
}

/// `slider` with the picture `grip` for its grip while it can't be moved.
fn locked(slider: &Widget, grip: &str) -> Widget {
    let mut slider = slider.clone();
    let grips = slider.children.iter_mut().filter(|c| c.name == GRIP);
    for look in grips {
        let within = look.children.iter_mut().flat_map(|c| &mut c.parts);
        let own = look.view.iter_mut().flat_map(|v| &mut v.children);
        for part in own.chain(within) {
            if part.when.iter().any(|w| w.eq_ignore_ascii_case("DISABLED")) {
                part.texture = Some(grip.to_string());
            }
        }
    }
    slider
}

/// Describes the picked type, at the size chosen.
pub(super) fn details(
    mut commands: Commands,
    rolling: Single<&Rolling>,
    about: Single<(Entity, Ref<About>)>,
    gem: Res<ui::Gem>,
    (data, setups, words): (Res<Data>, Res<Setups>, Res<Words>),
    mut described: Local<Option<Picked>>,
    mut drawing: Drawing,
) {
    let (column, about) = &*about;
    let now = Some(rolling.picked());
    if *described == now && !about.is_added() {
        return;
    }
    *described = now;
    let Some(shown) = rolling.shown(&data.0, &setups, &words) else {
        return;
    };
    drawing.draw(|kit| {
        map_dialog::describe(
            &mut commands,
            (*column, about),
            (shown, false),
            gem.0.as_ref(),
            kit,
        );
    });
}

/// Draws the list of sizes under what opened it, and takes it down as it
/// closes.
pub(super) fn sizes(
    mut commands: Commands,
    rolling: Single<Ref<Rolling>>,
    opener: Single<(Ref<Opens>, &mut Opened), With<InSizes>>,
    sizes: Query<(Entity, &Control), With<SizePick>>,
    drawn: Query<Entity, With<SizeList>>,
    mut drawing: Drawing,
) {
    let (opens, mut opened) = opener.into_inner();
    if !rolling.is_changed() && !opens.is_added() {
        return;
    }
    for list in &drawn {
        commands.entity(list).despawn();
    }
    let up = rolling.sizes_open;
    opened.set_if_neq(Opened(up));
    if !up {
        return;
    }
    let offered: Vec<(Entity, Shown)> = (sizes.iter())
        .map(|(size, control)| (size, control.words.as_str().into()))
        .collect();
    let under = (&opens.dropdown, opens.at);
    let list = drawing.draw(|kit| {
        let offered = (offered.as_slice(), 0);
        widgets::list(&mut commands, opens.stage, under, offered, InSizes, kit)
    });
    if let Some(list) = list.flatten() {
        commands.entity(list).insert(SizeList);
    }
}
