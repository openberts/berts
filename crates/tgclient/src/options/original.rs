//! The options as the game's own dialog draws them, from its layout,
//! fitted to the window at the layouts' 4:3 shape. What the dialog sets
//! that isn't offered here is left out, with what's drawn for it, and what's
//! offered that it hasn't got goes where there's room among the rest.

use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;
use tgdata::OptionsPage;
use tgdata::options_dialog::{Drawn as Element, Used};
use tgdata::widgets::{Bounds, Edge, Rect, ViewElement, Widget};

use super::{
    Caption, Does, Group, InList, Kind, NicknameBox, Open, Options, Pending, Pick, Setting, Shows,
    Tab, Undrawn,
};
use crate::background::Background;
use crate::components::{Control, Level};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::fields::Field;
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Stage};
use crate::hud::original::widgets::{self, Opened};
use crate::ui::{Chosen, Hint};
use crate::{Look, Nickname, Screen};

/// How far apart rows are where there's only the one to go by.
const PITCH: f32 = 44.0;

/// On what opens a list of choices, where the list goes: under its
/// dropdown, which is a copy of the layout's.
#[derive(Component)]
pub(super) struct Opens {
    setting: Setting,
    stage: Entity,
    dropdown: Widget,
    at: Rect,
}

/// The list that's open, as drawn.
#[derive(Component)]
pub(super) struct List;

/// How a setting's control stands.
type Offered = (
    Entity,
    &'static Setting,
    &'static Caption,
    Option<&'static Level>,
    Option<&'static Chosen>,
);

/// Where a setting goes on its page.
struct Row<'a> {
    setting: Setting,
    /// The widget it's drawn as, its own or one like it.
    used: Used<'a>,
    /// How far it is from where the layout has that widget.
    moved: Vec2,
    /// Whether the layout's words for the widget are its own.
    own: bool,
    /// What the column it starts is called, in place of the layout's title.
    heads: Option<&'a str>,
}

impl Row<'_> {
    fn at(&self) -> Rect {
        shifted(self.used.at, self.moved)
    }
}

fn shifted(at: Rect, by: Vec2) -> Rect {
    Rect {
        left: at.left + by.x,
        top: at.top + by.y,
        right: at.right + by.x,
        bottom: at.bottom + by.y,
    }
}

/// Whether two rectangles are partly in the same column.
fn overlap(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right
}

/// Whether a widget sets what a setting of `kind` does.
fn suits(widget: &Widget, kind: Kind) -> bool {
    widget.kind.as_deref()
        == Some(match kind {
            Kind::Switch => "TOGGLE_BUTTON",
            Kind::Slider => "SLIDER_ADVANCED",
            Kind::List => "DROPDOWN",
            Kind::Text => "EDITBOX",
        })
}

/// A setting to place on a page.
#[derive(Clone, Copy)]
struct Placing<'a> {
    setting: Setting,
    /// The layout's widget for it, if it has one.
    widget: Option<&'a str>,
    /// What to call the column it starts, if it starts one.
    heads: Option<&'a str>,
}

