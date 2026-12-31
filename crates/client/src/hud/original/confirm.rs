//! Questions and notices as the original draws them, from its layouts' box
//! for the match or for the menus
//! ([message-boxes](../../../../docs/spec/message-boxes.toml#which)): the
//! tiled box sized to the question and centred on the screen, the
//! question's lines, what it has to fill in, and a row of the
//! layout's buttons. What's asked, and what each answer does, is the
//! [`Asking`](crate::confirm::Asking) both interfaces share; the box is
//! laid out as
//! [message-boxes](../../../../docs/spec/message-boxes.toml#size) has it.

use bevy::prelude::*;
use data::widgets::{Rect, SCREEN, ViewElement, Widget};

use super::laid::{self, Kit, Laid};
use super::{Drawing, widgets, windows};
use crate::Loaded;
use crate::components::{Described, Part};
use crate::confirm::{Answer, Asking, TextBox};
use crate::drawn::{self, Drawn, Picture};
use crate::transfer::{self, NumberBox};
use crate::ui::Surface;

const WIDGET: &str = "GameMessageBox";
const MENU_FILE: &str = "UI/Shared/message_box.tgi";
const MENU_WIDGET: &str = "SharedMessageBox";
const LABEL: &str = "MessageBoxLabel";
const NUMBER: &str = "MessageBoxNumericEditbox";
const TYPED: &str = "MessageBoxEditBox";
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
    pub entry: Option<Rect>,
    pub buttons: Vec<f32>,
    pub button_top: f32,
}

/// Lays out a box whose text is `text` across and down, with something
/// to fill in `entry` big if it has one, and `buttons` buttons
/// ([message-boxes](../../../../docs/spec/message-boxes.toml#size)).
pub(super) fn place(sizes: Sizes, text: Vec2, entry: Option<Vec2>, buttons: usize) -> Placed {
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
    let filled = entry.map_or(0.0, |n| n.y + spacing);
    let width = text.x.min(max.x - 2.0 * border);
    let height = text.y.min(max.y - 2.0 * border - row - filled).max(0.0);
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
        border + height + filled + row + border,
    )
    .clamp(min, max);
    let entry = entry.map(|n| {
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
        entry,
        buttons,
        button_top: border + height + filled + spacing,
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

/// What the box is drawn from, read from its layout: the match's as the
/// interface goes up.
#[derive(Resource)]
pub(super) struct Look {
    sizes: Sizes,
    frame: Option<ViewElement>,
    label: Option<ViewElement>,
    number: Option<Widget>,
    typed: Option<Widget>,
    button: Option<Widget>,
}

impl Look {
    /// The box called `name` among `widgets`, if it's there.
    fn of(widgets: &[Widget], name: &str) -> Option<Look> {
        let widget = widgets.iter().find(|w| w.name == name)?;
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
        Some(Look {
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
            typed: widget.child(TYPED).cloned(),
            button,
        })
    }
}

pub(super) fn read(mut commands: Commands, loaded: Res<Loaded>) {
    // Without the box in its layout, questions keep our look.
    if let Some(look) = Look::of(&loaded.game.game_widgets(), WIDGET) {
        commands.insert_resource(look);
    }
}

/// What a question has to fill in.
type Entries = (Option<&'static NumberBox>, Option<&'static TextBox>);

/// A question that's up and not drawn yet.
type Undrawn<'w, 's> = Query<'w, 's, (Entity, &'static Asking, Entries), Without<Drawn>>;

/// What a question has to fill in, and the layout's widget for it.
enum Entry<'a> {
    Number(NumberBox, &'a Widget),
    Typed(TextBox, &'a Widget),
}

impl Entry<'_> {
    fn widget(&self) -> &Widget {
        match self {
            Entry::Number(_, widget) | Entry::Typed(_, widget) => widget,
        }
    }
}

/// Draws each question that's up over the match and not drawn yet in the
/// original's look.
pub(super) fn draw(
    commands: Commands,
    look: Res<Look>,
    drawing: Drawing,
    questions: Undrawn,
    bodies: Query<&Children>,
    answers: Query<(), With<Answer>>,
    described: Described,
) {
    if !questions.is_empty() {
        draw_in(
            &look, commands, drawing, questions, bodies, answers, described,
        );
    }
}

/// [`draw`], over a menu, whose box is read as it's needed.
pub(super) fn draw_over_menu(
    commands: Commands,
    data: Option<Res<crate::Data>>,
    drawing: Drawing,
    questions: Undrawn,
    bodies: Query<&Children>,
    answers: Query<(), With<Answer>>,
    described: Described,
) {
    if questions.is_empty() {
        return;
    }
    let look = data.and_then(|data| Look::of(&data.0.menu_widgets(MENU_FILE), MENU_WIDGET));
    if let Some(look) = look {
        draw_in(
            &look, commands, drawing, questions, bodies, answers, described,
        );
    }
}

/// Draws `questions` as `look` has them, their buttons pressing their
/// answers.
fn draw_in(
    look: &Look,
    mut commands: Commands,
    mut drawing: Drawing,
    questions: Undrawn,
    bodies: Query<&Children>,
    answers: Query<(), With<Answer>>,
    described: Described,
) {
    drawing.draw(|kit| {
        for (root, question, (number, typed)) in &questions {
            // What has more put in it than the layout has a place for keeps
            // our look, which draws it.
            if bodies.get(question.body).is_ok_and(|b| !b.is_empty()) {
                continue;
            }
            let entry = match (number, typed) {
                (Some(&n), _) => look.number.as_ref().map(|w| Entry::Number(n, w)),
                (_, Some(&t)) => look.typed.as_ref().map(|w| Entry::Typed(t, w)),
                _ => None,
            };
            if entry.is_none() && (number.is_some() || typed.is_some()) {
                continue;
            }
            let parts = described.controls(root);
            let words = &question.words;
            let is_answer = |part: &Part| answers.contains(part.entity);
            boxed(
                &mut commands,
                root,
                words,
                entry,
                (&parts, is_answer),
                look,
                kit,
            );
            // Nothing's drawn behind the box.
            commands.entity(root).insert((Drawn, Surface::Clear));
        }
    });
}

/// Draws `words` over `root` in the original's look, with what it
/// has to fill in. `parts` are its controls, and which are answers, in order.
fn boxed(
    commands: &mut Commands,
    root: Entity,
    words: &str,
    entry: Option<Entry>,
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
    let entry_size = entry.as_ref().map(|entry| {
        let at = entry.widget().bounds(Rect::SCREEN);
        Vec2::new(at.width(), at.height())
    });
    let placed = place(look.sizes, text, entry_size, offered.len());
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
        let label = justified(label, words.len());
        let words = words.join("\n");
        let text_at = Laid::over(within(placed.text), Vec2::ZERO);
        laid::label(commands, stage, text_at, &label, words, kit);
    }
    if let (Some(entry), Some(at)) = (entry, placed.entry) {
        let at = within(at);
        match entry {
            Entry::Number(number, widget) => {
                number_box(commands, stage, (widget, at), number, parts, kit);
            }
            Entry::Typed(typed, widget) => {
                text_box(commands, stage, (widget, at), typed, parts, kit)
            }
        }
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
            let over = ((0.0, size.x), size.y);
            laid::says(commands, id, over, label, &answer.control.words, kit);
        }
    }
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
            let at = button.bounds(at);
            let over = ((0.0, at.width()), at.height());
            laid::says(commands, id, over, label, &step.control.words, kit);
        }
    }
}

