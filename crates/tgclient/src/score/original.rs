//! The score screen as the original interface draws it, from its layout,
//! fitted to the window as a [debriefing](crate::leaving) is.

use bevy::image::CompressedImageFormats;
use bevy::prelude::*;
use bevy::text::Font as Face;
use tgdata::Strings;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::{Page, Part, Shown, graph};
use crate::Screen;
use crate::drawn;
use crate::hud::original::Pictures;
use crate::hud::original::laid::{self, Kit, Laid, Stage};
use crate::hud::original::lettering::Letters;
use crate::ui::Gem;

pub(super) const FILE: &str = "UI/Menus/scoring.tgi";

const CHART: &str = "ScoreChart";
const TAB: &str = "Tab";
const SHEET: &str = "ScoreSheet";
const HEADING: &str = "ColumnHeader";
const TABLE: &str = "ViewportPanel";
/// The rows, by whether their side's place is odd.
const ROWS: [(&str, bool); 2] = [("DataRowOdd", true), ("DataRowEven", false)];
const NAME: &str = "RowHeader";
const VALUE: &str = "Datum";
const GRAPH: &str = "ScoreGraph";
const PLOT: &str = "GraphVE";
const MARKS: [&str; 2] = ["XTickLabel", "YTickLabel"];
const REPLAY: &str = "ScoringReplay";
/// The way out, by whether it's back to a debriefing.
const OUT: [(&str, bool); 2] = [("Debriefing", true), ("Exit", false)];

/// What the layout has the buttons that play the match again and that lead
/// out, `back` to a debriefing or not, say.
pub(super) fn ways_said(widgets: &[Widget], back: bool, strings: &Strings) -> [String; 2] {
    let said = |name: &str| {
        let client = widgets.iter().find(|w| w.name == name)?.child("Client")?;
        let text = (client.view.as_ref()).and_then(|v| v.text.as_deref());
        let text = text.or_else(|| client.label_part()?.text.as_deref())?;
        Some(strings.localized(text)).filter(|said| !said.is_empty())
    };
    let out = OUT.iter().find(|(_, b)| *b == back);
    let out = out.and_then(|(name, _)| said(name));
    let or = if back { "Back" } else { "Exit" };
    [
        said(REPLAY).unwrap_or_else(|| "Replay".into()),
        out.unwrap_or_else(|| or.into()),
    ]
}

/// The space after a side's gem.
const GEM_GAP: f32 = 3.0;

/// `at` moved to start `left` from its parent's left, which starts at
/// `from`.
fn moved(at: Rect, from: f32, left: f32) -> Rect {
    Rect {
        left: from + left,
        right: from + left + at.width(),
        ..at
    }
}

/// Draws the toggle that's `which`, and what it says.
fn toggle(
    commands: &mut Commands,
    parent: Entity,
    placed: (&Widget, Rect),
    which: Part,
    on: bool,
    said: &str,
    kit: &mut Kit,
) {
    let (button, words) = laid::toggle(commands, parent, placed, on, kit);
    drawn::draws_the(&mut commands.entity(button), which);
    if let Some((at, part)) = words {
        let laid = Laid::over(at, Vec2::ZERO);
        laid::label(commands, button, laid, part, said.to_string(), kit);
    }
}

/// The most marks the layout has along the graph's bottom and up its side.
pub(super) fn most_marks(widgets: &[Widget]) -> [usize; 2] {
    let graph = widgets.iter().find(|w| w.name == GRAPH);
    let plot = graph.and_then(|g| g.parts.iter().find(|p| p.name == PLOT));
    let [across, up] = graph::MOST;
    let most = |key: &str, or| plot.and_then(|p| p.fields.number(key)).unwrap_or(or);
    [most("x_max_ticks", across), most("y_max_ticks", up)]
}

