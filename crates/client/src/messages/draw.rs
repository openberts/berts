//! Drawing the log: its lines faded as they age, the whole log listed,
//! and the icons that look at where a line happened.

use bevy::ecs::system::SystemParam;
use bevy::image::TRANSPARENT_IMAGE_HANDLE;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button};
use render::camera::RtsCamera;
use render::space::world;

use crate::components::{Control, ControlOf};
use crate::displays::{self, Displays, Panel, Window};
use crate::drawn;
use crate::hud::Hud;
use crate::ui::{Font, Hint, font};
use crate::{Loaded, Local, Screen, Sim};

use super::log::{Line, Look, MessageLog, Place};
use super::{CYCLE, ICON, ICON_GAP, ICON_MARGIN, LINE_GAP, SHADOW, WIDTH};

/// The log's box, in the top left corner until the interface played
/// places it.
#[derive(Component)]
pub struct LogBox;

/// A line on screen, by its serial.
#[derive(Component)]
pub struct Row(u64);

/// A row's icon and text, faded with it.
#[derive(Component)]
pub struct Faded(Color);

/// How opaque a row text's shadow is unfaded, where the interface played
/// letters it in a font of its own rather than the log's.
#[derive(Component)]
pub struct Shade(pub f32);

/// A row's parts, to fade.
pub(crate) type Parts<'a> = (
    &'a Faded,
    Option<&'a Shade>,
    Option<&'a mut TextColor>,
    Option<&'a mut TextShadow>,
    Option<&'a mut ImageNode>,
);

/// What the controls of the log's lines are on.
#[derive(Component)]
pub(crate) struct LogControls;

/// The control that looks where the line with this serial happened, drawn
/// as its icon.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct LookAt(u64);

pub fn spawn(mut commands: Commands, loaded: Res<Loaded>, mut log: ResMut<MessageLog>) {
    log.look.name_things(&loaded);
    commands.spawn((
        LogBox,
        log_node(),
        Pickable::IGNORE,
        GlobalZIndex(crate::ui::layer::HUD),
        DespawnOnExit(Screen::Match),
    ));
}

/// Our interface's Message Log window, its list to be kept up.
pub fn spawn_window(mut commands: Commands, log: Res<MessageLog>, displays: Res<Displays>) {
    our_window(&mut commands, &log, &displays, crate::hud::modern::DRAWN);
}

/// Our Message Log window, taken down as `drawn` ends, for an interface
/// whose layouts have none of their own.
pub(crate) fn our_window(
    commands: &mut Commands,
    log: &MessageLog,
    displays: &Displays,
    drawn: crate::hud::InMatch,
) {
    let said = crate::ui::said(&log.look.strings);
    let open = crate::ui::display(displays.is_open(Panel::MessageLog));
    let (window, contents) = displays::spawn_window(
        commands,
        Window {
            panel: Panel::MessageLog,
            title: said("game_interface_Child_text", "Message Log"),
            at: Vec2::new(279.0, 53.0),
            size: Vec2::new(542.0, 514.0),
            pane: true,
        },
    );
    commands
        .entity(window)
        .insert(DespawnOnExit(drawn))
        // Up already where it was open in the interface before.
        .entry::<Node>()
        .and_modify(move |mut node| node.display = open);
    commands
        .entity(contents)
        .insert((WholeLog::default(), Paged));
}

/// How the log's box is laid out, in the top left corner.
pub fn log_node() -> Node {
    Node {
        position_type: PositionType::Absolute,
        top: px(crate::ui_scale::MARGIN),
        left: px(crate::ui_scale::MARGIN),
        width: px(WIDTH),
        flex_direction: FlexDirection::Column,
        row_gap: px(LINE_GAP),
        ..default()
    }
}

/// Lines listed somewhere other than the Message Log window.
type Elsewhere = (With<WholeLog>, Without<Paged>);

