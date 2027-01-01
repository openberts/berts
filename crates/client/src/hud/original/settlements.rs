//! The Settlement Management page as the original draws it, from its
//! layout's `CityManagement` within its `SidePanel`: the frame and
//! headings, the scrolling list of settlements, the button that has the
//! game place structures, and its close button. What it lists is
//! [`Listed`]; the object display spec says how each row's laid out.

use bevy::prelude::*;
use bevy::ui::ScrollPosition;
use data::widgets::{Rect, ViewElement, Widget};

use super::laid::{self, Kit, Laid};
use super::lettering::{LayoutScale, Letters};
use super::object::Economy;
use super::{Drawing, Frame, windows};
use crate::Loaded;
use crate::displays::{Displays, Panel, PanelWindow};
use crate::hud::controls::{self, HudControl};
use crate::object_display::{Detail, Shows, ShowsFrom, Status, Structure};
use crate::settlements::{AUTO_PLACE, Along, Listed, Part, Row, WIDGET, scrolled};
use crate::ui::{Click, Docks, Hint, Marked};

/// What the page is placed within.
const SIDE_PANEL: &str = "SidePanel";
/// The row each settlement's drawn as, and its parts.
const ROW: &str = "Settlement";
const ROW_NAME: &str = "Name";
const ROW_ECONOMY: &str = "Economy";
const ROW_PLACES: &str = "SettlementStructures";
const PANEL: Panel = Panel::Settlements;

/// The page's column of rows, and how many it has.
#[derive(Component, Default)]
pub struct List(usize);

/// What each row's drawn with, read from the layout, each part's place
/// being within what holds it.
#[derive(Resource)]
pub struct Look {
    /// How much of the list shows at once.
    shown: f32,
    row: Rect,
    name: Option<(Rect, String, Color)>,
    /// The colour of the name of one under siege.
    besieged: Color,
    economy: Option<(Rect, String)>,
    /// The line the places are on.
    line: Rect,
    bar: Option<Handle<Image>>,
    along: Along,
    /// How far down the line the places are.
    down: f32,
    place: Rect,
    /// A place's frames, each with the states it's drawn in.
    frames: Vec<(ViewElement, Handle<Image>)>,
    /// Where in a place its structure's picture goes.
    picture: Rect,
    /// What tints the picture of a centre under siege.
    tint: Color,
}

pub(super) fn spawn(
    mut commands: Commands,
    loaded: Res<Loaded>,
    mut drawing: Drawing,
    displays: Res<Displays>,
    frames: Query<&Docks, With<Frame>>,
) {
    if !crate::settlements::offered(&loaded.game) {
        return;
    }
    let widgets = loaded.game.game_widgets();
    let named = |name: &str| widgets.iter().find(|w| w.name == name);
    let (Some(side), Some(widget)) = (named(SIDE_PANEL), named(WIDGET)) else {
        return;
    };
    drawing.draw(|kit| {
        // Up already where it was open in the interface before.
        let display = crate::ui::display(displays.is_open(PANEL));
        let within = side.bounds(Rect::SCREEN);
        let mut window = windows::window_in(&mut commands, widget, within, display, kit);
        window.insert(PanelWindow(PANEL));
        // Its tooltips are said where the game screen's are.
        if let Ok(docks) = frames.single() {
            window.insert(Docks(docks.0));
        }
        let window = window.id();
        let at = widget.bounds(within);
        let column = laid::scrolling(&mut commands, window, widget, at, kit.pictures);
        commands.entity(column).insert(List::default());
        laid::step_by_wheel(&mut commands, column);
        let items = laid::items(widget, at);
        for child in &widget.children {
            if child.name == ROW {
                commands.insert_resource(Look::read(child, items, kit));
            } else if child.name == AUTO_PLACE {
                let (name, help) = child.tooltip(kit.strings);
                let mut button = laid::button(&mut commands, window, (child, at), "", false, kit);
                if let Some(click) = laid::pressed(child, Click::TOGGLE) {
                    button.insert(click);
                }
                button.insert(Hint(help.unwrap_or_default()));
                if let Some(name) = name {
                    button.insert(Marked::plain(name));
                }
                controls::draws(&mut button, HudControl::AutoPlace);
            } else {
                windows::close(&mut commands, window, (child, at), PANEL, kit);
            }
        }
    });
}

