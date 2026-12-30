//! Questions and notices asked over the match as the original draws them,
//! from its layout's `GameMessageBox`: the tiled box sized to the question
//! and centred on the screen, the question's lines, its number box where it
//! has one, and a row of the layout's buttons. What's asked, and what each
//! answer does, is the [`Asking`](crate::confirm::Asking) both interfaces
//! share; the box is laid out as [message-boxes](../../../../docs/spec/message-boxes.toml#size) has it.

use bevy::prelude::*;
use tgdata::widgets::{Rect, SCREEN, ViewElement, Widget};

use super::laid::{self, Kit, Laid};
use super::{Drawing, widgets, windows};
use crate::Loaded;
use crate::components::{Described, Part};
use crate::confirm::{Answer, Asking};
use crate::drawn::{self, Drawn, Picture};
use crate::transfer::{self, NumberBox};
use crate::ui::Surface;

const WIDGET: &str = "GameMessageBox";
const LABEL: &str = "MessageBoxLabel";
const NUMBER: &str = "MessageBoxNumericEditbox";
const NUMBER_TYPED: &str = "Editbox";
const NUMBER_MORE: &str = "UpButton";
const NUMBER_LESS: &str = "DownButton";
const STEP_LABEL: &str = "Client";
const BUTTON: &str = "MessageBoxButton";
const BUTTON_LABEL: &str = "MessageBoxButtonLabel";

/// The box's sizes, read from its layout, in layout units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sizes {
    pub border: f32,
    pub spacing: f32,
    pub min: Vec2,
    pub max: Vec2,
    pub button: Vec2,
}

/// The stock sizes, for a layout that lacks them
/// ([message-boxes](../../../../docs/spec/message-boxes.toml#values)).
const STOCK: Sizes = Sizes {
    border: 48.0,
    spacing: 50.0,
    min: Vec2::new(518.0, 203.0),
    max: Vec2::new(800.0, 600.0),
    button: Vec2::new(182.0, 46.0),
};

/// Where a box's parts go, within the box, and how big it is.
#[derive(Debug, PartialEq)]
pub(super) struct Placed {
    pub size: Vec2,
    pub text: Rect,
    pub number: Option<Rect>,
    pub buttons: Vec<f32>,
    pub button_top: f32,
}

/// Lays out a box whose text is `text` across and down, with a number
/// box `number` big if it has one, and `buttons` buttons
/// ([message-boxes](../../../../docs/spec/message-boxes.toml#size)).
pub(super) fn place(sizes: Sizes, text: Vec2, number: Option<Vec2>, buttons: usize) -> Placed {
    let Sizes {
        border,
        spacing,
        min,
        max,
        button,
    } = sizes;
    let row = match buttons {
        0 => 0.0,
        _ => button.y + spacing,
    };
    let entry = number.map_or(0.0, |n| n.y + spacing);
    let width = text.x.min(max.x - 2.0 * border);
    let height = text.y.min(max.y - 2.0 * border - row - entry).max(0.0);
    // Two or three spread from the left border to the text's right edge,
    // a button and a spacing apart at least.
    let step = match buttons {
        0 | 1 => 0.0,
        n => ((width - button.x) / (n - 1) as f32).max(button.x + spacing),
    };
    let row_width = match buttons {
        0 => 0.0,
        n => step * (n - 1) as f32 + button.x,
    };
    let content = width.max(row_width);
    let size = Vec2::new(
        content + 2.0 * border,
        border + height + entry + row + border,
    )
    .clamp(min, max);
    let number = number.map(|n| {
        let left = (size.x - n.x) / 2.0;
        let top = border + height + spacing;
        Rect {
            left,
            top,
            right: left + n.x,
            bottom: top + n.y,
        }
    });
    let buttons = match buttons {
        0 => vec![],
        1 => vec![(size.x - button.x) / 2.0],
        n => (0..n).map(|i| border + step * i as f32).collect(),
    };
    Placed {
        size,
        text: Rect {
            left: border,
            top: border,
            right: size.x - border,
            bottom: border + height,
        },
        number,
        buttons,
        button_top: border + height + entry + spacing,
    }
}