/// Where each of a group's `settings` goes on `page`, given each one's
/// widget in the layout: where that is, or else, without one, in place of a
/// widget like it that nothing here sets, or carrying on down after the
/// last like it as far as there's room, and then in the next column, which
/// one that starts a column goes straight to.
/// `taken` says which widgets are set by something.
fn rows<'a>(page: &OptionsPage<'a>, settings: &[Placing<'a>], taken: &[&str]) -> Vec<Row<'a>> {
    let mut rows: Vec<Row> = Vec::new();
    for &Placing {
        setting, widget, ..
    } in settings
    {
        let own = page
            .used
            .iter()
            .find(|u| Some(u.widget.name.as_str()) == widget);
        if let Some(&used) = own {
            rows.push(Row {
                setting,
                used,
                moved: Vec2::ZERO,
                own: true,
                heads: None,
            });
        }
    }
    // Which panel is the group's, by whatever of it is there.
    let Some(panel) = rows.first().map(|r| r.used.panel) else {
        return rows;
    };
    let placed = |rows: &[Row], setting| rows.iter().any(|r: &Row| r.setting == setting);
    for &Placing { setting, heads, .. } in settings {
        if placed(&rows, setting) {
            continue;
        }
        let mut alike: Vec<Used> = (page.used.iter().copied())
            .filter(|u| u.panel == panel && suits(u.widget, setting.kind()))
            .collect();
        alike.sort_by(|a, b| a.at.top.total_cmp(&b.at.top));
        let free = alike.iter().find(|u| {
            heads.is_none()
                && !taken.contains(&u.widget.name.as_str())
                && !rows.iter().any(|r| r.used.widget.name == u.widget.name)
        });
        if let Some(&used) = free {
            rows.push(Row {
                setting,
                used,
                moved: Vec2::ZERO,
                own: false,
                heads: None,
            });
            continue;
        }
        let (Some(&first), Some(&last)) = (alike.first(), alike.last()) else {
            continue;
        };
        let pitch = match alike.len() {
            0 | 1 => PITCH,
            n => last.at.top - alike[n - 2].at.top,
        };
        let suited = |r: &&Row| suits(r.used.widget, setting.kind());
        let Some(after) = rows.iter().rfind(suited) else {
            continue;
        };
        let mut moved = after.moved + Vec2::new(0.0, after.used.at.top - last.at.top + pitch);
        let full = shifted(last.at, moved).bottom > floor(page, last, moved.x);
        if (heads.is_some() || full)
            && let Some(across) = next_column(page, first.at)
        {
            moved = Vec2::new(across, first.at.top - last.at.top);
        }
        rows.push(Row {
            setting,
            used: last,
            moved,
            own: false,
            heads,
        });
    }
    rows
}

/// How far down there's room under `last`, `across` from its own column:
/// to the next thing the page draws, or its bottom.
fn floor(page: &OptionsPage, last: Used, across: f32) -> f32 {
    let column = shifted(last.at, Vec2::new(across, 0.0));
    let drawn = page.drawn.iter().map(|d| d.element.bounds.place(d.within));
    let titles = page.titles.iter().map(|(_, at)| *at);
    (drawn.chain(titles))
        .filter(|at| at.top >= last.at.bottom && overlap(*at, column))
        .map(|at| at.top)
        .fold(Rect::SCREEN.bottom, f32::min)
}

/// How far across the next column is from what's at `at`: as far as its
/// title is from the title over `at`.
fn next_column(page: &OptionsPage, at: Rect) -> Option<f32> {
    let tops = page.titles.iter().map(|(_, title)| *title);
    let over = (tops.clone())
        .filter(|t| t.top < at.top && overlap(*t, at))
        .max_by(|a, b| a.top.total_cmp(&b.top))?;
    tops.filter(|t| t.top == over.top && t.left > over.left)
        .map(|t| t.left - over.left)
        .min_by(f32::total_cmp)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    pages: Query<(Entity, &Pending), Undrawn>,
    tab: Res<Tab>,
    options: Res<Options>,
    nickname: Res<Nickname>,
    screen: Res<State<Screen>>,
    (background, look): (Option<Res<Background>>, Option<Res<Look>>),
    settings: Query<Offered>,
    tabs: Query<(Entity, &Shows)>,
    buttons: Query<(Entity, &Does)>,
    mut drawing: Drawing,
) {
    let Ok((page, pending)) = pages.single() else {
        return;
    };
    commands.entity(page).insert(Drawn);
    drawing.draw(|kit| {
        let dialog = kit.game().options_dialog();
        let Some(dialog) = &*dialog else {
            return;
        };
        let covers = dialog.0.bounds(Rect::SCREEN) == Rect::SCREEN;
        let over_menu = *screen.get() == Screen::Options;
        let whole = Node {
            width: percent(100),
            height: percent(100),
            ..default()
        };
        let picture = commands.spawn((Picture, whole, ChildOf(page))).id();
        if covers || over_menu {
            commands
                .entity(picture)
                .insert(BackgroundColor(Color::BLACK));
        }
        let clipped = Node {
            position_type: PositionType::Absolute,
            overflow: Overflow::clip(),
            ..default()
        };
        let stage = commands.spawn((Stage, clipped, ChildOf(picture))).id();
        // What shows round a dialog that leaves a margin is what it was
        // opened over: in a match that's still there beneath
        // ([options#margin-shows-behind]).
        if !covers && over_menu {
            let version = look.as_ref().map_or("", |look| look.version);
            let behind = background.as_ref().and_then(|b| b.0.as_ref());
            crate::menu::original::behind(&mut commands, stage, behind, version, kit);
        }
        if let Some(view) = &dialog.0.view {
            laid::elements(&mut commands, stage, view, Rect::SCREEN, kit);
        }
        let within = dialog.0.bounds(Rect::SCREEN);
        for (control, shows) in &tabs {
            let Some(button) = dialog.0.child(shows.0.widget()) else {
                continue;
            };
            let at = button.bounds(within);
            let mut drawn = widgets::switch(&mut commands, stage, (button, at), None, kit);
            drawn.insert(Chosen(shows.0 == *tab));
            hint(&mut drawn, button, kit);
            drawn::draws(&mut drawn, control);
        }
        for (control, does) in &buttons {
            let Some(button) = dialog.0.child(does.widget()) else {
                continue;
            };
            let placed = (button, within);
            let mut drawn = laid::button(&mut commands, stage, placed, "", false, kit);
            drawn::draws(&mut drawn, control);
        }

        let groups = Group::ALL.into_iter().filter(|g| g.tab() == *tab);
        let mut placing: Vec<Vec<Placing>> = Vec::new();
        for group in groups {
            let settings = group.settings(&options).into_iter();
            let mut settings: Vec<Placing> = settings
                .map(|setting| Placing {
                    setting,
                    widget: setting.widget(&options),
                    heads: None,
                })
                .collect();
            // One the layout has nothing of goes beside the group before it.
            match placing.last_mut() {
                Some(before) if settings.iter().all(|s| s.widget.is_none()) => {
                    if let Some(first) = settings.first_mut() {
                        first.heads = Some(options.title(group));
                    }
                    before.append(&mut settings);
                }
                _ => placing.push(settings),
            }
        }
        let taken: Vec<&str> = (placing.iter().flatten())
            .filter_map(|s| s.widget)
            .collect();
        let Some(laid_out) = taken.iter().find_map(|w| dialog.page_with(w)) else {
            return;
        };
        let rows: Vec<Row> = (placing.iter())
            .flat_map(|settings| rows(&laid_out, settings, &taken))
            .collect();
        draw_page(&mut commands, stage, &laid_out, &rows, kit);
        for row in &rows {
            let Some(offered) = settings.iter().find(|(_, s, ..)| **s == row.setting) else {
                continue;
            };
            draw_around(&mut commands, stage, &laid_out, row, &offered.2.0, kit);
            draw_setting(
                &mut commands,
                stage,
                row,
                offered,
                pending.nickname(&nickname),
                kit,
            );
        }
    });
}

/// Draws the panels that have something in them, their titles, and what
/// goes with nothing on them.
fn draw_page(
    commands: &mut Commands,
    stage: Entity,
    page: &OptionsPage,
    rows: &[Row],
    kit: &mut Kit,
) {
    let there = |widget: &Widget| rows.iter().any(|r| r.used.widget.name == widget.name);
    for drawn in &page.drawn {
        let shown = match (frame(drawn), page.drawn_for(drawn)) {
            (true, _) => {
                let at = drawn.element.bounds.place(drawn.within);
                let moved_in = |r: &Row| {
                    let row = r.at();
                    let level = row.top >= at.top && row.bottom <= at.bottom;
                    r.moved.x != 0.0 && level && overlap(row, at)
                };
                page.beside(drawn).iter().any(|u| there(u.widget)) || rows.iter().any(moved_in)
            }
            // With its row, below.
            (false, Some(_)) => false,
            (false, None) => page.beside(drawn).is_empty(),
        };
        if shown {
            laid::elements(commands, stage, drawn.element, drawn.within, kit);
        }
    }
    for &(title, at) in &page.titles {
        let over_moved = |r: &Row| r.moved.x != 0.0 && overlap(r.at(), at) && at.top < r.at().top;
        let shown = page.goes_with(at).is_some_and(there) || rows.iter().any(over_moved);
        let Some(part) = title.label_part().filter(|_| shown) else {
            continue;
        };
        let heads = rows.iter().filter(|r| over_moved(r)).find_map(|r| r.heads);
        let ours = heads.map(|heads| ViewElement {
            text: Some(heads.to_string()),
            ..part.clone()
        });
        laid::elements(commands, stage, ours.as_ref().unwrap_or(part), at, kit);
    }
}

/// Whether what's drawn frames the panel that draws it.
fn frame(drawn: &Element) -> bool {
    drawn.element.tiles.is_some()
}

/// Draws what the page draws with a row's widget, saying `caption` where
/// it says what the widget was for.
fn draw_around(
    commands: &mut Commands,
    stage: Entity,
    page: &OptionsPage,
    row: &Row,
    caption: &str,
    kit: &mut Kit,
) {
    let name = &row.used.widget.name;
    let says = page.caption(name.as_str()).map(|(element, _)| element);
    for drawn in page.drawn.iter().filter(|d| !frame(d)) {
        if page.drawn_for(drawn).is_none_or(|w| w.name != *name) {
            continue;
        }
        let within = shifted(drawn.within, row.moved);
        let renamed = !row.own && says.is_some_and(|s| std::ptr::eq(s, drawn.element));
        let ours = renamed.then(|| ViewElement {
            text: Some(caption.to_string()),
            ..drawn.element.clone()
        });
        let element = ours.as_ref().unwrap_or(drawn.element);
        laid::elements(commands, stage, element, within, kit);
    }
}

fn draw_setting(
    commands: &mut Commands,
    stage: Entity,
    row: &Row,
    (control, &setting, caption, level, chosen): (
        Entity,
        &Setting,
        &Caption,
        Option<&Level>,
        Option<&Chosen>,
    ),
    nickname: &str,
    kit: &mut Kit,
) {
    let (widget, at) = (row.used.widget, row.at());
    match setting.kind() {
        Kind::Switch => {
            let said = (!row.own).then_some(caption.0.as_str());
            let mut drawn = widgets::switch(commands, stage, (widget, at), said, kit);
            drawn.insert(Chosen(chosen.is_some_and(|c| c.0)));
            if row.own {
                hint(&mut drawn, widget, kit);
            }
            drawn::draws(&mut drawn, control);
        }
        Kind::Slider => {
            if let Some(level) = level {
                widgets::slider(commands, stage, (widget, at), (control, level), kit);
            }
        }
        Kind::List => {
            let (opener, words) = widgets::dropdown(commands, stage, (widget, at), kit);
            if let Some([_, text]) = words {
                commands.entity(text).insert(Reads::Words(control));
            }
            let mut opener = commands.entity(opener);
            opener.insert((
                InList,
                Opens {
                    setting,
                    stage,
                    dropdown: widget.clone(),
                    at,
                },
            ));
            if setting == Setting::UiScale {
                opener.insert(Hint(super::UI_SCALE_HINT.into()));
            }
            drawn::draws(&mut opener, control);
        }
        Kind::Text => {
            // Over all of where it goes, as that's worked out already.
            let mut widget = widget.clone();
            if let Some(view) = &mut widget.view {
                view.bounds = Bounds {
                    left: Edge::Start(0.0),
                    top: Edge::Start(0.0),
                    right: Edge::End(0.0),
                    bottom: Edge::End(0.0),
                };
            }
            let typed = Field::new(nickname, tghost::NAME_LONGEST);
            widgets::edit_box(commands, stage, (&widget, at), typed, kit)
                .insert((NicknameBox(nickname.to_string()), Draws(control)));
        }
    }
}

/// Has what's drawn for `widget` say its tooltip, if it has one.
fn hint(drawn: &mut EntityCommands, widget: &Widget, kit: &Kit) {
    if let (_, Some(said)) = widget.tooltip(kit.strings) {
        drawn.insert(Hint(said));
    }
}

/// Draws the open list under what opened it, and takes it down as it
/// closes.
pub(super) fn list(
    mut commands: Commands,
    open: Res<Open>,
    mut openers: Query<(Ref<Opens>, &mut Opened)>,
    picks: Query<(Entity, &Control), With<Pick>>,
    drawn: Query<Entity, With<List>>,
    mut drawing: Drawing,
) {
    if !open.is_changed() && !openers.iter().any(|(opens, _)| opens.is_added()) {
        return;
    }
    for list in &drawn {
        commands.entity(list).despawn();
    }
    for (opens, mut opened) in &mut openers {
        let up = open.0 == Some(opens.setting);
        opened.set_if_neq(Opened(up));
        if !up {
            continue;
        }
        let choices: Vec<_> = (picks.iter())
            .map(|(pick, control)| (pick, control.words.as_str()))
            .collect();
        let under = (&opens.dropdown, opens.at);
        let list = drawing
            .draw(|kit| widgets::list(&mut commands, opens.stage, under, &choices, InList, kit));
        if let Some(list) = list.flatten() {
            commands.entity(list).insert(List);
        }
    }
}

#[cfg(test)]
mod tests {
    use tgdata::OptionsDialog;
    use tgdata::widgets::Fields;

    use super::*;

    fn view([left, top, wide, high]: [f32; 4], text: Option<&str>) -> ViewElement {
        ViewElement {
            name: "View".into(),
            kind: Some(text.map_or("GROUP", |_| "LABEL").into()),
            bounds: Bounds {
                left: Edge::Start(left),
                top: Edge::Start(top),
                right: Edge::Past(wide),
                bottom: Edge::Past(high),
            },
            when: Vec::new(),
            texture: None,
            colour: [1.0; 3],
            text: text.map(Into::into),
            font: None,
            justify: None,
            tiles: None,
            scenes: Vec::new(),
            children: Vec::new(),
            fields: Fields(Vec::new()),
        }
    }

    fn widget(name: &str, kind: &str, at: [f32; 4], children: Vec<Widget>) -> Widget {
        Widget {
            name: name.into(),
            kind: Some(kind.into()),
            visible: true,
            view: Some(view(at, None)),
            parts: Vec::new(),
            children,
            videos: Vec::new(),
            fields: Fields(Vec::new()),
        }
    }

    type At = (Setting, [f32; 2], bool);

    /// Where the video settings go on a page `high`, with two dropdowns 60
    /// apart and a title over each of two columns.
    fn placed(high: f32, heads: Option<&str>) -> Vec<At> {
        let dropdown = |name, top| widget(name, "DROPDOWN", [10.0, top, 100.0, 20.0], vec![]);
        let title = |name, left| widget(name, "LABEL", [left, 10.0, 100.0, 20.0], vec![]);
        let children = vec![
            title("First", 10.0),
            title("Second", 210.0),
            dropdown("DropDownResolution", 100.0),
            dropdown("DropDownGraphicsPreset", 160.0),
        ];
        let mut page = widget("Page", "PANEL", [0.0, 0.0, 1024.0, 768.0], children);
        // Something further down that there's no room past.
        let mut below = page.view.take().unwrap();
        below.children = vec![view([10.0, high, 100.0, 20.0], Some("Advanced"))];
        page.view = Some(below);
        let whole = [0.0, 0.0, 1024.0, 768.0];
        let dialog = OptionsDialog(widget("OptionsDialog", "PANEL", whole, vec![page]));
        let page = dialog.page_with("DropDownResolution").unwrap();
        let settings = [
            (Setting::Window, None, None),
            (Setting::Resolution, Some("DropDownResolution"), None),
            (Setting::Smoothing, None, None),
            (Setting::Theme, None, heads),
            (Setting::UiScale, None, None),
        ];
        let settings = settings.map(|(setting, widget, heads)| Placing {
            setting,
            widget,
            heads,
        });
        rows(&page, &settings, &["DropDownResolution"])
            .iter()
            .map(|r| (r.setting, [r.at().left, r.at().top], r.own))
            .collect()
    }

    #[test]
    fn settings_the_layout_lacks_go_where_there_is_room() {
        assert_eq!(
            placed(700.0, None),
            [
                (Setting::Resolution, [10.0, 100.0], true),
                (Setting::Window, [10.0, 160.0], false),
                (Setting::Smoothing, [10.0, 220.0], false),
                (Setting::Theme, [10.0, 280.0], false),
                (Setting::UiScale, [10.0, 340.0], false),
            ]
        );
    }

    #[test]
    fn settings_there_is_no_room_for_go_in_the_next_column() {
        assert_eq!(
            placed(260.0, None)[2..],
            [
                (Setting::Smoothing, [10.0, 220.0], false),
                (Setting::Theme, [210.0, 100.0], false),
                (Setting::UiScale, [210.0, 160.0], false),
            ]
        );
    }

    #[test]
    fn a_group_the_layout_lacks_starts_the_next_column() {
        assert_eq!(
            placed(700.0, Some("Interface"))[2..],
            [
                (Setting::Smoothing, [10.0, 220.0], false),
                (Setting::Theme, [210.0, 100.0], false),
                (Setting::UiScale, [210.0, 160.0], false),
            ]
        );
    }
}