/// Keeps a control for each line that happened somewhere, there while its
/// icon is: on screen, or anywhere in the log while that's all listed.
pub(crate) fn offer(
    mut commands: Commands,
    time: Res<Time>,
    log: Res<MessageLog>,
    displays: Res<Displays>,
    dialogs: Query<(), Elsewhere>,
    mut roots: Query<(Entity, &mut GlobalZIndex), With<LogControls>>,
    mut controls: Query<(Entity, &LookAt, &mut Visibility)>,
) {
    let Ok((root, mut layer)) = roots.single_mut() else {
        return;
    };
    let dialog = !dialogs.is_empty();
    // Over the connection dialog's cover, whose own list has them too.
    layer.set_if_neq(GlobalZIndex(match dialog {
        true => crate::ui::layer::PAGE + 1,
        false => crate::ui::layer::HUD,
    }));
    let all = dialog || displays.is_open(Panel::MessageLog);
    let on_screen = log.on_screen(time.elapsed_secs());
    let there =
        |serial| crate::ui::visible(all || on_screen.iter().any(|(l, _)| l.serial == serial));
    let mut had = Vec::new();
    for (entity, &LookAt(serial), mut visibility) in &mut controls {
        if !log.lines.iter().any(|l| l.serial == serial) {
            commands.entity(entity).despawn();
            continue;
        }
        visibility.set_if_neq(there(serial));
        had.push(serial);
    }
    let placed = log.lines.iter().filter(|l| l.place.is_some());
    for line in placed.filter(|l| !had.contains(&l.serial)) {
        let id = format!("message.{}.look", line.serial);
        let control = Control::new(id, &log.look.to_location);
        let look = (LookAt(line.serial), there(line.serial), ControlOf(root));
        commands.spawn((control, look)).observe(look_at);
    }
}

/// Lays out the lines on screen, and fades each as it goes.
pub fn show(
    mut commands: Commands,
    time: Res<Time>,
    (log, hud): (Res<MessageLog>, Res<Hud>),
    root: Single<(Entity, Option<&Children>), With<LogBox>>,
    rows: Query<(&Row, &Children)>,
    tree: Query<&Children>,
    mut faded: Query<Parts>,
) {
    let now = time.elapsed_secs();
    let shown = log.on_screen(now);
    let (root, children) = *root;
    let children = children.map_or(&[][..], |c| &c[..]);
    let laid: Vec<u64> = (children.iter())
        .filter_map(|&c| Some(rows.get(c).ok()?.0.0))
        .collect();
    let wanted: Vec<u64> = shown.iter().map(|(l, _)| l.serial).collect();
    if laid != wanted || hud.is_changed() {
        for &c in children {
            commands.entity(c).despawn();
        }
        for &(line, _) in &shown {
            spawn_row(&mut commands, root, &log.look, line, *hud);
        }
        return;
    }
    for (&row, &(_, opacity)) in children.iter().zip(&shown) {
        // A line naming a side has its words and gems further down.
        for part in tree.iter_descendants(row) {
            let Ok((Faded(colour), shade, text, shadow, image)) = faded.get_mut(part) else {
                continue;
            };
            let colour = colour.with_alpha(colour.alpha() * opacity);
            if let Some(mut t) = text {
                t.set_if_neq(TextColor(colour));
            }
            if let Some(mut shadow) = shadow {
                let unfaded = shade.map_or(SHADOW.color.alpha(), |s| s.0);
                let faded = SHADOW.color.with_alpha(unfaded * opacity);
                if shadow.color != faded {
                    shadow.color = faded;
                }
            }
            if let Some(mut i) = image
                && i.color != colour
            {
                i.color = colour;
            }
        }
    }
}

/// A list of the whole log, oldest first and unfaded, opening at the
/// newest, by the serials of the oldest and newest it shows once it
/// shows any. It scrolls itself, or is the column of a box that does.
#[derive(Component, Default)]
pub struct WholeLog(Option<Option<(u64, u64)>>);

/// A [`WholeLog`] in the Message Log window, kept up only while that's
/// open.
#[derive(Component)]
pub struct Paged;