/// `words` broken into lines no wider than `width`, as `measure` measures
/// them, at their own line breaks, then between words, and within a word only
/// where it's wider than a line.
pub(super) fn lines(words: &str, width: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for given in words.split('\n') {
        let mut line = String::new();
        for word in given.split(' ') {
            let longer = match line.is_empty() {
                true => word.to_string(),
                false => format!("{line} {word}"),
            };
            if !line.is_empty() && measure(&longer) > width {
                lines.push(std::mem::replace(&mut line, word.to_string()));
            } else {
                line = longer;
            }
            while let Some(cut) = over(&line, width, &measure) {
                let rest = line.split_off(cut);
                lines.push(std::mem::replace(&mut line, rest));
            }
        }
        lines.push(line);
    }
    lines
}

/// Where `word` is cut to fit `width`, one character at the least, if it's
/// wider.
fn over(word: &str, width: f32, measure: impl Fn(&str) -> f32) -> Option<usize> {
    if measure(word) <= width {
        return None;
    }
    let cuts = word.char_indices().map(|(i, _)| i).skip(1);
    let mut cuts = cuts.peekable();
    let first = *cuts.peek()?;
    Some(
        cuts.take_while(|&i| measure(&word[..i]) <= width)
            .last()
            .unwrap_or(first),
    )
}

/// What the box is drawn from, read from its layout as the interface goes
/// up.
#[derive(Resource)]
pub(super) struct Look {
    sizes: Sizes,
    frame: Option<ViewElement>,
    label: Option<ViewElement>,
    number: Option<Widget>,
    button: Option<Widget>,
}

pub(super) fn read(mut commands: Commands, loaded: Res<Loaded>) {
    let widgets = loaded.game.game_widgets();
    // Without the box in its layout, questions keep our look.
    let Some(widget) = widgets.iter().find(|w| w.name == WIDGET) else {
        return;
    };
    let pair = |key: &str, or: Vec2| {
        let value = widget.fields.value(key);
        let mut parts = value.into_iter().flat_map(|v| v.split(','));
        let mut next = || parts.next().and_then(|p| p.trim().parse().ok());
        match (next(), next()) {
            (Some(x), Some(y)) => Vec2::new(x, y),
            _ => or,
        }
    };
    let number = |key: &str, or: f32| widget.fields.number(key).unwrap_or(or);
    let button = widget.child(BUTTON).cloned();
    let button_size = (button.as_ref())
        .map(|b| b.bounds(Rect::SCREEN))
        .map_or(STOCK.button, |at| Vec2::new(at.width(), at.height()));
    commands.insert_resource(Look {
        sizes: Sizes {
            border: number("border_size", STOCK.border),
            spacing: number("widget_spacing", STOCK.spacing),
            min: pair("minimum_size", STOCK.min),
            max: pair("maximum_size", STOCK.max),
            button: button_size,
        },
        frame: widget.view.clone(),
        label: widget.child(LABEL).and_then(|l| l.label_part().cloned()),
        number: widget.child(NUMBER).cloned(),
        button,
    });
}

/// Draws each question that's up and not drawn yet in the original's
/// look, its buttons pressing its answers.
pub(super) fn draw(
    mut commands: Commands,
    look: Res<Look>,
    mut drawing: Drawing,
    questions: Query<(Entity, &Asking, Option<&NumberBox>), Without<Drawn>>,
    bodies: Query<&Children>,
    answers: Query<(), With<Answer>>,
    described: Described,
) {
    if questions.is_empty() {
        return;
    }
    drawing.draw(|kit| {
        for (root, question, number) in &questions {
            // What has more put in it than the layout has a place for keeps
            // our look, which draws it.
            if bodies.get(question.body).is_ok_and(|b| !b.is_empty()) {
                continue;
            }
            let number = match (number, &look.number) {
                (Some(&number), Some(widget)) => Some((number, widget)),
                (Some(_), None) => continue,
                (None, _) => None,
            };
            let parts = described.controls(root);
            let words = &question.words;
            let is_answer = |part: &Part| answers.contains(part.entity);
            boxed(
                &mut commands,
                root,
                words,
                number,
                (&parts, is_answer),
                &look,
                kit,
            );
            // Nothing's drawn behind the box.
            commands.entity(root).insert((Drawn, Surface::Clear));
        }
    });
}

