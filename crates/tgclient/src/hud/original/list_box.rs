//! The layouts' list boxes ([interface](../../../../../docs/spec/interface.toml#list-boxes)):
//! rows one above another, each a button for a control described elsewhere,
//! with a mark behind the one selected and the one under the pointer, and a
//! scroll bar once there are more than fit.

use bevy::ecs::system::EntityCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::laid::{self, Kit, Laid, Listed};
use crate::ui::Chosen;

/// How each of its rows looks.
const ROW_LOOK: &str = "ItemLook";

/// A list box that's been drawn, for its rows to be added to.
pub(crate) struct ListBox {
    column: Entity,
    /// A row's width and height.
    size: Vec2,
    /// The marks' pictures, and where each goes on its row.
    marks: Vec<(ViewElement, Handle<Image>, Rect)>,
    /// How a row's words are lettered, and where they go on it.
    words: Option<(ViewElement, Rect)>,
}

impl ListBox {
    /// Draws `widget`, placed `within` its parent, for `count` rows, scrolled
    /// to the one `selected`.
    pub(crate) fn draw(
        commands: &mut Commands,
        parent: Entity,
        (widget, within): (&Widget, Rect),
        (count, selected): (usize, Option<usize>),
        kit: &mut Kit,
    ) -> ListBox {
        let fitted = Fitted::of(widget, within);
        let (at, tall) = (fitted.at, fitted.tall);
        if let Some(view) = &widget.view {
            for child in &view.children {
                laid::elements(commands, parent, child, at, kit);
            }
        }
        let bar = laid::scroll_bar(widget).map(|b| (b, b.bounds(at)));
        let items_at = Rect {
            left: at.left,
            top: at.top + fitted.offset,
            // Clear of the bar, for that to be pressed.
            right: bar.map_or(at.right, |(_, bar)| bar.left),
            bottom: at.top + fitted.offset + fitted.rows as f32 * tall,
        };
        let listed = Listed {
            shown: fitted.rows,
            tall,
            first: selected.map_or(0, |s| first_shown(count, fitted.rows, s)),
        };
        let column = laid::scroller(commands, parent, items_at, bar, Some(listed), kit.pictures);
        let row = Rect {
            left: 0.0,
            top: 0.0,
            right: at.width(),
            bottom: tall,
        };
        let look = widget.child(ROW_LOOK);
        let look_at = look.map_or(row, |l| l.bounds(row));
        let marks = (look.and_then(|l| l.view.as_ref()).into_iter())
            .flat_map(|v| &v.children)
            .filter_map(|mark| {
                // A strip's squeezed to the row's height, not left at its own.
                let at = mark.bounds.place(look_at);
                let (image, _) = laid::picture(mark, at, kit.pictures)?;
                Some((mark.clone(), image, at))
            })
            .collect();
        let words = (look.and_then(Widget::label_part))
            .map(|part| (part.clone(), part.bounds.place(look_at)));
        ListBox {
            column,
            size: Vec2::new(items_at.width(), tall),
            marks,
            words,
        }
    }

    /// Adds a row saying `words` in `colour`.
    pub(crate) fn row<'a>(
        &self,
        commands: &'a mut Commands,
        words: &str,
        colour: Color,
        kit: &mut Kit,
    ) -> EntityCommands<'a> {
        let row = commands
            .spawn((
                Laid {
                    width: Some(self.size.x),
                    height: Some(self.size.y),
                    ..default()
                },
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
                Button,
                Hovered::default(),
                Chosen(false),
                ChildOf(self.column),
            ))
            .id();
        for (mark, image, at) in &self.marks {
            laid::look(commands, row, image.clone(), *at, vec![mark.clone()]);
        }
        if let Some((part, at)) = &self.words {
            let part = ViewElement {
                colour: colour.to_srgba().to_f32_array_no_alpha(),
                ..part.clone()
            };
            laid::one_line(commands, row, *at, &part, words, kit);
        }
        commands.entity(row)
    }
}

