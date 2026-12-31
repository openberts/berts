//! The layouts' widgets that are used in more ways than a push button is:
//! switches, sliders, dropdowns and the lists they open, and boxes to type
//! in. Each is drawn for a control described elsewhere.

use bevy::ecs::system::EntityCommands;
use bevy::picking::events::{
    PointerCancel, PointerDrag, PointerDragEnd, PointerDragStart, PointerPress, PointerRelease,
};
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed, RelativeCursorPosition};
use bevy::ui_widgets::{Button, ValueChange};
use data::widgets::{Rect, ViewElement, Widget};

use super::laid::{self, Kit, Laid};
use super::lettering::LayoutScale;
use crate::components::Level;
use crate::drawn::{self, Draws, Reads};
use crate::fields::Field;
use crate::ui::{Click, Ink, Shown};

/// A dropdown's choice as it shows closed.
const SELECTED: &str = "SelectedItem";
/// The kind of the list it opens, and how each of its rows looks.
const LIST: &str = "LISTBOX";
const LIST_ROW: &str = "ItemLook";
/// What a dropdown's pictures are drawn in while its list is open, and
/// while it isn't.
const OPEN: &str = "OPEN";
const CLOSED: &str = "CLOSED";
/// Where an edit box shows what's typed.
const TYPED: &str = "Label";

/// A switch over `at`, lit as it's chosen, saying `said` where it's given
/// in place of its layout's words.
pub(crate) fn switch<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    (widget, at): (&Widget, Rect),
    said: Option<&str>,
    kit: &mut Kit,
) -> EntityCommands<'a> {
    let button = laid::pressable(commands, parent, (widget, at), Click::TOGGLE);
    let own = at.own();
    for child in widget.view.iter().flat_map(|v| &v.children) {
        laid::looks(commands, button, child, own, said, kit);
    }
    commands.entity(button)
}

/// How a slider's grip moves along it, in the layouts' pixels.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Slides {
    /// Where the stretch it can be used along starts and ends:
    /// [interface](../../../../../docs/spec/interface.toml#slider-track-press).
    from: f32,
    to: f32,
    /// How wide the whole slider is, and its grip.
    width: f32,
    length: f32,
    grip: Entity,
}

impl Slides {
    /// The stretch `widget`, `width` wide, can be used along.
    fn stretch(widget: &Widget, width: f32) -> (f32, f32) {
        let pair = |key: &str, or: (f32, f32)| {
            let value = widget.fields.value(key).and_then(|v| v.split_once(','));
            let number = |v: &str| v.trim().parse::<f32>().ok();
            value
                .and_then(|(a, b)| Some((number(a)?, number(b)?)))
                .unwrap_or(or)
        };
        let share = pair("usage_area_pcg", (0.0, 1.0));
        let moved = pair("usage_area_absolute", (0.0, 0.0));
        (share.0 * width + moved.0, share.1 * width + moved.1)
    }

    /// The share a press `along` the slider, from 0 to 1, moves it to.
    fn pressed(&self, along: f32) -> f32 {
        let stretch = (self.to - self.from).max(1.0);
        ((along * self.width - self.from) / stretch).clamp(0.0, 1.0)
    }

    /// How far its grip can go.
    fn travel(&self) -> f32 {
        (self.to - self.from - self.length).max(0.0)
    }

    /// Where its grip starts while it's `share` along.
    fn grip_at(&self, share: f32) -> f32 {
        self.from + share * self.travel()
    }
}

/// A slider's grip, dragged to move it, and how far along the slider was as
/// the drag in hand began.
#[derive(Component)]
pub(crate) struct SlideGrip {
    slider: Entity,
    from: Option<f32>,
}