impl Look {
    /// How `row` draws each settlement, in a list over `items`.
    fn read(row: &Widget, items: Rect, kit: &mut Kit) -> Look {
        let red = Color::srgb(1.0, 0.0, 0.0);
        let own = Rect::sized(items.width(), row.bounds(items).height());
        let mut label = |name: &str| {
            let part = row.child(name)?;
            let label = part.label_part()?;
            let at = label.bounds.place(part.bounds(own));
            Some((at, kit.font(label), Color::srgb_from_array(label.colour)))
        };
        let (name, economy) = (label(ROW_NAME), label(ROW_ECONOMY));
        let besieged = row.fields.colour("under_siege_text_color");
        let mut look = Look {
            shown: items.height(),
            row: own,
            name,
            besieged: besieged.map_or(red, Color::srgb_from_array),
            economy: economy.map(|(at, font, _)| (at, font)),
            line: own,
            bar: None,
            along: Along {
                width: own.width(),
                place: 0.0,
                border: 0.0,
                gap: 0.0,
            },
            down: 0.0,
            place: Rect::sized(0.0, 0.0),
            frames: Vec::new(),
            picture: Rect::sized(0.0, 0.0),
            tint: red,
        };
        if let Some(line) = row.child(ROW_PLACES) {
            look.read_line(line, own, kit);
        }
        look
    }

    /// Reads the `line` the places are on, in a row that's `own`.
    fn read_line(&mut self, line: &Widget, own: Rect, kit: &mut Kit) {
        let number = |key: &str| line.fields.number::<f32>(key).unwrap_or(0.0);
        self.line = line.bounds(own);
        self.bar = (line.view.as_ref()).and_then(|v| laid::picture(v, self.line, kit.pictures));
        let tint = line.fields.colour("under_siege_color");
        self.tint = tint.map_or(self.tint, Color::srgb_from_array);
        self.along.width = self.line.width();
        self.along.border = number("border_x");
        self.along.gap = number("first_structure_separation");
        self.down = number("border_y");
        let Some(place) = line.child("SettlementStructure") else {
            return;
        };
        self.place = place.bounds(self.line.own()).own();
        self.along.place = self.place.width();
        let Some(button) = place.child("StructureButton") else {
            return;
        };
        self.frames = (button.view.iter().flat_map(|v| &v.children))
            .filter_map(|f| Some((f.clone(), kit.pictures.sized(f.texture.as_deref()?)?.0)))
            .collect();
        let decal = button.child("StructureButtonDecal");
        self.picture = decal.map_or(self.place, |d| d.bounds(self.place));
    }
}

/// Draws the page's rows afresh whenever they change, or the screen's
/// scale does, which its places are spaced by.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    listed: Res<Listed>,
    look: Res<Look>,
    letters: Res<Letters>,
    scale: Res<LayoutScale>,
    mut lists: Query<(Entity, &mut List, &ChildOf)>,
    mut scrolls: Query<&mut ScrollPosition>,
    mut from: ShowsFrom,
) {
    for (column, mut list, area) in &mut lists {
        if !listed.is_changed() && !scale.is_changed() && !list.is_added() {
            continue;
        }
        let was = std::mem::replace(&mut list.0, listed.0.len());
        if let Ok(mut at) = scrolls.get_mut(area.parent())
            && was != list.0
        {
            let (tall, shown) = (look.row.height() * scale.0, look.shown * scale.0);
            at.y = scrolled(at.y, was, list.0, tall, shown);
        }
        let detail = Detail::default();
        let mut shows = from.shows(&detail);
        commands.entity(column).despawn_children();
        for (r, row) in listed.0.iter().enumerate() {
            let mut rows = Rows {
                commands: &mut commands,
                look: &look,
                letters: &letters,
                scale: scale.1,
                shows: &mut shows,
            };
            rows.draw(column, r, row);
        }
    }
}