/// What keeping a [`WholeLog`] up with the log reads and changes.
#[derive(SystemParam)]
pub struct Keeping<'w, 's> {
    commands: Commands<'w, 's>,
    log: Res<'w, MessageLog>,
    hud: Res<'w, Hud>,
    boxes: Query<
        'w,
        's,
        (
            &'static Node,
            &'static ComputedNode,
            &'static mut ScrollPosition,
        ),
    >,
    parents: Query<'w, 's, &'static ChildOf>,
    children: Query<'w, 's, &'static Children>,
    rows: Query<
        'w,
        's,
        (
            &'static Row,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
}

/// Keeps each [`WholeLog`] in the Message Log window up with the log while
/// the window's open.
pub fn list(
    displays: Res<Displays>,
    mut lists: Query<(Entity, &mut WholeLog), With<Paged>>,
    mut keeping: Keeping,
) {
    if !displays.is_open(Panel::MessageLog) {
        // Listed afresh on opening, so it opens scrolled to the newest.
        for (_, mut shown) in &mut lists {
            shown.0 = None;
        }
        return;
    }
    for (list, mut shown) in &mut lists {
        keeping.keep_up(list, &mut shown);
    }
}

/// Keeps each [`WholeLog`] outside the Message Log window up with the log.
pub fn relist(mut lists: Query<(Entity, &mut WholeLog), Without<Paged>>, mut keeping: Keeping) {
    for (list, mut shown) in &mut lists {
        keeping.keep_up(list, &mut shown);
    }
}

impl Keeping<'_, '_> {
    /// Lists every line of the log in `list` afresh, if the lines or the
    /// interface have changed since it was last. It's scrolled to the
    /// newest, unless it had been scrolled up to read older ones, which
    /// stay where they are ([interface#viewport-items-change]).
    ///
    /// [interface#viewport-items-change]: ../../../../docs/spec/interface.toml
    fn keep_up(&mut self, list: Entity, shown: &mut WholeLog) {
        let span = span(&self.log);
        if shown.0 == Some(span) && !self.hud.is_changed() {
            return;
        }
        let gone = self.dropped(list);
        self.commands.entity(list).despawn_children();
        for line in &self.log.lines {
            spawn_row(&mut self.commands, list, &self.log.look, line, *self.hud);
        }
        let scrolling = std::iter::once(list)
            .chain(self.parents.iter_ancestors(list))
            .find(|&e| {
                (self.boxes.get(e)).is_ok_and(|(n, ..)| n.overflow.y == OverflowAxis::Scroll)
            });
        if let Some(scrolling) = scrolling
            && let Ok((_, node, mut at)) = self.boxes.get_mut(scrolling)
        {
            let end = (node.content_size().y - node.size().y) * node.inverse_scale_factor();
            at.y = match shown.0.is_some() && at.y < end - 1.0 {
                true => (at.y - gone).max(0.0),
                // Layout holds it to the bottom of the list.
                false => f32::MAX,
            };
        }
        shown.0 = Some(span);
    }