/// A slider over `at` for `control`, with what it's at and what its ends
/// are called where its layout shows them.
pub(crate) fn slider(
    commands: &mut Commands,
    parent: Entity,
    (widget, at): (&Widget, Rect),
    (control, level, ends): (Entity, &Level, &[String; 2]),
    kit: &mut Kit,
) {
    let own = at.own();
    let (from, to) = Slides::stretch(widget, own.right);
    let slider = commands
        .spawn((
            Laid::over(at, Vec2::ZERO),
            Node::default(),
            Hovered::default(),
            crate::ui::Blocks,
            RelativeCursorPosition::default(),
            ChildOf(parent),
        ))
        .id();
    let click = Click::SLIDER.named(widget.fields.value("sound_clicked"));
    if let Some(click) = click {
        commands.entity(slider).insert(click);
    }
    for child in widget.view.iter().flat_map(|v| &v.children) {
        laid::looks(commands, slider, child, own, None, kit);
    }
    let along = Rect {
        left: from,
        right: to,
        ..own
    };
    if let Some(track) = widget.parts.iter().find(|p| p.name == "Background") {
        laid::looks(commands, slider, track, along, None, kit);
    }
    let shows = |key: &str| {
        let value = widget.fields.value(key);
        value.is_some_and(|v| v.eq_ignore_ascii_case("true"))
    };
    let mut says = Vec::new();
    if shows("show_minmax") {
        says.push(("MinBoundLabel", &ends[0], false));
        says.push(("MaxBoundLabel", &ends[1], false));
    }
    if shows("show_current_val") {
        says.push(("CurrentValueLabel", &level.words, true));
    }
    for (name, words, reads) in says {
        let Some(label) = widget.child(name) else {
            continue;
        };
        let label_at = label.bounds(own);
        for child in label.view.iter().flat_map(|v| &v.children) {
            laid::looks(commands, slider, child, label_at, None, kit);
        }
        if let Some(part) = label.label_part() {
            let at = Laid::over(part.bounds.place(label_at), Vec2::ZERO);
            let (_, text) = laid::lettered(commands, slider, at, part, words.clone(), kit);
            if reads {
                commands.entity(text).insert(Reads::Level(control));
            }
        }
    }
    let length = (widget.fields.number("grip_display_size")).unwrap_or(laid::ROW);
    let grip_at = Rect {
        left: from,
        right: from + length,
        ..own
    };
    let grip = commands
        .spawn((
            Laid::over(grip_at, Vec2::ZERO),
            Node::default(),
            Hovered::default(),
            crate::ui::Blocks,
            SlideGrip { slider, from: None },
            ChildOf(slider),
        ))
        .observe(hold)
        .observe(grab)
        .observe(drag)
        .observe(|on: On<PointerRelease>, commands: Commands| let_go(on.entity, commands))
        .observe(|on: On<PointerDragEnd>, commands: Commands| let_go(on.entity, commands))
        .observe(|on: On<PointerCancel>, commands: Commands| let_go(on.entity, commands))
        .id();
    if let Some(click) = click {
        commands.entity(grip).insert(click);
    }
    if let Some(look) = widget.child("Grip") {
        let inside = grip_at.own();
        let disabled = look.children.iter().flat_map(|c| &c.parts);
        for part in look.view.iter().flat_map(|v| &v.children).chain(disabled) {
            laid::looks(commands, grip, part, inside, None, kit);
        }
    }
    let mut slider = commands.entity(slider);
    slider.insert(Slides {
        from,
        to,
        width: own.right,
        length,
        grip,
    });
    slider.observe(press);
    drawn::slides(&mut slider, control);
}

/// Moves a slider to where it's pressed.
fn press(
    mut press: On<PointerPress>,
    mut commands: Commands,
    sliders: Query<(&Slides, &RelativeCursorPosition), Without<InteractionDisabled>>,
) {
    press.propagate(false);
    if press.button != PointerButton::Primary {
        return;
    }
    let Ok((slides, pointer)) = sliders.get(press.entity) else {
        return;
    };
    if let Some(at) = pointer.normalized {
        commands.trigger(ValueChange {
            source: press.entity,
            value: slides.pressed(at.x + 0.5),
            is_final: true,
        });
    }
}

/// Takes hold of a grip, so that the press isn't its slider's too.
fn hold(
    mut press: On<PointerPress>,
    mut commands: Commands,
    grips: Query<(), (With<SlideGrip>, Without<InteractionDisabled>)>,
) {
    press.propagate(false);
    if press.button == PointerButton::Primary && grips.contains(press.entity) {
        commands.entity(press.entity).insert(Pressed);
    }
}

fn let_go(grip: Entity, mut commands: Commands) {
    commands.entity(grip).try_remove::<Pressed>();
}

