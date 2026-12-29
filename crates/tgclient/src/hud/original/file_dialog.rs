//! The Save and Load dialogs as the original draws them, from their
//! layouts' `StagingFileSavedDialog` and `StagingFileLoadSavedDialog`, as
//! `docs/spec/file-dialogs.toml` says: the frame, the list of saves, the
//! selected one's preview, the name box and the buttons. What they list,
//! select and do stays [`saves`](crate::saves)'s, which marks the parts it
//! fills in here as in its own look.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::Drawing;
use super::laid::{self, Kit, Laid};
use super::lettering::Letters;
use super::windows;
use crate::components::{Described, Part};
use crate::drawn::{self, Drawn, Picture};
use crate::fields::Field;
use crate::saves::{self, Dialog, SaveEntry, Sources, Undrawn};
use crate::{Data, Screen, ui};

const SAVE_FILE: &str = "UI/Shared/staging_file_saved_dialog.tgi";
const SAVE: &str = "StagingFileSavedDialog";
const LOAD_FILE: &str = "UI/Shared/staging_file_dialog.tgi";
const LOAD: &str = "StagingFileLoadSavedDialog";
const LIST_PANEL: &str = "SelectPanel";
const LIST: &str = "SelectListBox";
const ROW_LOOK: &str = "ItemLook";
const PREVIEW_PANEL: &str = "MapPreviewPanel";
const PREVIEW: &str = "MapPreviewLabel";
const NAME: &str = "DescriptionEditBox";
const COMMIT: &str = "SelectButton";
const DELETE: &str = "DeleteButton";
const CANCEL: &str = "CancelButton";

/// A row of the list, in layout pixels ([file-dialogs#list-look]).
///
/// [file-dialogs#list-look]: ../../../../../docs/spec/file-dialogs.toml
const ROW: f32 = 20.0;

/// The space between a preview line's label and its value, in layout
/// pixels.
const TAB_GAP: f32 = 12.0;

/// The dialogs' layouts, while the original's interface is up.
#[derive(Resource)]
pub(crate) struct Look {
    save: Widget,
    load: Widget,
}

pub(super) fn read(mut commands: Commands, data: Res<Data>) {
    let game = &data.0;
    let find = |file: &str, name: &str| {
        (game.menu_widgets(file).into_iter()).find(|w| w.name.as_str().eq_ignore_ascii_case(name))
    };
    // Without either in its layout, both keep our look.
    if let (Some(save), Some(load)) = (find(SAVE_FILE, SAVE), find(LOAD_FILE, LOAD)) {
        commands.insert_resource(Look { save, load });
    }
}

/// Forgets the dialogs' layouts as the original's interface comes down.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}

/// The selected save's preview, filled in as the selection changes.
#[derive(Component)]
pub(crate) struct Preview {
    font: String,
    colour: Color,
    /// The font's picture of a side's gem, and its size.
    gem: Option<(Handle<Image>, UVec2)>,
}

/// A row of the list, for a save.
#[derive(Component)]
pub(super) struct Row;

/// A row's highlight strip, drawn in the states its picture is for.
#[derive(Component)]
pub(super) struct Strip(ViewElement);

