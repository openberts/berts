//! The Save and Load dialogs as the original draws them, from their
//! layouts' `StagingFileSavedDialog` and `StagingFileLoadSavedDialog`, as
//! `docs/spec/file-dialogs.toml` says: the frame, the list of saves, the
//! selected one's preview, the name box and the buttons. What they list,
//! select and do stays [`saves`](crate::saves)'s, which marks the parts it
//! fills in here as in its own look.

use bevy::prelude::*;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::Drawing;
use super::laid::{self, Kit, Laid};
use super::list_box::ListBox;
use super::widgets;
use super::windows;
use crate::components::{Described, Part};
use crate::drawn::{self, Drawn, Picture};
use crate::fields::Field;
use crate::saves::{self, Dialog, SaveEntry, Sources, Undrawn};
use crate::{Data, ui};

const SAVE_FILE: &str = "UI/Shared/staging_file_saved_dialog.tgi";
const SAVE: &str = "StagingFileSavedDialog";
const LOAD_FILE: &str = "UI/Shared/staging_file_dialog.tgi";
const LOAD: &str = "StagingFileLoadSavedDialog";
const LIST_PANEL: &str = "SelectPanel";
const LIST: &str = "SelectListBox";
const PREVIEW_PANEL: &str = "MapPreviewPanel";
const PREVIEW: &str = "MapPreviewLabel";
const NAME: &str = "DescriptionEditBox";
const COMMIT: &str = "SelectButton";
const DELETE: &str = "DeleteButton";
const CANCEL: &str = "CancelButton";

/// The space between a preview line's label and its value, in layout
/// pixels.
const TAB_GAP: f32 = 12.0;

/// The dialogs' layouts, while the original's interface is up.
#[derive(Resource)]
pub(crate) struct Look {
    save: Widget,
    load: Widget,
}

impl Look {
    /// The layouts in `game`, if it has them both: without either, both
    /// dialogs keep our look.
    fn of(game: &tgdata::GameData) -> Option<Look> {
        let find = |file: &str, name: &str| {
            let mut widgets = game.menu_widgets(file).into_iter();
            widgets.find(|w| w.name.as_str().eq_ignore_ascii_case(name))
        };
        Some(Look {
            save: find(SAVE_FILE, SAVE)?,
            load: find(LOAD_FILE, LOAD)?,
        })
    }
}

pub(super) fn read(mut commands: Commands, data: Res<Data>) {
    if let Some(look) = Look::of(&data.0) {
        commands.insert_resource(look);
    }
}

/// Forgets the dialogs' layouts as the original's interface comes down.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}

/// The selected save's preview, filled in as the selection changes.
#[derive(Component)]
pub(crate) struct Preview {
    /// How it's lettered.
    label: ViewElement,
    /// The font's picture of a side's gem, and its size.
    gem: Option<(Handle<Image>, UVec2)>,
}

/// Draws the dialog in the original's look where it's up over the match and
/// not drawn yet.
pub(super) fn draw(
    commands: Commands,
    look: Res<Look>,
    drawing: Drawing,
    roots: Query<Entity, Undrawn>,
    entries: Query<(&SaveEntry, &ui::Chosen)>,
    described: Described,
    open: ResMut<Dialog>,
) {
    if !roots.is_empty() {
        draw_in(&look, commands, drawing, roots, entries, described, open);
    }
}

/// [`draw`], over a menu, whose layouts are read as they're needed.
pub(super) fn draw_over_menu(
    commands: Commands,
    data: Res<Data>,
    drawing: Drawing,
    roots: Query<Entity, Undrawn>,
    entries: Query<(&SaveEntry, &ui::Chosen)>,
    described: Described,
    open: ResMut<Dialog>,
) {
    if roots.is_empty() {
        return;
    }
    if let Some(look) = Look::of(&data.0) {
        draw_in(&look, commands, drawing, roots, entries, described, open);
    }
}

fn draw_in(
    look: &Look,
    mut commands: Commands,
    mut drawing: Drawing,
    roots: Query<Entity, Undrawn>,
    entries: Query<(&SaveEntry, &ui::Chosen)>,
    described: Described,
    mut open: ResMut<Dialog>,
) {
    drawing.draw(|kit| {
        for root in &roots {
            let widget = match described.control(root, saves::SAVE) {
                Some(_) => &look.save,
                None => &look.load,
            };
            let rows: Vec<(Part, bool)> = (described.controls(root).into_iter())
                .filter_map(|part| Some((part, entries.get(part.entity).ok()?.1.0)))
                .collect();
            let field = open.name_box();
            let drawn = dialog(&mut commands, root, widget, &rows, field, &described, kit);
            // Without a name box in its layout, it keeps our look.
            if let Some(field) = drawn {
                saves::named_in(&mut commands, &mut open, field);
                commands.entity(root).insert(Drawn);
            }
        }
    });
}