fn grab(
    mut start: On<PointerDragStart>,
    mut grips: Query<&mut SlideGrip, Without<InteractionDisabled>>,
    sliders: Query<&Draws>,
    levels: Query<&Level>,
) {
    start.propagate(false);
    if start.button != PointerButton::Primary {
        return;
    }
    if let Ok(mut grip) = grips.get_mut(start.entity) {
        let level = sliders.get(grip.slider).and_then(|of| levels.get(of.0));
        grip.from = level.ok().map(|l| l.share);
    }
}

/// Moves a slider with its dragged grip, which keeps under the pointer.
fn drag(
    mut drag: On<PointerDrag>,
    mut commands: Commands,
    grips: Query<&SlideGrip, Without<InteractionDisabled>>,
    sliders: Query<&Slides>,
    scale: Res<LayoutScale>,
    ui: Res<UiScale>,
) {
    drag.propagate(false);
    if drag.button != PointerButton::Primary || ui.0 <= 0.0 {
        return;
    }
    let Ok(grip) = grips.get(drag.entity) else {
        return;
    };
    let (Some(from), Ok(slides)) = (grip.from, sliders.get(grip.slider)) else {
        return;
    };
    let travel = slides.travel() * scale.0 * ui.0;
    if travel > 0.0 {
        commands.trigger(ValueChange {
            source: grip.slider,
            value: (from + drag.distance.x / travel).clamp(0.0, 1.0),
            is_final: false,
        });
    }
}

/// Keeps each slider's grip where its control is, and as usable as it.
pub(crate) fn slide(
    mut commands: Commands,
    sliders: Query<(&Slides, &Draws, Has<InteractionDisabled>)>,
    levels: Query<&Level>,
    mut grips: Query<(&mut Laid, Has<InteractionDisabled>), With<SlideGrip>>,
) {
    for (slides, of, disabled) in &sliders {
        let (Ok(level), Ok((mut laid, greyed))) = (levels.get(of.0), grips.get_mut(slides.grip))
        else {
            continue;
        };
        let at = laid
            .at
            .map(|at| Vec2::new(slides.grip_at(level.share), at.y));
        laid.set_if_neq(Laid { at, ..*laid });
        crate::components::disable(&mut commands.entity(slides.grip), greyed, disabled);
    }
}

/// One of a dropdown's pictures, drawn only while its list is open, or only
/// while it isn't.
#[derive(Component)]
pub(crate) struct WhileOpen {
    opener: Entity,
    open: bool,
}

/// Over a dropdown's pictures but under its words, drawn only while it can't
/// be used: the layouts have no picture for that, and words don't grey
/// ([options](../../../../../docs/spec/options.toml#greyed-labels)).
#[derive(Component)]
pub(crate) struct Shade(Entity);

const SHADE: Color = Color::srgba(0.0, 0.0, 0.0, 0.6);

/// Whether the list a dropdown opens is.
#[derive(Component, PartialEq)]
pub(crate) struct Opened(pub bool);

/// A row of a list.
#[derive(Component)]
pub(crate) struct Row;

/// A row's highlight, shown while the pointer's over the row.
#[derive(Component)]
pub(crate) struct Highlight;

/// A dropdown over `at`: what's chosen, with its arrow, all one control
/// opening the list of what else could be:
/// [interface](../../../../../docs/spec/interface.toml#dropdown-one-control).
/// Its `OpenButton` is left out, as the original never draws it. Gives what
/// opens it, and the node holding the text that says what's chosen, and
/// that text.
pub(crate) fn dropdown(
    commands: &mut Commands,
    parent: Entity,
    (widget, at): (&Widget, Rect),
    kit: &mut Kit,
) -> (Entity, Option<[Entity; 2]>) {
    let opener = commands.spawn_empty().id();
    let parts = widget.view.iter().flat_map(|v| &v.children);
    for part in parts {
        let open = part.when.iter().any(|w| w.eq_ignore_ascii_case(OPEN));
        let closed = part.when.iter().any(|w| w.eq_ignore_ascii_case(CLOSED));
        if !open && !closed {
            laid::elements(commands, parent, part, at, kit);
            continue;
        }
        let Some((image, _)) = (part.texture.as_deref()).and_then(|t| kit.pictures.sized(t)) else {
            continue;
        };
        commands.spawn((
            laid::pictured(parent, part.bounds.place(at), image),
            WhileOpen { opener, open },
            crate::ui::visible(closed),
        ));
    }
    let mut words = None;
    if let Some(shown) = widget.child(SELECTED) {
        laid::view(commands, parent, shown, at, kit);
        commands.spawn((
            Laid::over(at, Vec2::ZERO),
            Node::default(),
            BackgroundColor(SHADE),
            Shade(opener),
            Visibility::Hidden,
            Pickable::IGNORE,
            ChildOf(parent),
        ));
        words = line(commands, parent, shown, at, kit);
    }
    commands.entity(opener).insert((
        Laid::over(at, Vec2::ZERO),
        Node::default(),
        Button,
        Hovered::default(),
        Click::OPEN,
        crate::ui::Blocks,
        Opened(false),
        ChildOf(parent),
    ));
    (opener, words)
}