/// Draws the dialog in the original's look where it's up and not drawn
/// yet.
pub(super) fn draw(
    mut commands: Commands,
    look: Res<Look>,
    mut drawing: Drawing,
    roots: Query<Entity, Undrawn>,
    entries: Query<&SaveEntry>,
    described: Described,
    mut open: ResMut<Dialog>,
) {
    // Over the menus, it keeps our look.
    if roots.is_empty() || open.screen != Screen::Match {
        return;
    }
    drawing.draw(|kit| {
        for root in &roots {
            let widget = match described.control(root, saves::SAVE) {
                Some(_) => &look.save,
                None => &look.load,
            };
            let rows: Vec<Part> = (described.controls(root).into_iter())
                .filter(|part| entries.contains(part.entity))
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
/// `rows`, giving its name box, or `None` where the layout has none.
fn dialog(
    commands: &mut Commands,
    root: Entity,
    widget: &Widget,
    rows: &[Part],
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
    let field = name_box(commands, stage, (name, at), field, kit);
    if let Some(part) = described.control(root, saves::NAME) {
        commands.entity(field).insert(drawn::Draws(part.entity));
    }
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

/// The list's frame and a row for each save, scrolling.
fn list(
    commands: &mut Commands,
    stage: Entity,
    (panel, within): (&Widget, Rect),
    saves: &[Part],
    kit: &mut Kit,
) {
    let at = panel.bounds(within);
    if let Some(view) = &panel.view {
        laid::elements(commands, stage, view, within, kit);
    }
    let Some(listbox) = panel.child(LIST) else {
        return;
    };
    let list_at = listbox.bounds(at);
    let Some(row) = listbox.child(ROW_LOOK) else {
        return;
    };
    let rows_at = row.bounds(list_at);
    let bar = laid::scroll_bar(listbox).map(|b| (b, b.bounds(list_at)));
    let shown =
        (listbox.fields.number("num_visible_items")).unwrap_or((rows_at.height() / ROW) as usize);
    let column = laid::scroller(commands, stage, rows_at, bar, Some(shown), kit.pictures);
    // Each row is laid as the first, at the top of the list.
    let row_at = Rect {
        bottom: rows_at.top + ROW,
        ..rows_at
    };
    let origin = Vec2::new(row_at.left, row_at.top);
    let strips: Vec<_> = (row.view.iter().flat_map(|v| &v.children))
        .filter(|e| e.kind.as_deref() == Some("DECAL_TILED_DIRECTIONAL"))
        .filter_map(|e| {
            let (image, placed) = laid::stripped(e.bounds.place(row_at), e, kit.pictures)?;
            Some((e.clone(), image, placed))
        })
        .collect();
    let words = row.label_part().map(|part| {
        let font = kit.font(part);
        let words_at = part.bounds.place(row_at);
        (
            font,
            Rect {
                bottom: words_at.top + ROW,
                ..words_at
            },
        )
    });
    for save in saves {
        let mut line = commands.spawn((
            Laid {
                width: Some(row_at.width()),
                height: Some(ROW),
                ..default()
            },
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            Button,
            Hovered::default(),
            Row,
            ui::called(&save.control.id),
            ui::Chosen(false),
            ChildOf(column),
        ));
        drawn::draws(&mut line, save.entity);
        let line = line.id();
        for (element, image, placed) in &strips {
            commands.spawn((
                Laid::over(*placed, origin),
                Node::default(),
                ImageNode::new(image.clone()).with_mode(NodeImageMode::Stretch),
                Strip(element.clone()),
                Visibility::Hidden,
                Pickable::IGNORE,
                ChildOf(line),
            ));
        }
        if let Some((font, words_at)) = &words {
            let holder = commands
                .spawn((
                    Laid::over(*words_at, origin),
                    Node {
                        align_items: AlignItems::Center,
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    Pickable::IGNORE,
                    ChildOf(line),
                ))
                .id();
            commands.spawn((
                kit.letters.text(font, &save.control.words, Color::WHITE),
                TextLayout::new(Justify::Left, LineBreak::NoWrap),
                ChildOf(holder),
            ));
        }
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
    let font = kit.font(part);
    let gem = (kit.pictures.game.side_glyph())
        .and_then(|name| kit.pictures.sized(&format!("{}/{name}.png", ui::GLYPH_DIR)));
    commands.entity(column).insert(Preview {
        font,
        colour: Color::srgb_from_array(part.colour),
        gem,
    });
}

/// The name box: its frame, and what's typed in it, in the size of the
/// list's rows, with an upright caret ([file-dialogs#name-box]).
///
/// [file-dialogs#name-box]: ../../../../../docs/spec/file-dialogs.toml
fn name_box(
    commands: &mut Commands,
    stage: Entity,
    (name, within): (&Widget, Rect),
    field: Field,
    kit: &mut Kit,
) -> Entity {
    let at = name.bounds(within);
    if let Some(view) = &name.view {
        laid::elements(commands, stage, view, within, kit);
    }
    let words = name.child("Label").and_then(Widget::label_part);
    let words_at = words.map_or(at, |w| w.bounds.place(at));
    let font = words.map(|w| kit.font(w)).unwrap_or_default();
    let colour = words.map_or(Color::WHITE, |w| Color::srgb_from_array(w.colour));
    let field = commands
        .spawn((
            Laid::over(
                Rect {
                    bottom: at.bottom,
                    ..words_at
                },
                Vec2::ZERO,
            ),
            Node {
                align_items: AlignItems::Center,
                overflow: Overflow::clip(),
                ..default()
            },
            Field {
                original: true,
                ..field
            },
            Button,
            Hovered::default(),
            ui::called(saves::NAME),
            ChildOf(stage),
        ))
        .id();
    commands.spawn((
        kit.letters.text(&font, "", colour),
        TextBackgroundColor(Color::NONE),
        TextLayout::new(Justify::Left, LineBreak::NoWrap),
        ChildOf(field),
    ));
    field
}

/// Shows each row's strip for how it stands: the selected one's, or the
/// hover one's under the pointer.
pub(super) fn show_rows(
    rows: Query<(&Hovered, &ui::Chosen, &Children), With<Row>>,
    mut strips: Query<(&Strip, &mut Visibility)>,
) {
    for (hovered, chosen, children) in &rows {
        let holding = [
            "ENABLED",
            if hovered.get() {
                "FOCUSED"
            } else {
                "UNFOCUSED"
            },
            "UNPRESSED",
            if chosen.0 { "SELECTED" } else { "UNSELECTED" },
        ];
        for &child in children {
            if let Ok((strip, mut shown)) = strips.get_mut(child) {
                shown.set_if_neq(ui::visible(strip.0.shown(&holding)));
            }
        }
    }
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
    letters: Res<Letters>,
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
    let text = |words: &str| {
        (
            letters.text(&look.font, words, look.colour),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_shows_the_strip_for_how_it_stands() {
        let mut app = App::new();
        app.add_systems(Update, show_rows);
        let strip = |when: &[&str]| ViewElement {
            name: "Child".into(),
            kind: None,
            bounds: Default::default(),
            when: when.iter().map(|w| w.to_string()).collect(),
            texture: None,
            colour: [1.0; 3],
            text: None,
            font: None,
            justify: None,
            tiles: None,
            scenes: Vec::new(),
            fields: Default::default(),
            children: Vec::new(),
        };
        let hover = app
            .world_mut()
            .spawn((Strip(strip(&["UNSELECTED", "FOCUSED"])), Visibility::Hidden))
            .id();
        let selected = app
            .world_mut()
            .spawn((Strip(strip(&["SELECTED"])), Visibility::Hidden))
            .id();
        let row = app
            .world_mut()
            .spawn((Hovered(false), ui::Chosen(true), Row))
            .add_children(&[hover, selected])
            .id();
        app.update();
        let shown = |app: &App, e| *app.world().get::<Visibility>(e).unwrap();
        assert_eq!(shown(&app, selected), Visibility::Inherited);
        assert_eq!(shown(&app, hover), Visibility::Hidden);
        app.world_mut()
            .entity_mut(row)
            .insert((Hovered(true), ui::Chosen(false)));
        app.update();
        assert_eq!(shown(&app, selected), Visibility::Hidden);
        assert_eq!(shown(&app, hover), Visibility::Inherited);
    }
}