/// Draws the dialog over `root` as `widget`, its list's rows the controls
/// `rows`, each with whether it's selected, giving its name box, or `None` where the layout has none.
fn dialog(
    commands: &mut Commands,
    root: Entity,
    widget: &Widget,
    rows: &[(Part, bool)],
    field: Field,
    described: &Described,
    kit: &mut Kit,
) -> Option<Entity> {
    let name = widget.child(NAME)?;
    commands.entity(root).insert((
        Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        },
        // Nothing's drawn behind it.
        ui::Surface::Clear,
    ));
    let stage = windows::stage(commands, root);
    commands.entity(stage).insert(Picture);
    // Its title is blank, and nothing else of its layout shows
    // ([file-dialogs#nothing-else]).
    let at = widget.bounds(Rect::SCREEN);
    if let Some(view) = &widget.view {
        laid::elements(commands, stage, view, Rect::SCREEN, kit);
    }
    if let Some(panel) = widget.child(LIST_PANEL) {
        list(commands, stage, (panel, at), rows, kit);
    }
    if let Some(panel) = widget.child(PREVIEW_PANEL) {
        preview(commands, stage, (panel, at), kit);
    }
    let mut field = widgets::edit_box(commands, stage, (name, at), field, kit);
    field.insert(crate::ui::called(saves::NAME));
    if let Some(part) = described.control(root, saves::NAME) {
        field.insert(drawn::Draws(part.entity));
    }
    let field = field.id();
    let buttons = [
        (COMMIT, saves::LOAD),
        (COMMIT, saves::SAVE),
        (DELETE, saves::DELETE),
        (CANCEL, saves::CANCEL),
    ];
    for (name, id) in buttons {
        let (Some(button), Some(part)) = (widget.child(name), described.control(root, id)) else {
            continue;
        };
        // Only the one that loads or saves says the dialog's own words.
        let said = (name == COMMIT).then_some(part.control.words.as_str());
        let mut button = laid::saying(commands, stage, (button, at), id, false, said, kit);
        drawn::draws(&mut button, part.entity);
    }
    Some(field)
}

/// The list's frame and a row for each save, with whether it's selected.
fn list(
    commands: &mut Commands,
    stage: Entity,
    (panel, within): (&Widget, Rect),
    saves: &[(Part, bool)],
    kit: &mut Kit,
) {
    let at = panel.bounds(within);
    if let Some(view) = &panel.view {
        laid::elements(commands, stage, view, within, kit);
    }
    let Some(listbox) = panel.child(LIST) else {
        return;
    };
    let selected = saves.iter().position(|(_, chosen)| *chosen);
    let size = (saves.len(), selected);
    let list = ListBox::draw(commands, stage, (listbox, at), size, kit);
    for (save, _) in saves {
        let words = &save.control.words;
        let mut row = list.row(commands, words, Color::WHITE, kit);
        drawn::draws(&mut row, save.entity);
    }
}

/// The preview's frame and where its lines go, filled in by
/// [`fill_preview`].
fn preview(
    commands: &mut Commands,
    stage: Entity,
    (panel, within): (&Widget, Rect),
    kit: &mut Kit,
) {
    let at = panel.bounds(within);
    if let Some(view) = &panel.view {
        laid::elements(commands, stage, view, within, kit);
    }
    let column = laid::scrolling(commands, stage, panel, at, kit.pictures);
    let Some(part) = panel.find(PREVIEW).and_then(Widget::label_part) else {
        return;
    };
    let gem = (kit.pictures.game.side_glyph())
        .and_then(|name| kit.pictures.sized(&format!("{}/{name}.png", ui::GLYPH_DIR)));
    commands.entity(column).insert(Preview {
        label: part.clone(),
        gem,
    });
}

/// Fills the preview in with the selected save's lines: its title, then
/// each label and its value at a tab, then a blank line and each player's,
/// its gem then its name ([file-dialogs#preview-look]).
///
/// [file-dialogs#preview-look]: ../../../../../docs/spec/file-dialogs.toml
pub(super) fn fill_preview(
    mut commands: Commands,
    dialog: Res<Dialog>,
    previews: Query<(Entity, &Preview)>,
    data: Res<Data>,
    mut drawing: Drawing,
    mut sources: Local<Sources>,
) {
    let Ok((column, look)) = previews.single() else {
        return;
    };
    commands.entity(column).despawn_related::<Children>();
    let Some(save) = dialog.selection() else {
        return;
    };
    let shown = saves::preview(save, &data.0, &mut sources);
    let colour = Color::srgb_from_array(look.label.colour);
    drawing.draw(|kit| {
        let font = kit.font(&look.label);
        fill(&mut commands, column, look, shown, |words| {
            kit.letters.text(&font, words, colour)
        });
    });
}

/// Puts what `shown` says in the preview's `column`, each piece as `text`.
fn fill<T: Bundle>(
    commands: &mut Commands,
    column: Entity,
    look: &Preview,
    shown: saves::Shown,
    text: impl Fn(&str) -> T,
) {
    let text = |words: &str| {
        (
            text(words),
            TextLayout::new(Justify::Left, LineBreak::NoWrap),
        )
    };
    commands.spawn((text(&shown.title), ChildOf(column)));
    let table = commands
        .spawn((
            Node {
                display: Display::Grid,
                grid_template_columns: vec![GridTrack::auto(), GridTrack::auto()],
                column_gap: px(TAB_GAP),
                justify_content: JustifyContent::Start,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(column),
        ))
        .id();
    for (what, value) in shown.lines {
        commands.spawn((text(&what), ChildOf(table)));
        commands.spawn((text(&value), ChildOf(table)));
    }
    if shown.players.is_empty() {
        return;
    }
    // A space, as an empty line would take no height.
    commands.spawn((text(" "), ChildOf(column)));
    for player in shown.players {
        let line = commands
            .spawn((
                Node {
                    align_items: AlignItems::Center,
                    ..default()
                },
                Pickable::IGNORE,
                ChildOf(column),
            ))
            .id();
        if let Some((image, size)) = &look.gem {
            commands.spawn((
                Laid {
                    width: Some(size.x as f32),
                    height: Some(size.y as f32),
                    ..default()
                },
                Node::default(),
                ImageNode::new(image.clone()).with_color(Color::srgb_from_array(player.rgb)),
                Pickable::IGNORE,
                ChildOf(line),
            ));
        }
        let name = match player.spaced {
            true => format!(" {}", player.name),
            false => player.name,
        };
        commands.spawn((text(&name), ChildOf(line)));
    }
}