/// What drawing the rows takes.
struct Rows<'a, 'w, 's, 'd> {
    commands: &'a mut Commands<'w, 's>,
    look: &'a Look,
    letters: &'a Letters,
    scale: f32,
    shows: &'a mut Shows<'d>,
}

impl Rows<'_, '_, '_, '_> {
    /// Draws the `r`th row.
    fn draw(&mut self, column: Entity, r: usize, row: &Row) {
        let look = self.look;
        let holder = self.commands.spawn((
            Laid {
                width: Some(look.row.width()),
                height: Some(look.row.height()),
                ..default()
            },
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(column),
        ));
        let holder = holder.id();
        if let Some((at, font, colour)) = &look.name {
            let colour = if row.besieged { look.besieged } else { *colour };
            let clipped = Node {
                overflow: Overflow::clip_x(),
                ..default()
            };
            let at = Laid::over(*at, Vec2::ZERO);
            let name = (at, clipped, Pickable::IGNORE, ChildOf(holder));
            let name = self.commands.spawn(name).id();
            self.commands.spawn((
                self.letters.text(font, &row.name, colour),
                TextLayout::new(Justify::Left, LineBreak::NoWrap),
                ChildOf(name),
            ));
        }
        if let Some((at, font)) = &look.economy {
            let status = Status::Building(row.centre.building);
            self.commands.spawn((
                Laid::over(*at, Vec2::ZERO),
                Node::default(),
                Economy::of(status, font.clone()),
                Hint(String::new()),
                Pickable::default(),
                ChildOf(holder),
            ));
        }
        if let Some(bar) = &look.bar {
            (self.commands).spawn(laid::pictured(holder, look.line, bar.clone()));
        }
        let tint = row.besieged.then_some(look.tint);
        let centre = (Part::Centre(r), Some(&row.centre));
        self.place(holder, look.along.border, centre, tint);
        for (i, held) in row.places.iter().enumerate() {
            let across = look.along.structure(i, self.scale);
            self.place(holder, across, (Part::Place(r, i), held.as_ref()), None);
        }
    }

    /// Draws a place `across` the line: its frame, and over it its
    /// structure's picture, or plain black.
    fn place(
        &mut self,
        row: Entity,
        across: f32,
        (part, held): (Part, Option<&Structure>),
        tint: Option<Color>,
    ) {
        let look = self.look;
        let at = (look.place).moved(look.line.left + across, look.line.top + look.down);
        let mut card = self.commands.spawn((
            Laid::over(at, Vec2::ZERO),
            Node::default(),
            crate::ui::Blocks,
            bevy::ui::RelativeCursorPosition::default(),
            ChildOf(row),
        ));
        self.shows.hook_structure(&mut card, part, held);
        let card = card.id();
        for (element, image) in &look.frames {
            let holds = vec![element.clone()];
            laid::look(self.commands, card, image.clone(), look.place, holds);
        }
        let picture = held.and_then(|s| match s.going_up {
            true => self.shows.greyed_picture(s.template.as_str()),
            false => self.shows.picture(s.template.as_str()),
        });
        let mut inside = self.commands.spawn((
            Laid::over(look.picture, Vec2::ZERO),
            Node::default(),
            BackgroundColor(Color::BLACK),
            Pickable::IGNORE,
            ChildOf(card),
        ));
        if let Some(picture) = picture {
            let image = ImageNode::new(picture).with_color(tint.unwrap_or(Color::WHITE));
            inside.insert(image.with_mode(NodeImageMode::Stretch));
        }
    }
}

/// Takes down what [`spawn`] read.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<Look>();
}