/// Where a dropdown's list goes for `rows` choices: right under the
/// dropdown, as wide, with a margin above and below its rows:
/// [interface](../../../../../docs/spec/interface.toml#dropdown-list-place),
/// [height](../../../../../docs/spec/interface.toml#dropdown-list-height).
/// Gives it and how tall a row is.
fn list_at(dropdown: Rect, list: &Widget, rows: usize) -> (Rect, f32) {
    let number = |key, or| list.fields.number(key).unwrap_or(or);
    let shown = rows.clamp(1, number("num_visible_items", 10.0) as usize);
    let row = number("item_height", laid::ROW);
    let margin = number("vertical_item_offset", 0.0);
    let at = Rect {
        left: dropdown.left,
        top: dropdown.bottom,
        right: dropdown.right,
        bottom: dropdown.bottom + margin * 2.0 + shown as f32 * row,
    };
    (at, row)
}

/// On what opens a dropdown's list, where the list goes: under the
/// dropdown, which is a copy of the layout's.
#[derive(Component)]
pub(crate) struct Opens {
    pub stage: Entity,
    pub dropdown: Widget,
    pub at: Rect,
}

/// The list that's open, as drawn.
#[derive(Component)]
pub(crate) struct List;

/// Draws the [`list`] under what `opens` it, saying so there, while it's
/// `up`.
pub(crate) fn open_list(
    commands: &mut Commands,
    (opens, opened): (&Opens, &mut Mut<Opened>),
    up: bool,
    choices: &[(Entity, Shown)],
    marker: impl Bundle + Clone,
    drawing: &mut super::Drawing,
) {
    opened.set_if_neq(Opened(up));
    if !up {
        return;
    }
    let under = (&opens.dropdown, opens.at);
    let list = drawing.draw(|kit| list(commands, opens.stage, under, (choices, 0), marker, kit));
    if let Some(list) = list.flatten() {
        commands.entity(list).insert(List);
    }
}