/// Draws `typed` as `widget` over `at`, its control among `parts`.
fn text_box(
    commands: &mut Commands,
    stage: Entity,
    (widget, at): (&Widget, Rect),
    typed: TextBox,
    parts: &[Part],
    kit: &mut Kit,
) {
    let Some(part) = parts.iter().find(|part| part.entity == typed.control) else {
        return;
    };
    // Its size is its layout's, and its place the box's.
    let own = widget.bounds(Rect::SCREEN);
    let within = Rect {
        left: at.left - own.left,
        top: at.top - own.top,
        right: at.left - own.left + SCREEN[0],
        bottom: at.top - own.top + SCREEN[1],
    };
    let field = typed.field(&part.control.words);
    typed.takes(&mut widgets::edit_box(
        commands,
        stage,
        (widget, within),
        field,
        kit,
    ));
}

/// `label` as a question of `lines` lines is set: one line is centred
/// whatever the label's own justify
/// ([message-boxes](../../../../docs/spec/message-boxes.toml#text-place)).
fn justified(label: &ViewElement, lines: usize) -> ViewElement {
    let mut label = label.clone();
    if lines == 1 {
        label.justify = Some("CENTER".into());
    }
    label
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

    /// The examples of [message-boxes#text-field].
    ///
    /// [message-boxes#text-field]: ../../../../docs/spec/message-boxes.toml
    #[test]
    fn a_text_field_goes_centred_between_the_text_and_the_buttons() {
        let aa = Sizes {
            border: 53.0,
            spacing: 54.0,
            ..STOCK
        };
        let k2 = Sizes {
            border: 36.0,
            spacing: 10.0,
            min: Vec2::new(417.0, 146.0),
            button: Vec2::new(174.0, 55.0),
            ..STOCK
        };
        for (sizes, line, field, size, at, buttons, top) in [
            (
                aa,
                15.0,
                [382.0, 30.0],
                [524.0, 305.0],
                [71.0, 122.0],
                [53.0, 289.0],
                206.0,
            ),
            (
                k2,
                17.0,
                [256.0, 20.0],
                [430.0, 184.0],
                [87.0, 63.0],
                [36.0, 220.0],
                93.0,
            ),
        ] {
            let p = place(sizes, Vec2::new(100.0, line), Some(field.into()), 2);
            let entry = p.entry.unwrap();
            assert_eq!(p.size, Vec2::from(size));
            assert_eq!([entry.left, entry.top], at);
            assert_eq!((p.buttons, p.button_top), (buttons.to_vec(), top));
        }
    }

    #[test]
    fn a_number_box_goes_centred_between_the_text_and_the_buttons() {
        let number = Some(Vec2::new(449.0, 36.0));
        let p = place(STOCK, Vec2::new(100.0, 15.0), number, 2);
        assert_eq!(p.size, Vec2::new(518.0, 293.0));
        let at = p.entry.unwrap();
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

    /// The menus' box, its words set to the left, with a button.
    const BOX: &str = "[Template ViewElement]\n{\n\tstring when = null\n\tstring L = 0\n}\n\
        [Template LabelVE Inherit=ViewElement]\n{\n\ttype = LABEL\n\tstring text = NULL\n}\n\
        [Template Widget]\n{\n\tmax_child_count = 5\n\t[View Template=ViewElement]\n}\n\
        [Template LabelWidget Inherit=Widget]\n{\n\ttype = LABEL\n\t[Label Template=LabelVE]\n}\n\
        [SharedMessageBox Template=Widget]\n{\n\tborder_size = 36\n\
        \t[MessageBoxLabel Template=LabelWidget]\n\t{\n\t\t[Label]\n\t\tjustify = LEFT\n\t}\n\
        \t[MessageBoxButton Template=Widget]\n\t{\n\t\t[View]\n\t\t{\n\t\t\tR = +150\n\t\t\tB = +37\n\t\t}\n\
        \t\t[MessageBoxButtonLabel Template=LabelWidget]\n\t}\n}\n";

    /// Runs `with` on a made-up game's data that holds the menus' [`BOX`].
    fn with_box(name: &str, with: impl FnOnce(crate::Data)) {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let autoexec = "adddepot data/\n";
        for (path, text) in [
            ("Data.rwd", ""),
            ("startup/autoexec.txt", autoexec),
            (&format!("data/{MENU_FILE}"), BOX),
        ] {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        }
        let game = data::GameData::open(&dir).unwrap();
        with(crate::Data(std::sync::Arc::new(game)));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_question_over_a_menu_is_drawn_from_the_menus_box() {
        with_box("menu-question", |data| {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins)
                .insert_resource(data)
                .init_resource::<Assets<Image>>()
                .init_resource::<Assets<bevy::text::Font>>()
                .add_systems(Update, draw_over_menu);
            let ask = |app: &mut App| {
                let words = crate::confirm::Words::default();
                let mut commands = app.world_mut().commands();
                let screen = crate::Screen::MainMenu;
                let nothing = crate::confirm::nothing;
                let asked =
                    crate::confirm::confirm(&mut commands, &words, screen, "Quit?", nothing);
                app.world_mut().flush();
                asked
            };
            let asked = ask(&mut app);
            // One with a field in it is left for our look to draw.
            let typed = ask(&mut app);
            app.world_mut().spawn(ChildOf(typed.dialog()));
            app.update();
            let world = app.world_mut();
            assert!(world.entity(asked.root()).contains::<Drawn>());
            assert!(!world.entity(typed.root()).contains::<Drawn>());
            let mut texts = world.query::<&Text>();
            assert!(texts.iter(world).any(|t| t.0 == "Quit?"));
            let mut buttons = world.query::<&crate::drawn::Draws>();
            assert_eq!(buttons.iter(world).count(), 2);
        });
    }

    #[test]
    fn a_one_line_question_is_centred_whatever_its_label_says() {
        with_box("one-line", |data| {
            let look = Look::of(&data.0.menu_widgets(MENU_FILE), MENU_WIDGET).unwrap();
            assert_eq!(look.sizes.border, 36.0);
            assert_eq!(look.sizes.button, Vec2::new(150.0, 37.0));
            let label = look.label.unwrap();
            assert_eq!(label.justify.as_deref(), Some("LEFT"));
            assert_eq!(justified(&label, 1).justify.as_deref(), Some("CENTER"));
            assert_eq!(justified(&label, 2), label);
        });
    }
}