/// Draws `words` over `root` in the original's look, with its number box
/// if it has one. `parts` are its controls, and which are answers, in order.
fn boxed(
    commands: &mut Commands,
    root: Entity,
    words: &str,
    number: Option<(NumberBox, &Widget)>,
    (parts, is_answer): (&[Part], impl Fn(&Part) -> bool),
    look: &Look,
    kit: &mut Kit,
) {
    let offered: Vec<&Part> = parts.iter().filter(|&p| is_answer(p)).collect();
    let stage = windows::stage(commands, root);
    commands.entity(stage).insert(Picture);
    let (font, line) = match &look.label {
        Some(label) => {
            let font = kit.font(label);
            let line = kit.letters.measure(&font, "").1;
            (Some(font), line)
        }
        None => (None, 0.0),
    };
    let broken = match &font {
        Some(font) => lines(words, look.sizes.max.x, |l| kit.letters.measure(font, l).0),
        None => vec![],
    };
    let widest = (broken.iter())
        .filter_map(|l| Some(kit.letters.measure(font.as_deref()?, l).0))
        .fold(0.0, f32::max);
    let text = Vec2::new(widest, line * broken.len() as f32);
    let number_size = number.map(|(_, widget)| {
        let at = widget.bounds(Rect::SCREEN);
        Vec2::new(at.width(), at.height())
    });
    let placed = place(look.sizes, text, number_size, offered.len());
    let corner = (Vec2::from(SCREEN) - placed.size) / 2.0;
    let at = Rect {
        left: corner.x,
        top: corner.y,
        right: corner.x + placed.size.x,
        bottom: corner.y + placed.size.y,
    };
    let within = |r: Rect| Rect {
        left: at.left + r.left,
        top: at.top + r.top,
        right: at.left + r.right,
        bottom: at.top + r.bottom,
    };
    // Clicks on the box are kept off the map, which takes the rest.
    commands.spawn((
        Laid::over(at, Vec2::ZERO),
        Node::default(),
        crate::ui::Blocks,
        ChildOf(stage),
    ));
    if let Some(frame) = &look.frame {
        laid::elements(commands, stage, frame, at, kit);
    }
    if let Some(label) = &look.label {
        // Drawn broken to fit its area, which may take more lines than
        // the box was sized for ([message-boxes](../../../../docs/spec/message-boxes.toml#text-drawn-lines)).
        let area = placed.text.right - placed.text.left;
        let words = match &font {
            Some(font) => lines(words, area, |l| kit.letters.measure(font, l).0),
            None => vec![],
        };
        let words = words.join("\n");
        let text_at = Laid::over(within(placed.text), Vec2::ZERO);
        laid::label(commands, stage, text_at, label, words, kit);
    }
    if let (Some((number, widget)), Some(at)) = (number, placed.number) {
        number_box(commands, stage, (widget, within(at)), number, parts, kit);
    }
    let Some(button) = &look.button else {
        return;
    };
    let label = button.child(BUTTON_LABEL).and_then(Widget::label_part);
    let size = look.sizes.button;
    for (&left, answer) in placed.buttons.iter().zip(offered) {
        let button_at = within(Rect {
            left,
            top: placed.button_top,
            right: left + size.x,
            bottom: placed.button_top + size.y,
        });
        let id = &answer.control.id;
        let mut drawing = laid::button(commands, stage, (button, button_at), id, false, kit);
        drawn::draws(&mut drawing, answer.entity);
        let id = drawing.id();
        if let Some(label) = label {
            says(commands, id, size, label, &answer.control.words, kit);
        }
    }
}

/// Has `button`, `size` big, say `words` in its middle, lettered as `label`
/// is.
fn says(
    commands: &mut Commands,
    button: Entity,
    size: Vec2,
    label: &ViewElement,
    words: &str,
    kit: &mut Kit,
) {
    let over = Rect {
        left: 0.0,
        top: 0.0,
        right: size.x,
        bottom: size.y,
    };
    let over = Laid::over(over, Vec2::ZERO);
    let holder = laid::label(commands, button, over, label, words.to_string(), kit);
    commands.entity(holder).insert(Node {
        align_items: AlignItems::Center,
        justify_content: JustifyContent::Center,
        ..default()
    });
}