/// The list the dropdown over `at` opens, over the rest of the interface,
/// offering `choices`, each a control and what's shown for it, scrolled to
/// the `first`. What's pressed of it is given `marker`. Its scroll bar
/// shows only where it offers more than it shows at once:
/// [interface](../../../../../docs/spec/interface.toml#dropdown-scroll-bar).
pub(crate) fn list(
    commands: &mut Commands,
    parent: Entity,
    (dropdown, at): (&Widget, Rect),
    (choices, first): (&[(Entity, Shown)], usize),
    marker: impl Bundle + Clone,
    kit: &mut Kit,
) -> Option<Entity> {
    let mut children = dropdown.children.iter();
    let list = children.find(|c| c.kind.as_deref() == Some(LIST))?;
    let (at, row) = list_at(at, list, choices.len());
    let frame = commands
        .spawn((
            Laid::over(Rect::SCREEN, Vec2::ZERO),
            Node::default(),
            GlobalZIndex(crate::ui::layer::LIST),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    commands.spawn((
        Laid::over(at, Vec2::ZERO),
        Node::default(),
        Hovered::default(),
        marker.clone(),
        crate::ui::Blocks,
        ChildOf(frame),
    ));
    laid::view(commands, frame, list, at, kit);
    let look = list.child(LIST_ROW);
    let margin = list.fields.number("vertical_item_offset").unwrap_or(0.0);
    let rows_at = Rect {
        top: at.top + margin,
        bottom: at.bottom - margin,
        ..at
    };
    let shown = ((rows_at.height() / row).round() as usize).max(1);
    let scrolled = (choices.len() > shown).then(|| {
        let bar = laid::scroll_bar(list).map(|b| (b, b.bounds(at)));
        // Clear of the bar, for that to be pressed.
        let right = bar.map_or(at.right, |(_, bar)| bar.left);
        let rows_at = Rect { right, ..rows_at };
        let listed = laid::Listed {
            shown,
            tall: row,
            first,
        };
        let column = laid::scroller(commands, frame, rows_at, bar, Some(listed), kit.pictures);
        (column, right)
    });
    for (i, (control, shown)) in choices.iter().enumerate() {
        let mut row = match scrolled {
            Some((column, right)) => {
                let row_at = Rect::sized(right - at.left, row);
                choice(commands, column, (row_at, at.width(), look), shown, kit)
            }
            None => {
                let top = rows_at.top + i as f32 * row;
                let row_at = Rect {
                    top,
                    bottom: top + row,
                    ..at
                };
                choice(commands, frame, (row_at, at.width(), look), shown, kit)
            }
        };
        if scrolled.is_some() {
            // Stacked by the column.
            row.entry::<Laid>().and_modify(|mut laid| laid.at = None);
            row.entry::<Node>()
                .and_modify(|mut node| node.flex_shrink = 0.0);
        }
        if let Some(hint) = &shown.hint {
            row.insert(crate::ui::Hint(hint.clone()));
        }
        drawn::draws(row.insert(marker.clone()), *control);
    }
    Some(frame)
}

/// One of a list's rows, `at` on the screen in a list `wide` across and
/// drawn as `look`: what's `shown`, over a highlight while the pointer's on
/// it:
/// [interface](../../../../../docs/spec/interface.toml#dropdown-list-look),
/// [highlight](../../../../../docs/spec/interface.toml#dropdown-highlight).
fn choice<'a>(
    commands: &'a mut Commands,
    frame: Entity,
    (at, wide, look): (Rect, f32, Option<&Widget>),
    shown: &Shown,
    kit: &mut Kit,
) -> EntityCommands<'a> {
    let whole = Rect {
        right: at.left + wide,
        ..at
    };
    let item = look.map_or(at, |l| l.bounds(whole));
    let origin = Vec2::new(at.left, at.top);
    let row = commands
        .spawn((
            Laid::over(at, Vec2::ZERO),
            Node {
                overflow: Overflow::clip(),
                ..default()
            },
            Button,
            Hovered::default(),
            crate::ui::Blocks,
            Row,
            ChildOf(frame),
        ))
        .id();
    let lit = (look.and_then(|l| l.view.as_ref()))
        .into_iter()
        .flat_map(|v| &v.children)
        .filter(|p| p.when.iter().any(|w| w.eq_ignore_ascii_case("FOCUSED")));
    for part in lit {
        let Some((image, _)) = (part.texture.as_deref()).and_then(|t| kit.pictures.sized(t)) else {
            continue;
        };
        commands.spawn((
            Laid::over(part.bounds.place(item), origin),
            Node::default(),
            ImageNode::new(image).with_mode(NodeImageMode::Stretch),
            Highlight,
            Visibility::Hidden,
            Pickable::IGNORE,
            ChildOf(row),
        ));
    }
    if let Some(part) = look.and_then(Widget::label_part) {
        words_at(commands, row, part, item, origin, shown, kit);
    }
    commands.entity(row)
}

/// What's `shown` in `part`'s font, placed in `item` as `part` says, its
/// node placed from `origin`. White, or red as its ink has it, whatever
/// colour the layout asks for:
/// [interface](../../../../../docs/spec/interface.toml#dropdown-list-look).
fn words_at(
    commands: &mut Commands,
    row: Entity,
    part: &ViewElement,
    item: Rect,
    origin: Vec2,
    shown: &Shown,
    kit: &mut Kit,
) {
    let font = kit.font(part);
    let colour = match shown.ink {
        Some(Ink::Warn) => (kit.game().invalid_colour()).unwrap_or([1.0, 0.0, 0.0]),
        _ => [1.0; 3],
    };
    let holder = commands
        .spawn((
            Laid::over(part.bounds.place(item), origin),
            Node::default(),
            Pickable::IGNORE,
            ChildOf(row),
        ))
        .id();
    if let Some(icon) = &shown.icon {
        glyph(commands, holder, icon.clone(), Color::WHITE, kit);
    }
    commands.spawn((
        kit.letters
            .text(&font, &shown.words, Color::srgb_from_array(colour)),
        TextLayout::new(Justify::Left, LineBreak::NoWrap),
        ChildOf(holder),
    ));
}