/// How a list box is fitted to its layout
/// ([interface](../../../../../docs/spec/interface.toml#list-box-rows)).
#[derive(Debug, PartialEq)]
struct Fitted {
    /// Where it goes.
    at: Rect,
    /// How many rows fit, and how tall each is.
    rows: usize,
    tall: f32,
    /// The space above its rows and below them.
    offset: f32,
}

impl Fitted {
    fn of(widget: &Widget, within: Rect) -> Fitted {
        let number = |key: &str, or: f32| widget.fields.number(key).unwrap_or(or);
        let tall = number("item_height", laid::ROW).max(1.0);
        let offset = number("vertical_item_offset", 0.0);
        let at = widget.bounds(within);
        let fixed = widget.fields.flag("resize_to_fit") == Some(false);
        let wanted = number("num_visible_items", 1.0) * tall + 2.0 * offset;
        let height = match fixed {
            true => at.height(),
            false => wanted.min(within.bottom - at.top),
        };
        let rows = ((height - 2.0 * offset) / tall).floor().max(1.0);
        let bottom = match fixed {
            true => at.bottom,
            false => at.top + rows * tall + 2.0 * offset,
        };
        Fitted {
            at: Rect { bottom, ..at },
            rows: rows as usize,
            tall,
            offset,
        }
    }
}

/// The first row shown of a list of `count` that fits `rows`, just filled,
/// for the one `selected` to be in view
/// ([interface](../../../../../docs/spec/interface.toml#list-box-scroll-to-selected)).
fn first_shown(count: usize, rows: usize, selected: usize) -> usize {
    match selected < rows {
        true => 0,
        false => (selected - (rows - 1) / 2).min(count.saturating_sub(rows)),
    }
}

#[cfg(test)]
mod tests {
    use tgdata::widgets::{Bounds, Edge, Fields};

    use super::*;

    /// A list box `down` from its parent's top and, if given, `high`.
    fn list(down: f32, high: Option<f32>, fields: &[(&str, &str)]) -> Widget {
        let stock = [("item_height", "20"), ("vertical_item_offset", "10")];
        let fields = stock.iter().chain(fields);
        Widget {
            name: "List".into(),
            kind: None,
            visible: true,
            view: Some(ViewElement {
                name: "View".into(),
                kind: None,
                bounds: Bounds {
                    top: Edge::Start(down),
                    bottom: high.map_or(Edge::End(0.0), Edge::Past),
                    ..default()
                },
                when: Vec::new(),
                texture: None,
                colour: [1.0; 3],
                text: None,
                font: None,
                justify: None,
                tiles: None,
                scenes: Vec::new(),
                children: Vec::new(),
                fields: Fields::default(),
            }),
            parts: Vec::new(),
            children: Vec::new(),
            videos: Vec::new(),
            fields: Fields(
                fields
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            ),
        }
    }

    fn parent(high: f32) -> Rect {
        Rect {
            left: 0.0,
            top: 0.0,
            right: 300.0,
            bottom: high,
        }
    }

    /// The spec's own examples.
    #[test]
    fn a_list_box_shows_the_rows_that_fit() {
        let fixed = [("resize_to_fit", "false"), ("num_visible_items", "23")];
        let fitted = Fitted::of(&list(19.0, Some(347.0), &fixed), parent(377.0));
        assert_eq!((fitted.rows, fitted.at.height()), (16, 347.0));

        let twenty = list(15.0, None, &[("num_visible_items", "20")]);
        let fitted = Fitted::of(&twenty, parent(394.0));
        assert_eq!((fitted.rows, fitted.at.height()), (17, 360.0));
        let fitted = Fitted::of(&twenty, parent(459.0));
        assert_eq!((fitted.rows, fitted.at.height()), (20, 420.0));

        let short = Fitted::of(&twenty, parent(20.0));
        assert_eq!(short.rows, 1);
    }

    #[test]
    fn a_list_box_opens_with_the_row_selected_in_view() {
        assert_eq!(first_shown(21, 16, 15), 0);
        // As far as the list goes, as the spec's example has it.
        assert_eq!(first_shown(21, 16, 20), 5);
        // Otherwise about the middle.
        assert_eq!(first_shown(100, 16, 50), 43);
    }
}