    /// How tall the lines at the top of `list` that the log no longer has
    /// are, with the gaps after them.
    fn dropped(&self, list: Entity) -> f32 {
        let oldest = self.log.lines.front().map(|l| l.serial);
        let rows = self.children.get(list).into_iter().flatten();
        let mut tops = rows.filter_map(|&row| {
            let (row, node, at) = self.rows.get(row).ok()?;
            let top = at.translation.y - node.size().y / 2.0;
            Some((row.0, top * node.inverse_scale_factor()))
        });
        let Some((first, top)) = tops.next() else {
            return 0.0;
        };
        match oldest {
            Some(oldest) if first >= oldest => 0.0,
            Some(oldest) => tops
                .find(|(serial, _)| *serial >= oldest)
                .map_or(f32::MAX, |(_, kept)| kept - top),
            None => f32::MAX,
        }
    }
}

/// The serials of the log's oldest and newest lines, if it has any.
fn span(log: &MessageLog) -> Option<(u64, u64)> {
    (log.lines.front())
        .zip(log.lines.back())
        .map(|(a, b)| (a.serial, b.serial))
}

/// Spawns a line in `root`, its icon the one `hud` draws for its kind.
pub(super) fn spawn_row(commands: &mut Commands, root: Entity, look: &Look, line: &Line, hud: Hud) {
    let kind = look.kinds.get(&line.kind);
    let colour = kind.map_or(Color::WHITE, |k| k.colour);
    let modern = kind
        .and_then(|k| k.modern.clone())
        .filter(|_| hud == Hud::Modern);
    let icon = match modern {
        Some(_) => None,
        None => kind.and_then(|k| k.icon.clone()),
    };
    let icon = icon.unwrap_or(TRANSPARENT_IMAGE_HANDLE);
    commands
        .spawn((
            Row(line.serial),
            Node {
                column_gap: px(ICON_GAP),
                align_items: AlignItems::FlexStart,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(root),
        ))
        .with_children(|row| {
            let mut icon = row.spawn((
                Faded(Color::WHITE),
                ImageNode::new(icon),
                Node {
                    width: px(ICON.x),
                    height: px(ICON.y),
                    flex_shrink: 0.0,
                    margin: UiRect::top(px(ICON_MARGIN)),
                    ..default()
                },
            ));
            if let Some(path) = modern {
                icon.insert(displays::Icon::new(path));
            }
            match line.place {
                Some(_) => {
                    icon.insert((Button, Hint(look.to_location.clone())));
                    let button = icon.id();
                    let icon = &mut icon.commands_mut().entity(button);
                    drawn::draws_the(icon, LookAt(line.serial));
                }
                None => {
                    icon.insert(Pickable::IGNORE);
                }
            }
            let words = |words: String, colour: Color| {
                (
                    Faded(colour),
                    Text::new(words),
                    font(Font::Hud),
                    TextColor(colour),
                    SHADOW,
                    Pickable::IGNORE,
                )
            };
            // The rest of the row, wrapping only at the log's edge.
            let rest = Node {
                flex_grow: 1.0,
                flex_basis: px(0),
                ..default()
            };
            if line.marks.is_empty() && line.inks.is_empty() && line.glyphs.is_empty() {
                row.spawn((words(line.text.clone(), colour), rest));
                return;
            }
            // Text can't hold a picture, so a line with one is laid out a
            // word at a time, wrapping between words, each gem kept
            // with the first word of the name it marks.
            let rest = Node {
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                column_gap: px(WORD_GAP),
                ..rest
            };
            row.spawn((rest, Pickable::IGNORE)).with_children(|parts| {
                for Part { gem, spaces, bits } in parts_of(line) {
                    let ink = |ink: Option<[f32; 3]>| ink.map_or(colour, Color::srgb_from_array);
                    if let (None, 0, [Bit::Words(word, i)]) = (gem, spaces, &bits[..]) {
                        parts.spawn(words(word.clone(), ink(*i)));
                        continue;
                    }
                    let mark = |gap| Node {
                        height: px(LINE_GEM),
                        margin: UiRect::right(px(gap)),
                        ..default()
                    };
                    let together = Node {
                        align_items: AlignItems::Center,
                        margin: UiRect::left(px(spaces as f32 * WORD_GAP)),
                        ..default()
                    };
                    parts
                        .spawn((together, Pickable::IGNORE))
                        .with_children(|together| {
                            if let Some(rgb) = gem {
                                let node = Node {
                                    width: px(LINE_GEM),
                                    ..mark(GEM_GAP)
                                };
                                together.spawn((
                                    Faded(Color::srgb_from_array(rgb)),
                                    crate::ui::side_mark(&look.gem, rgb, node),
                                ));
                            }
                            for bit in bits {
                                match bit {
                                    Bit::Words(word, i) => {
                                        together.spawn(words(word, ink(i)));
                                    }
                                    // As wide as its picture's shape has it.
                                    Bit::Glyph(image) => {
                                        together.spawn((
                                            Faded(Color::WHITE),
                                            ImageNode::new(image),
                                            mark(0.0),
                                            Pickable::IGNORE,
                                        ));
                                    }
                                }
                            }
                        });
                }
            });
        });
}

/// How big a side's gem is in a line, the space after it, and the space
/// between a line's words where it's laid out a word at a time.
const LINE_GEM: f32 = 15.0;
const GEM_GAP: f32 = 3.0;
const WORD_GAP: f32 = 3.0;

/// A word of a line as it's laid out, with the gem in a side's colour
/// before it where it starts a side's name.
#[derive(Debug, PartialEq)]
pub(crate) struct Part {
    pub(crate) gem: Option<[f32; 3]>,
    /// How many spaces more than one the line has before it.
    pub(crate) spaces: usize,
    pub(crate) bits: Vec<Bit>,
}

/// A stretch of a word in one colour, its own if it has one, or a picture
/// in it.
#[derive(Debug, PartialEq)]
pub(crate) enum Bit {
    Words(String, Option<[f32; 3]>),
    Glyph(Handle<Image>),
}

/// A line's words, each that starts a side's name with its gem, and
/// each in the colours it's inked in.
pub(super) fn parts_of(line: &Line) -> Vec<Part> {
    let ink = |at: usize| {
        let before = line.inks.iter().rev().find(|i| i.at <= at);
        before.and_then(|i| i.rgb)
    };
    let mut parts: Vec<Part> = Vec::new();
    let mut open: Option<Part> = None;
    // How many spaces there have been since the last word.
    let mut spaces = 0_usize;
    // A space past the end closes the last word.
    let end = (line.text.len(), ' ');
    for (at, c) in line.text.char_indices().chain([end]) {
        let starts = |gem, spaces: &mut usize| Part {
            gem,
            spaces: std::mem::take(spaces).saturating_sub(1),
            bits: Vec::new(),
        };
        // A side with no name still has its gem.
        for mark in line.marks.iter().filter(|m| m.at == at) {
            parts.extend(open.replace(starts(Some(mark.rgb), &mut spaces)));
        }
        for glyph in line.glyphs.iter().filter(|g| g.at == at) {
            let word = open.get_or_insert_with(|| starts(None, &mut spaces));
            word.bits.push(Bit::Glyph(glyph.image.clone()));
        }
        if c.is_whitespace() {
            parts.extend(open.take());
            spaces += 1;
            continue;
        }
        let word = open.get_or_insert_with(|| starts(None, &mut spaces));
        let rgb = ink(at);
        match word.bits.last_mut() {
            Some(Bit::Words(words, was)) if *was == rgb => words.push(c),
            _ => word.bits.push(Bit::Words(c.into(), rgb)),
        }
    }
    parts
}

/// What looks at where a line happened.
#[derive(SystemParam)]
pub struct Viewer<'w, 's> {
    sim: Res<'w, Sim>,
    local: Res<'w, Local>,
    loaded: Res<'w, Loaded>,
    cameras: Query<'w, 's, &'static mut RtsCamera>,
}

impl Viewer<'_, '_> {
    fn look_at(&mut self, place: Place) {
        let [x, y] = place.now(&self.sim.0, self.local.0);
        let height = self.loaded.map.ground.height_at([x, y]);
        for mut camera in &mut self.cameras {
            camera.send_to(world(x, y, height));
        }
    }
}

/// Looks at where the line of the control used happened.
fn look_at(
    activate: On<Activate>,
    controls: Query<&LookAt>,
    log: Res<MessageLog>,
    mut viewer: Viewer,
) {
    let Ok(LookAt(serial)) = controls.get(activate.entity) else {
        return;
    };
    let line = log.lines.iter().find(|l| l.serial == *serial);
    if let Some(place) = line.and_then(|l| l.place) {
        viewer.look_at(place);
    }
}

/// Looks at the next line back when asked.
pub fn cycle(
    mut intents: MessageReader<crate::intent::Intent>,
    time: Res<Time>,
    mut log: ResMut<MessageLog>,
    mut viewer: Viewer,
) {
    if !crate::intent::asked(&mut intents, CYCLE) {
        return;
    }
    if let Some(place) = log.cycle(time.elapsed_secs()).and_then(|l| l.place) {
        viewer.look_at(place);
    }
}