/// One of the font's own pictures in a line of `parent`'s, as big as the
/// font has it and tinted `colour`.
pub(crate) fn glyph(
    commands: &mut Commands,
    parent: Entity,
    image: Handle<Image>,
    colour: Color,
    kit: &mut Kit,
) {
    let Some(size) = kit.pictures.images().get(&image).map(|i| i.size_f32()) else {
        return;
    };
    commands.spawn((
        Laid {
            width: Some(size.x),
            height: Some(size.y),
            ..default()
        },
        Node {
            flex_shrink: 0.0,
            ..default()
        },
        ImageNode::new(image).with_color(colour),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}

/// A dropdown, whether its list is open, and whether it sounds.
type Opener = (Entity, &'static Opened, Has<Click>);

type Shades = (Without<Highlight>, Without<WhileOpen>);

/// Shows each dropdown's arrow as its list is open or not, its [`Shade`]
/// while it can't be used, and each row's highlight while the pointer's on
/// it. A dropdown sounds only as it opens its list, so not while that's open,
/// when a press closes it:
/// [sounds](../../../../../docs/spec/sounds.toml#dropdown-open-close).
pub(crate) fn light(
    mut commands: Commands,
    openers: Query<Opener>,
    mut arrows: Query<(&WhileOpen, &mut Visibility), Without<Highlight>>,
    mut shades: Query<(&Shade, &mut Visibility), Shades>,
    greyed: Query<(), With<InteractionDisabled>>,
    rows: Query<(&Hovered, &Children), With<Row>>,
    mut lit: Query<&mut Visibility, With<Highlight>>,
) {
    for (when, mut shown) in &mut arrows {
        let open = openers.get(when.opener).is_ok_and(|(_, open, _)| open.0);
        shown.set_if_neq(crate::ui::visible(when.open == open));
    }
    for (shade, mut shown) in &mut shades {
        shown.set_if_neq(crate::ui::visible(greyed.contains(shade.0)));
    }
    for (opener, open, sounds) in &openers {
        match (open.0, sounds) {
            (true, true) => _ = commands.entity(opener).remove::<Click>(),
            (false, false) => _ = commands.entity(opener).insert(Click::OPEN),
            _ => {}
        }
    }
    for (hovered, children) in &rows {
        for &child in children {
            if let Ok(mut shown) = lit.get_mut(child) {
                shown.set_if_neq(crate::ui::visible(hovered.get()));
            }
        }
    }
}

/// A label widget's words, empty until filled in, placed `within` its
/// parent's bounds on one line, clipped to them. Words too long for them
/// show their end, as an edit box scrolls to what's being typed. Gives
/// the node holding them, and the text itself.
pub(crate) fn line(
    commands: &mut Commands,
    parent: Entity,
    label: &Widget,
    within: Rect,
    kit: &mut Kit,
) -> Option<[Entity; 2]> {
    let part = label.label_part()?;
    let at = part.bounds.place(label.bounds(within));
    let font = kit.font(part);
    let clip = commands
        .spawn((
            Laid::over(at, Vec2::ZERO),
            Node {
                justify_content: JustifyContent::End,
                overflow: Overflow::clip(),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id();
    // At least as wide as the box, so short words start at its left.
    let line = commands
        .spawn((
            Node {
                min_width: percent(100),
                flex_shrink: 0.0,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(clip),
        ))
        .id();
    let colour = Color::srgb_from_array(part.colour);
    let text = commands
        .spawn((
            kit.letters.text(&font, "", colour),
            TextLayout::new(Justify::Left, LineBreak::NoWrap),
            TextBackgroundColor(Color::NONE),
            ChildOf(line),
        ))
        .id();
    Some([line, text])
}

/// A box to type in: its frame, and what's typed in it, with an upright
/// caret ([file-dialogs#name-box]).
///
/// [file-dialogs#name-box]: ../../../../../docs/spec/file-dialogs.toml
pub(crate) fn edit_box<'a>(
    commands: &'a mut Commands,
    parent: Entity,
    (widget, within): (&Widget, Rect),
    field: Field,
    kit: &mut Kit,
) -> EntityCommands<'a> {
    let at = widget.bounds(within);
    laid::view(commands, parent, widget, within, kit);
    let label = widget.child(TYPED);
    let words = label.and_then(Widget::label_part);
    let label_at = label.map_or(at, |l| l.bounds(at));
    let words_at = words.map_or(label_at, |w| w.bounds.place(label_at));
    let font = words.map(|w| kit.font(w)).unwrap_or_default();
    let colour = words.map_or(Color::WHITE, |w| Color::srgb_from_array(w.colour));
    let field = commands
        .spawn((
            Laid::over(
                Rect {
                    left: words_at.left,
                    right: words_at.right,
                    ..at
                },
                Vec2::ZERO,
            ),
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::End,
                overflow: Overflow::clip(),
                ..default()
            },
            Field {
                original: true,
                ..field
            },
            Button,
            Hovered::default(),
            ChildOf(parent),
        ))
        .id();
    // At least as wide as the box, so short words start at its left, and
    // the end of those too long for it shows.
    commands.spawn((
        kit.letters.text(&font, "", colour),
        TextBackgroundColor(Color::NONE),
        TextLayout::new(Justify::Left, LineBreak::NoWrap),
        Node {
            min_width: percent(100),
            flex_shrink: 0.0,
            ..default()
        },
        ChildOf(field),
    ));
    commands.entity(field)
}

#[cfg(test)]
mod tests {
    use data::widgets::Fields;

    use super::*;

    fn widget(fields: &[(&str, &str)]) -> Widget {
        let fields = fields.iter().map(|(k, v)| (k.to_string(), v.to_string()));
        Widget {
            name: "Widget".into(),
            kind: None,
            visible: true,
            view: None,
            parts: Vec::new(),
            children: Vec::new(),
            videos: Vec::new(),
            fields: Fields(fields.collect()),
        }
    }

    #[test]
    fn a_dropdown_sounds_only_as_it_opens_its_list() {
        let mut app = App::new();
        app.add_systems(Update, light);
        let opener = app.world_mut().spawn((Opened(false), Click::OPEN)).id();
        let sounds = |app: &mut App, open| {
            app.world_mut().entity_mut(opener).insert(Opened(open));
            app.update();
            app.world().get::<Click>(opener).is_some()
        };
        assert!(!sounds(&mut app, true));
        assert!(sounds(&mut app, false));
    }

    #[test]
    fn a_list_opens_under_its_dropdown_as_tall_as_its_rows() {
        let list = widget(&[
            ("num_visible_items", "10"),
            ("item_height", "20"),
            ("vertical_item_offset", "10"),
        ]);
        let dropdown = Rect {
            left: 323.0,
            top: 499.0,
            right: 408.0,
            bottom: 517.0,
        };
        let placed = |rows| {
            let (at, row) = list_at(dropdown, &list, rows);
            (at.left, at.top, at.width(), at.height(), row)
        };
        assert_eq!(placed(2), (323.0, 517.0, 85.0, 60.0, 20.0));
        assert_eq!(placed(9).3, 200.0);
        // No more rows than it shows at once, and never none.
        assert_eq!(placed(14).3, 220.0);
        assert_eq!(placed(0).3, 40.0);
    }

    /// The spec's own example.
    #[test]
    fn a_slider_is_pressed_along_the_stretch_its_grip_travels() {
        let widget = widget(&[("usage_area_absolute", "55, -110")]);
        let (from, to) = Slides::stretch(&widget, 365.0);
        assert_eq!((from, to), (55.0, 255.0));
        let slides = Slides {
            from,
            to,
            width: 365.0,
            length: 16.0,
            grip: Entity::PLACEHOLDER,
        };
        assert_eq!(slides.pressed(105.0 / 365.0), 0.25);
        assert_eq!(slides.pressed(0.0), 0.0);
        assert_eq!(slides.pressed(1.0), 1.0);
        // The grip lands with the pointer as far along it.
        assert_eq!(slides.grip_at(0.25) + 0.25 * 16.0, 105.0);
        assert_eq!(slides.grip_at(1.0) + 16.0, 255.0);
        let whole = self::widget(&[]);
        assert_eq!(Slides::stretch(&whole, 200.0), (0.0, 200.0));
    }
}