/// Draws `number` as `widget` over `at`, its controls among `parts`: the
/// box its amount is typed in, and the buttons that step it.
fn number_box(
    commands: &mut Commands,
    stage: Entity,
    (widget, at): (&Widget, Rect),
    number: NumberBox,
    parts: &[Part],
    kit: &mut Kit,
) {
    let part = |control: Entity| parts.iter().find(|part| part.entity == control);
    for element in widget.view.iter().flat_map(|v| &v.children) {
        laid::elements(commands, stage, element, at, kit);
    }
    if let (Some(typed), Some(amount)) = (widget.child(NUMBER_TYPED), part(number.amount)) {
        let field = transfer::typing(&amount.control.words);
        let mut field = widgets::edit_box(commands, stage, (typed, at), field, kit);
        transfer::takes(&mut field, amount.entity);
    }
    for (name, control) in [(NUMBER_MORE, number.more), (NUMBER_LESS, number.less)] {
        let (Some(button), Some(step)) = (widget.child(name), part(control)) else {
            continue;
        };
        // Its words are its control's, not the layout's stand-in.
        let mut plain = button.clone();
        plain.children.retain(|c| c.name != STEP_LABEL);
        let id = &step.control.id;
        let mut drawing = laid::button(commands, stage, (&plain, at), id, false, kit);
        drawn::draws(&mut drawing, step.entity);
        let id = drawing.id();
        if let Some(label) = button.child(STEP_LABEL).and_then(Widget::label_part) {
            let over = button.bounds(at);
            let size = Vec2::new(over.width(), over.height());
            says(commands, id, size, label, &step.control.words, kit);
        }
    }
}

/// Forgets the box's layout as the original's interface comes down.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(text: [f32; 2], buttons: usize) -> Placed {
        place(STOCK, Vec2::from(text), None, buttons)
    }

    #[test]
    fn a_short_confirmation_is_held_at_the_least_size() {
        let p = placed([100.0, 15.0], 2);
        assert_eq!(p.size, Vec2::new(518.0, 207.0));
        assert_eq!(p.buttons, [48.0, 280.0]);
        assert_eq!(p.button_top, 113.0);
        assert_eq!((Vec2::from(SCREEN) - p.size) / 2.0, Vec2::new(253.0, 280.5));
    }

    #[test]
    fn wide_text_spreads_the_buttons_to_its_edges() {
        let p = placed([600.0, 30.0], 2);
        assert_eq!(p.size, Vec2::new(696.0, 222.0));
        assert_eq!(p.buttons, [48.0, 466.0]);
        assert_eq!(p.button_top, 128.0);
    }

    #[test]
    fn a_single_button_is_centred_on_the_box() {
        let p = placed([300.0, 30.0], 1);
        assert_eq!(p.size, Vec2::new(518.0, 222.0));
        assert_eq!(p.buttons, [168.0]);
        assert_eq!(p.button_top, 128.0);
    }

    #[test]
    fn text_is_held_within_the_most_the_box_allows() {
        let p = placed([900.0, 900.0], 2);
        assert_eq!(p.size, Vec2::new(800.0, 600.0));
        assert_eq!(p.text.right - p.text.left, 704.0);
        assert_eq!(p.text.bottom - p.text.top, 600.0 - 96.0 - 96.0);
    }

    #[test]
    fn a_number_box_goes_centred_between_the_text_and_the_buttons() {
        let number = Some(Vec2::new(449.0, 36.0));
        let p = place(STOCK, Vec2::new(100.0, 15.0), number, 2);
        assert_eq!(p.size, Vec2::new(518.0, 293.0));
        let at = p.number.unwrap();
        assert_eq!((at.left, at.top), (34.5, 113.0));
        assert_eq!((at.right, at.bottom), (483.5, 149.0));
        assert_eq!(p.button_top, 199.0);
        // Text too tall for the box is cut to leave it room.
        let p = place(STOCK, Vec2::new(100.0, 900.0), number, 2);
        assert_eq!(p.size.y, 600.0);
        assert_eq!(p.text.bottom - p.text.top, 600.0 - 96.0 - 96.0 - 86.0);
    }

    #[test]
    fn lines_break_between_words_and_where_given() {
        let measure = |l: &str| l.len() as f32;
        let broken = lines("one two three\nfour", 8.0, measure);
        assert_eq!(broken, ["one two", "three", "four"]);
        // A word wider than a line starts one, and is broken to fit.
        assert_eq!(
            lines("x abcdefghij y", 8.0, measure),
            ["x", "abcdefgh", "ij y"]
        );
        assert_eq!(lines("ab", 0.5, measure), ["a", "b"]);
    }
}