pub(super) fn spawn(
    commands: &mut Commands,
    page: &Page,
    (game, widgets): (&tgdata::GameData, &[Widget]),
    gem: &Gem,
    images: &mut Assets<Image>,
    faces: &mut Assets<Face>,
    formats: CompressedImageFormats,
) {
    let named = |name: &str| widgets.iter().find(|w| w.name == name);
    let strings = game.strings();
    let gem_size = (gem.0.as_ref()).and_then(|g| images.get(g).map(|i| i.size_f32()));
    let mut pictures = Pictures::new(game, None, images, formats);
    let mut letters = Letters::default();
    let mut kit = Kit {
        pictures: &mut pictures,
        letters: &mut letters,
        faces,
        strings: &strings,
    };
    let kit = &mut kit;
    let on_screen = (Shown, DespawnOnExit(Screen::Score));
    commands.spawn((Camera2d, laid::Drawer, on_screen));
    let window = commands
        .spawn((
            Shown,
            DespawnOnExit(Screen::Score),
            Node {
                width: percent(100),
                height: percent(100),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    let stage = commands
        .spawn((
            Stage,
            Node {
                position_type: PositionType::Absolute,
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(window),
        ))
        .id();

    if let Some(chart) = named(CHART) {
        let at = chart.bounds(Rect::SCREEN);
        if let Some(view) = &chart.view {
            laid::elements(commands, stage, view, Rect::SCREEN, kit);
        }
        tabs(commands, stage, (chart, at), page, kit);
        if let Some(sheet) = named(SHEET) {
            let gem = gem.0.clone().zip(gem_size);
            table(commands, stage, (sheet, sheet.bounds(at)), page, gem, kit);
        }
    }
    if let Some(widget) = named(GRAPH) {
        if let Some(view) = &widget.view {
            laid::elements(commands, stage, view, Rect::SCREEN, kit);
        }
        graphed(commands, stage, widget, page, kit);
    }
    let replay = page.replay.map(|_| (REPLAY, Part::Replay));
    let out = OUT.iter().find(|(_, back)| *back == page.back);
    let out = out.map(|(name, _)| (*name, Part::Out));
    for (name, which) in replay.into_iter().chain(out) {
        let Some(widget) = named(name) else {
            continue;
        };
        let placed = (widget, Rect::SCREEN);
        let mut button = laid::button(commands, stage, placed, "", false, kit);
        drawn::draws_the(&mut button, which);
    }
}

/// Draws the tabs of the chart at `at`.
fn tabs(
    commands: &mut Commands,
    stage: Entity,
    (chart, at): (&Widget, Rect),
    page: &Page,
    kit: &mut Kit,
) {
    let Some(widget) = chart.child(TAB) else {
        return;
    };
    let number = |key: &str| chart.fields.number::<f32>(key).unwrap_or(0.0);
    let (first, width) = (number("tab_left_border"), number("tab_width"));
    for (i, tab) in page.results.tabs.iter().enumerate() {
        let at = moved(widget.bounds(at), at.left, first + width * i as f32);
        let (which, on) = (Part::Tab(i), i == page.viewing.tab);
        toggle(commands, stage, (widget, at), which, on, &tab.name, kit);
    }
}

/// Draws the table in the sheet at `at`: its headings, and a row for each
/// side.
fn table(
    commands: &mut Commands,
    stage: Entity,
    (sheet, at): (&Widget, Rect),
    page: &Page,
    gem: Option<(Handle<Image>, Vec2)>,
    kit: &mut Kit,
) {
    let column = |w: &Widget, i: usize| {
        let number = |key: &str| w.fields.number::<f32>(key).unwrap_or(0.0);
        number("column_left_border") + number("column_width") * i as f32
    };
    if let Some(widget) = sheet.child(HEADING) {
        for (i, c) in page.columns.iter().enumerate() {
            let at = moved(widget.bounds(at), at.left, column(sheet, i));
            let which = Part::Column(page.viewing.tab, i);
            let on = i == page.viewing.column;
            toggle(commands, stage, (widget, at), which, on, &c.name, kit);
        }
    }
    let Some(panel) = sheet.child(TABLE) else {
        return;
    };
    let panel_at = panel.bounds(at);
    let content = laid::scrolling(commands, stage, panel, panel_at, kit.pictures);
    let items = laid::items(panel, panel_at);
    for side in &page.results.sides {
        let kind = ROWS.iter().find(|(_, odd)| *odd == side.odd);
        let Some(widget) = kind.and_then(|(name, _)| panel.find(name)) else {
            continue;
        };
        let at = widget.bounds(Rect {
            left: 0.0,
            top: 0.0,
            right: items.width(),
            bottom: items.height(),
        });
        let laid = Laid {
            width: Some(at.width()),
            height: Some(at.height()),
            ..default()
        };
        let node = Node {
            flex_shrink: 0.0,
            ..default()
        };
        let row = commands
            .spawn((laid, node, Pickable::IGNORE, ChildOf(content)))
            .id();
        if let Some(view) = &widget.view {
            laid::elements(commands, row, &filling(view), at, kit);
        }
        if let Some(name) = widget.child(NAME) {
            let on = !page.viewing.hidden.contains(&side.id);
            let placed = (name, name.bounds(at));
            let (button, words) = laid::toggle(commands, row, placed, on, kit);
            drawn::draws_the(&mut commands.entity(button), Part::Side(side.id));
            if let Some((mut at, part)) = words {
                if let Some((image, size)) = &gem {
                    let font = kit.font(part);
                    let (_, line) = kit.letters.measure(&font, "");
                    // As tall as the line it's a letter of.
                    let size = *size * (line / size.y);
                    marked(commands, button, at, (image, size), side.rgb);
                    at.left += size.x + GEM_GAP;
                }
                let laid = Laid::over(at, Vec2::ZERO);
                laid::label(commands, button, laid, part, side.name.clone(), kit);
            }
        }
        let Some((value, part)) = widget.child(VALUE).and_then(|v| Some((v, v.label_part()?)))
        else {
            continue;
        };
        for (i, c) in page.columns.iter().enumerate() {
            let mut at = part
                .bounds
                .place(moved(value.bounds(at), at.left, column(widget, i)));
            let said = side.said(c);
            if let (Some(rgb), Some((image, size))) = (side.gem(c), &gem) {
                let font = kit.font(part);
                let (words, line) = kit.letters.measure(&font, &said);
                let size = *size * (line / size.y);
                // The two are lined up together, as the label's words are.
                let spare = (at.width() - size.x - GEM_GAP - words).max(0.0);
                let before = match part.justify.as_deref().map(str::to_ascii_lowercase) {
                    Some(j) if j.starts_with("center") => spare / 2.0,
                    Some(j) if j.starts_with("right") => spare,
                    _ => 0.0,
                };
                let gem_at = Rect {
                    left: at.left + before,
                    ..at
                };
                marked(commands, row, gem_at, (image, size), rgb);
                at.left += size.x + GEM_GAP;
            }
            let laid = Laid::over(at, Vec2::ZERO);
            laid::label(commands, row, laid, part, said, kit);
        }
    }
}

/// Draws a side's gem in its colour, `size` big, at the top left of `at`.
fn marked(
    commands: &mut Commands,
    parent: Entity,
    at: Rect,
    (image, size): (&Handle<Image>, Vec2),
    rgb: [f32; 3],
) {
    let at = Rect {
        right: at.left + size.x,
        bottom: at.top + size.y,
        ..at
    };
    commands.spawn((
        Laid::over(at, Vec2::ZERO),
        Node::default(),
        ImageNode::new(image.clone())
            .with_mode(NodeImageMode::Stretch)
            .with_color(Color::srgb_from_array(rgb)),
        Pickable::IGNORE,
        ChildOf(parent),
    ));
}

/// `view` over the whole of what it's placed within, which its bounds have
/// already been taken for.
fn filling(view: &ViewElement) -> ViewElement {
    ViewElement {
        bounds: Default::default(),
        ..view.clone()
    }
}

/// Draws the graph `widget` lays out.
fn graphed(commands: &mut Commands, stage: Entity, widget: &Widget, page: &Page, kit: &mut Kit) {
    let within = widget.bounds(Rect::SCREEN);
    let Some(plot) = widget.parts.iter().find(|p| p.name == PLOT) else {
        return;
    };
    let at = plot.bounds.place(within);
    let long = ["x_tick_length", "y_tick_length"].map(|k| plot.fields.number(k).unwrap_or(0.0));
    let colour = Color::srgb_from_array(plot.colour);
    for axis in page.chart.axes(at, long) {
        commands.spawn((
            Laid::over(axis, Vec2::ZERO),
            graph::thin(),
            BackgroundColor(colour),
            ChildOf(stage),
        ));
    }
    for (stroke, colour) in page.strokes(at) {
        commands.spawn((
            Laid::over(stroke.at, Vec2::ZERO),
            Node::default(),
            stroke.turned(),
            BackgroundColor(colour),
            ChildOf(stage),
        ));
    }
    let [across, up] = MARKS.map(|name| {
        let label = widget.child(name)?;
        Some((label.bounds(within), label.label_part()?))
    });
    if let Some((label_at, part)) = across {
        for (x, said) in page.chart.across(at) {
            let at = moved(label_at, x, -label_at.width() / 2.0);
            let laid = Laid::over(part.bounds.place(at), Vec2::ZERO);
            laid::label(commands, stage, laid, part, said, kit);
        }
    }
    if let Some((label_at, part)) = up {
        let font = kit.font(part);
        let (_, line) = kit.letters.measure(&font, "");
        for (y, said) in page.chart.up(at) {
            let at = Rect {
                top: y - line / 2.0,
                bottom: y - line / 2.0 + label_at.height(),
                ..label_at
            };
            let laid = Laid::over(part.bounds.place(at), Vec2::ZERO);
            laid::label(commands, stage, laid, part, said, kit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_say_what_the_layout_names_for_them() {
        let widget = |name: &str, view, children| Widget {
            name: name.into(),
            kind: None,
            visible: true,
            view,
            parts: Vec::new(),
            children,
            videos: Vec::new(),
            fields: Default::default(),
        };
        let button = |name: &str, text: &str| {
            let view = ViewElement {
                name: "View".into(),
                kind: None,
                bounds: Default::default(),
                when: Vec::new(),
                texture: None,
                colour: [1.0; 3],
                text: Some(text.into()),
                font: None,
                justify: None,
                tiles: None,
                scenes: Vec::new(),
                children: Vec::new(),
                fields: Default::default(),
            };
            widget(name, None, vec![widget("Client", Some(view), Vec::new())])
        };
        let mut strings = Strings::default();
        strings.insert("text_2", "Again".into());
        strings.insert("text_4", "Close".into());
        let layout = [button(REPLAY, "#text_2"), button("Exit", "#text_4")];
        assert_eq!(ways_said(&layout, false, &strings), ["Again", "Close"]);
        // Where the layout has none.
        assert_eq!(ways_said(&layout, true, &strings), ["Again", "Back"]);
        assert_eq!(ways_said(&[], false, &strings), ["Replay", "Exit"]);
    }
}
