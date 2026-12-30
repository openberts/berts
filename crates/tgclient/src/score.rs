//! The score screen: each side's statistics by tab, over a graph of one of
//! them, which every match but a campaign mission leaves for, and a
//! mission's debriefing opens. [scoring](../../../docs/spec/scoring.toml)
//! says what it shows, under "Score screen".

use std::collections::BTreeSet;

use bevy::ecs::system::SystemParam;
use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use tgdata::{Id, ScoreColumn, ScoreTab, ShownAs, Statistic};
use tgsim::{Favored, Recorded};

use crate::campaigns::Playing;
use crate::components::{Control, ControlOf};
use crate::drawn;
use crate::hud::Hud;
use crate::lan::Staged;
use crate::loading::{Again, Places};
use crate::messages::MessageLog;
use crate::ui::{Chosen, Font, Gem, Ink, Surface, label, panel};
use crate::{Leaders, Screen, Sim};

mod graph;
mod original;

pub struct ScorePlugin;

impl Plugin for ScorePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Lobby), |mut commands: Commands| {
            commands.remove_resource::<Again>()
        })
        .add_systems(OnEnter(Screen::Score), (describe, stand, spawn).chain())
        // Ahead of everything else in the frame, so that nothing asks for
        // changes to what this takes down.
        .add_systems(
            First,
            (stand, spawn)
                .chain()
                .run_if(in_state(Screen::Score))
                .run_if(resource_exists_and_changed::<Viewing>),
        );
    }
}

/// What the match just left was scored.
#[derive(Resource, Clone, Debug)]
pub(crate) struct Results {
    pub(crate) tabs: Vec<ScoreTab>,
    pub(crate) sides: Vec<Side>,
    kind: Kind,
}

/// What was played, which says where the screen goes on to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Mission,
    Single,
    Multiplayer,
}

/// A side's row of the table, and its line on the graph.
#[derive(Clone, Debug)]
pub(crate) struct Side {
    id: u32,
    pub(crate) name: String,
    rgb: [f32; 3],
    /// Whether its place among the map's sides is an odd one, counting
    /// from 1.
    odd: bool,
    recorded: Vec<Recorded>,
    /// Each of its favourites there is, by its statistic.
    favorites: Vec<(Id, Named)>,
    /// What's said where there's none.
    none: String,
}

/// A favourite as it's shown: its name, and for a side that has a gem, the
/// gem's colour.
#[derive(Clone, Debug, PartialEq)]
struct Named {
    name: String,
    gem: Option<[f32; 3]>,
}

impl Side {
    /// Each value `id` was recorded at, oldest first.
    fn values<'a>(&'a self, id: &'a Id) -> impl Iterator<Item = f32> + 'a {
        let of = move |r: &Recorded| r.values.iter().find(|(i, _)| i == id).map(|v| v.1);
        self.recorded.iter().filter_map(of)
    }

    fn favorite(&self, column: &ScoreColumn) -> Option<&Named> {
        let found = self.favorites.iter().find(|(id, _)| *id == column.ids);
        found.map(|(_, named)| named)
    }

    /// The colour of the gem before what the table says of `column`, if it
    /// has one.
    fn gem(&self, column: &ScoreColumn) -> Option<[f32; 3]> {
        self.favorite(column)?.gem
    }

    /// What the table says of `column`: its value as last recorded, or the
    /// name of a favourite ([scoring#favourite-shown]).
    ///
    /// [scoring#favourite-shown]: ../../../docs/spec/scoring.toml
    pub(crate) fn said(&self, column: &ScoreColumn) -> String {
        if column.shown == ShownAs::Name {
            let named = self.favorite(column);
            return named.map_or_else(|| self.none.clone(), |n| n.name.clone());
        }
        let last = self.values(&column.ids).last();
        last.map_or(String::new(), |v| written(v, column.shown))
    }
}

/// What's being looked at: a tab, one of its columns, on the graph, and
/// the sides whose lines are hidden.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct Viewing {
    tab: usize,
    column: usize,
    hidden: BTreeSet<u32>,
    /// Whether it was opened from the lobby, which it then goes back to.
    from_lobby: bool,
}

/// What else of the match being left its rows need: its sides' names and
/// their places on the map.
#[derive(SystemParam)]
pub(crate) struct Rows<'w> {
    leaders: Option<Res<'w, Leaders>>,
    log: Option<Res<'w, MessageLog>>,
    places: Option<Res<'w, Places>>,
}

/// Keeps what `sim` was scored, as it's left, for the screen to show.
pub(crate) fn keep(
    commands: &mut Commands,
    sim: &mut Sim,
    game: &tgdata::GameData,
    rows: &Rows,
    kind: Kind,
) {
    sim.0.record_leaving();
    let map = rows.log.as_ref().map(|l| l.map_strings());
    let map = map.unwrap_or_default();
    let named = |player: &tgmap::Player| match &rows.leaders {
        Some(leaders) => leaders.owner(player, &sim.0.sides, &map),
        None => player.name.clone(),
    };
    let places = rows.places.as_ref().map_or(&[][..], |p| &p.0);
    let listings = game.listings();
    let called = |template: &Id| {
        let listed = listings.get(template);
        listed.map_or_else(|| template.to_string(), |l| l.name.clone())
    };
    let none = game.strings().or("score_graph_none", "None");
    let sides = sides(&sim.0, places, named, called, &none);
    commands.insert_resource(Results {
        tabs: game.score_tabs(),
        sides,
        kind,
    });
    commands.insert_resource(Viewing::default());
}

/// The rows of `world`'s sides, `named` so, in the map's order, `places`
/// being all the map has ([scoring#score-rows]), with their favourite
/// templates `called` so, or `none`.
///
/// [scoring#score-rows]: ../../../docs/spec/scoring.toml
fn sides(
    world: &tgsim::World,
    places: &[u32],
    named: impl Fn(&tgmap::Player) -> String,
    called: impl Fn(&Id) -> String,
    none: &str,
) -> Vec<Side> {
    let shown = |favored: &Favored| match favored {
        Favored::Template(template) => Some(Named {
            name: called(template),
            gem: None,
        }),
        Favored::Side(id) => world.sides.player(*id).map(|side| Named {
            name: named(side),
            gem: (!side.independent).then_some(side.rgb),
        }),
    };
    let favorites = |player: u32| {
        (world.rules().statistics.iter())
            .filter_map(|(id, statistic)| {
                let Statistic::Favorite(favorite) = statistic else {
                    return None;
                };
                Some((id.clone(), shown(world.favorite(player, *favorite)?)?))
            })
            .collect()
    };
    let row = |(i, player): (usize, &tgmap::Player)| {
        let place = places.iter().position(|&p| p == player.id).unwrap_or(i);
        Side {
            id: player.id,
            name: named(player),
            rgb: player.rgb,
            odd: place.is_multiple_of(2),
            recorded: (world.tallies.get(&player.id))
                .map(|t| t.recorded.clone())
                .unwrap_or_default(),
            favorites: favorites(player.id),
            none: none.to_string(),
        }
    };
    (tgmap::sides(&world.sides.players).enumerate())
        .map(row)
        .collect()
}

/// `value` as the screen writes it ([scoring#score-values]).
///
/// [scoring#score-values]: ../../../docs/spec/scoring.toml
fn written(value: f32, shown: ShownAs) -> String {
    let whole = match shown {
        ShownAs::Rounded => value.round(),
        _ => value.floor(),
    };
    (whole as i64).to_string()
}

/// Where the screen's Exit goes, or its Back ([scoring#score-way-out]).
///
/// [scoring#score-way-out]: ../../../docs/spec/scoring.toml
fn way_out(kind: Kind, from_lobby: bool, staged: bool) -> Screen {
    match kind {
        _ if from_lobby => Screen::Lobby,
        Kind::Mission => Screen::Debriefing,
        Kind::Single => Screen::Lobby,
        Kind::Multiplayer if staged => Screen::Lobby,
        Kind::Multiplayer => Screen::Lan,
    }
}

/// Leaves the screen.
fn leave(
    _: On<Activate>,
    results: Res<Results>,
    viewing: Res<Viewing>,
    staged: Option<Res<Staged>>,
    mut next: ResMut<NextState<Screen>>,
) {
    next.set(way_out(results.kind, viewing.from_lobby, staged.is_some()));
}

/// Opens the screen from the lobby, on the match just left.
pub(crate) fn open_from_lobby(
    _: On<Activate>,
    mut viewing: ResMut<Viewing>,
    mut next: ResMut<NextState<Screen>>,
) {
    viewing.from_lobby = true;
    next.set(Screen::Score);
}

/// Plays the same thing again, at once ([scoring#score-replay]).
///
/// [scoring#score-replay]: ../../../docs/spec/scoring.toml
fn replay(_: On<Activate>, mut commands: Commands) {
    commands.queue(|world: &mut World| {
        let mission = (world.get_resource::<Results>()).is_some_and(|r| r.kind == Kind::Mission);
        if let Some(&Playing {
            campaign, mission, ..
        }) = (world.get_resource::<Playing>()).filter(|_| mission)
        {
            crate::campaigns::play(world, campaign, mission, true);
            return;
        }
        let Some(again) = world.remove_resource::<Again>() else {
            return;
        };
        world.insert_resource(again.pending(Screen::Lobby));
        (world.resource_mut::<NextState<Screen>>()).set(Screen::Loading);
    });
}

fn show_tab(tab: usize) -> impl Fn(On<Activate>, ResMut<Viewing>) {
    move |_, mut viewing| (viewing.tab, viewing.column) = (tab, 0)
}

fn show_column(column: usize) -> impl Fn(On<Activate>, ResMut<Viewing>) {
    move |_, mut viewing| viewing.column = column
}

/// Shows or hides `side`'s line on the graph.
fn show_side(side: u32) -> impl Fn(On<Activate>, ResMut<Viewing>) {
    move |_, mut viewing| {
        if !viewing.hidden.remove(&side) {
            viewing.hidden.insert(side);
        }
    }
}

/// Which of the screen's controls one is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// A tab, by its place.
    Tab(usize),
    /// A tab's column, by the tab's place and its own, there while the
    /// tab's looked at.
    Column(usize, usize),
    /// Shows a side's line on the graph.
    Side(u32),
    Replay,
    Out,
}

/// Whether the screen leads back to a debriefing.
fn leads_back(results: &Results, viewing: &Viewing) -> bool {
    way_out(results.kind, viewing.from_lobby, false) == Screen::Debriefing
}

/// Describes the screen's controls, for either interface to draw.
fn describe(
    mut commands: Commands,
    results: Option<Res<Results>>,
    viewing: Res<Viewing>,
    again: Option<Res<Again>>,
    data: Res<crate::Data>,
) {
    if let Some(results) = results {
        let (widgets, strings) = (data.0.menu_widgets(original::FILE), data.0.strings());
        let words = original::ways_said(&widgets, leads_back(&results, &viewing), &strings);
        offer(&mut commands, &results, &viewing, again.is_some(), words);
    }
}

/// The screen's controls, with Replay if there's something to play `again`,
/// it and the way out saying `words`.
fn offer(
    commands: &mut Commands,
    results: &Results,
    viewing: &Viewing,
    again: bool,
    [again_said, out_said]: [String; 2],
) {
    let root = commands.spawn(DespawnOnExit(Screen::Score)).id();
    let control = |part, id: String, words: &str| {
        let control = Control::new(id, words);
        (control, part, Visibility::default(), ControlOf(root))
    };
    for (i, tab) in results.tabs.iter().enumerate() {
        let id = format!("score.tab.{}", crate::ui::slug(&tab.name));
        let tab = (control(Part::Tab(i), id, &tab.name), Chosen(false));
        commands.spawn(tab).observe(show_tab(i));
    }
    for (t, tab) in results.tabs.iter().enumerate() {
        for (i, column) in tab.columns.iter().enumerate() {
            let id = format!("score.column.{}", crate::ui::slug(column.ids.as_str()));
            let column = control(Part::Column(t, i), id, &column.name);
            (commands.spawn((column, Chosen(false)))).observe(show_column(i));
        }
    }
    for side in &results.sides {
        let id = format!("score.side.{}", side.id);
        let shown = control(Part::Side(side.id), id, &side.name);
        (commands.spawn((shown, Chosen(false)))).observe(show_side(side.id));
    }
    if again && results.kind != Kind::Multiplayer {
        let id = "score.replay".to_string();
        (commands.spawn(control(Part::Replay, id, &again_said))).observe(replay);
    }
    let id = match leads_back(results, viewing) {
        true => "score.back",
        false => "score.exit",
    };
    (commands.spawn(control(Part::Out, id.to_string(), &out_said))).observe(leave);
}

/// Keeps the screen's controls as chosen, and as there, as what's looked at
/// has them.
fn stand(viewing: Res<Viewing>, mut parts: Query<(&Part, &mut Chosen, &mut Visibility)>) {
    for (part, mut chosen, mut visibility) in &mut parts {
        let (on, there) = match *part {
            Part::Tab(tab) => (tab == viewing.tab, true),
            Part::Column(tab, column) => (column == viewing.column, tab == viewing.tab),
            Part::Side(side) => (!viewing.hidden.contains(&side), true),
            Part::Replay | Part::Out => continue,
        };
        chosen.set_if_neq(Chosen(on));
        visibility.set_if_neq(crate::ui::visible(there));
    }
}

/// Everything on the screen, to draw it afresh.
#[derive(Component)]
struct Shown;

/// What the screen shows, as it's drawn.
struct Page<'a> {
    results: &'a Results,
    viewing: &'a Viewing,
    /// The columns of the tab it's on.
    columns: &'a [ScoreColumn],
    chart: graph::Chart,
    /// What the control that plays the match again says, if it can be.
    replay: Option<&'a str>,
    /// What the way out says.
    out: &'a str,
    /// Whether it leads back to a debriefing.
    back: bool,
}

/// Draws the screen, afresh each time what's looked at changes.
#[allow(clippy::too_many_arguments)]
fn spawn(
    mut commands: Commands,
    results: Option<Res<Results>>,
    viewing: Res<Viewing>,
    parts: Query<(&Part, &Control)>,
    (data, hud, gem): (Res<crate::Data>, Res<Hud>, Res<Gem>),
    drawn: Query<Entity, With<Shown>>,
    mut images: ResMut<Assets<Image>>,
    mut faces: ResMut<Assets<bevy::text::Font>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    drawn.iter().for_each(|e| commands.entity(e).despawn());
    let Some(results) = results else {
        return;
    };
    let widgets = data.0.menu_widgets(original::FILE);
    let columns = (results.tabs.get(viewing.tab)).map_or(&[][..], |t| &t.columns);
    let lines = columns.get(viewing.column).map(|c| {
        let of = |s: &Side| s.values(&c.ids).collect::<Vec<_>>();
        results.sides.iter().map(of).collect::<Vec<_>>()
    });
    let words = |which| {
        let mut parts = parts.iter();
        let found = parts.find(|(part, _)| **part == which);
        found.map(|(_, control)| control.words.as_str())
    };
    let records = results.sides.iter().map(|s| s.recorded.len());
    let page = Page {
        results: &results,
        viewing: &viewing,
        columns,
        chart: graph::Chart::of(
            lines.unwrap_or_default(),
            records.max().unwrap_or(0),
            original::most_marks(&widgets),
        ),
        replay: words(Part::Replay),
        out: words(Part::Out).unwrap_or_default(),
        back: leads_back(&results, &viewing),
    };
    match *hud {
        Hud::Original => original::spawn(
            &mut commands,
            &page,
            (&data.0, &widgets),
            &gem,
            &mut images,
            &mut faces,
            formats.0,
        ),
        Hud::Modern => modern(&mut commands, &page, &gem),
    }
}

/// How big the graph is in this project's own interface, and the room left
/// of it and below it for what its marks say.
const GRAPH: Vec2 = Vec2::new(860.0, 220.0);
const GUTTER: Vec2 = Vec2::new(70.0, 34.0);
/// How far a mark sticks out of the graph.
const TICK: f32 = 8.0;
const NAME_WIDTH: f32 = 230.0;
const COLUMN_WIDTH: f32 = 150.0;

/// Draws the screen in this project's own interface, its toggles as chosen
/// as they're to be from the start, since it's drawn afresh with each
/// change.
fn modern(commands: &mut Commands, page: &Page, gem: &Gem) {
    commands.spawn((Camera2d, Shown, DespawnOnExit(Screen::Score)));
    let root = commands
        .spawn((
            Shown,
            DespawnOnExit(Screen::Score),
            Node {
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(12),
                padding: UiRect::all(px(16)),
                ..default()
            },
        ))
        .id();
    let row = |commands: &mut Commands, parent: Entity| {
        let node = Node {
            column_gap: px(8),
            align_items: AlignItems::Center,
            flex_shrink: 0.0,
            ..default()
        };
        commands.spawn((node, ChildOf(parent))).id()
    };
    let boxed = |commands: &mut Commands| {
        let node = Node {
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12)),
            row_gap: px(4),
            width: px(GRAPH.x + GUTTER.x + 48.0),
            flex_shrink: 0.0,
            ..default()
        };
        let boxed = panel(Surface::Panel, node);
        commands.spawn((ChildOf(root), boxed)).id()
    };
    let tabs = row(commands, root);
    for (i, tab) in page.results.tabs.iter().enumerate() {
        let toggle = crate::ui::toggle(tab.name.clone(), Font::Body);
        let mut toggle = commands.spawn((toggle, ChildOf(tabs)));
        toggle.insert(Chosen(i == page.viewing.tab));
        drawn::draws_the(&mut toggle, Part::Tab(i));
    }
    let table = boxed(commands);
    let cell = |width: f32| Node {
        width: px(width),
        justify_content: JustifyContent::Center,
        flex_shrink: 0.0,
        ..default()
    };
    let headings = row(commands, table);
    commands.spawn((cell(NAME_WIDTH), ChildOf(headings)));
    for (i, column) in page.columns.iter().enumerate() {
        let held = commands.spawn((cell(COLUMN_WIDTH), ChildOf(headings))).id();
        let toggle = crate::ui::toggle(column.name.clone(), Font::Body);
        let mut toggle = commands.spawn((toggle, ChildOf(held)));
        toggle.insert(Chosen(i == page.viewing.column));
        drawn::draws_the(&mut toggle, Part::Column(page.viewing.tab, i));
    }
    for side in &page.results.sides {
        let line = row(commands, table);
        let name = commands
            .spawn((
                Node {
                    column_gap: px(6),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Start,
                    ..cell(NAME_WIDTH)
                },
                ChildOf(line),
            ))
            .id();
        let checkbox = crate::ui::checkbox(Node::default(), "", Font::Body);
        let mut checkbox = commands.spawn((checkbox, ChildOf(name)));
        checkbox.insert(Chosen(!page.viewing.hidden.contains(&side.id)));
        drawn::draws_the(&mut checkbox, Part::Side(side.id));
        let mark = Node {
            width: px(crate::ui::GEM),
            height: px(crate::ui::GEM),
            flex_shrink: 0.0,
            ..default()
        };
        commands.spawn((
            crate::ui::side_mark(gem, side.rgb, mark.clone()),
            ChildOf(name),
        ));
        let words = label(side.name.clone(), Font::Body, Ink::Body);
        commands.spawn((words, TextLayout::no_wrap(), ChildOf(name)));
        for column in page.columns {
            let node = Node {
                column_gap: px(6),
                align_items: AlignItems::Center,
                ..cell(COLUMN_WIDTH)
            };
            let held = commands.spawn((node, ChildOf(line))).id();
            if let Some(rgb) = side.gem(column) {
                commands.spawn((crate::ui::side_mark(gem, rgb, mark.clone()), ChildOf(held)));
            }
            let words = label(side.said(column), Font::Body, Ink::Body);
            commands.spawn((words, ChildOf(held)));
        }
    }
    let graphed = boxed(commands);
    let area = Node {
        width: px(GRAPH.x + GUTTER.x),
        height: px(GRAPH.y + GUTTER.y),
        ..default()
    };
    let area = commands.spawn((area, ChildOf(graphed))).id();
    let at = tgdata::widgets::Rect {
        left: GUTTER.x,
        top: 0.0,
        right: GUTTER.x + GRAPH.x,
        bottom: GRAPH.y,
    };
    let placed = |at: tgdata::widgets::Rect| Node {
        position_type: PositionType::Absolute,
        left: px(at.left),
        top: px(at.top),
        width: px(at.width()),
        height: px(at.height()),
        ..default()
    };
    for axis in page.chart.axes(at, [TICK; 2]) {
        commands.spawn((placed(axis), Surface::Accent, ChildOf(area)));
    }
    for (stroke, colour) in page.strokes(at) {
        commands.spawn((
            placed(stroke.at),
            stroke.turned(),
            BackgroundColor(colour),
            ChildOf(area),
        ));
    }
    let mark = |commands: &mut Commands, node: Node, said: String| {
        let words = label(said, Font::Small, Ink::Body);
        commands.spawn((node, ChildOf(area))).with_child(words);
    };
    for (x, said) in page.chart.across(at) {
        let node = Node {
            position_type: PositionType::Absolute,
            left: px(x - 25.0),
            top: px(GRAPH.y + TICK + 4.0),
            width: px(50),
            justify_content: JustifyContent::Center,
            ..default()
        };
        mark(commands, node, said);
    }
    for (y, said) in page.chart.up(at) {
        let node = Node {
            position_type: PositionType::Absolute,
            top: px(y - 10.0),
            height: px(20),
            width: px(GUTTER.x - TICK - 4.0),
            justify_content: JustifyContent::End,
            align_items: AlignItems::Center,
            ..default()
        };
        mark(commands, node, said);
    }
    let buttons = row(commands, root);
    let replay = page.replay.map(|words| (Part::Replay, words));
    for (which, words) in replay.into_iter().chain([(Part::Out, page.out)]) {
        let button = crate::ui::button(words, Font::Large);
        let mut button = commands.spawn((button, ChildOf(buttons)));
        drawn::draws_the(&mut button, which);
    }
}

impl Page<'_> {
    /// The lines of the sides that show theirs, over `at`, in their colours.
    fn strokes(&self, at: tgdata::widgets::Rect) -> Vec<(graph::Stroke, Color)> {
        (self.results.sides.iter().enumerate())
            .filter(|(_, s)| !self.viewing.hidden.contains(&s.id))
            .flat_map(|(i, s)| {
                let colour = Color::srgb_from_array(s.rgb);
                (self.chart.line(i, at).into_iter()).map(move |stroke| (stroke, colour))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_written_whole_as_its_statistic_says() {
        // `scoring#score-values`
        assert_eq!(written(12.9, ShownAs::Whole), "12");
        assert_eq!(written(-0.5, ShownAs::Whole), "-1");
        assert_eq!(written(12.5, ShownAs::Rounded), "13");
        assert_eq!(written(-0.4, ShownAs::Rounded), "0");
    }

    #[test]
    fn the_way_out_follows_what_was_played_and_where_it_was_opened() {
        // `scoring#score-way-out`, `scoring#score-from-lobby`
        let out = |kind, staged| way_out(kind, false, staged);
        assert_eq!(out(Kind::Mission, false), Screen::Debriefing);
        assert_eq!(out(Kind::Single, false), Screen::Lobby);
        assert_eq!(out(Kind::Multiplayer, true), Screen::Lobby);
        assert_eq!(out(Kind::Multiplayer, false), Screen::Lan);
        assert_eq!(way_out(Kind::Mission, true, false), Screen::Lobby);
    }

    #[test]
    fn its_controls_say_what_is_looked_at_and_change_it() {
        use crate::components::{activate, list};

        let column = |ids: &str| ScoreColumn {
            ids: ids.into(),
            name: ids.to_uppercase(),
            shown: ShownAs::Whole,
        };
        let tab = |name: &str, columns: &[&str]| ScoreTab {
            name: name.into(),
            columns: columns.iter().map(|ids| column(ids)).collect(),
        };
        let results = Results {
            tabs: vec![tab("Units", &["kills", "losses"]), tab("Money", &["oil"])],
            sides: vec![Side {
                id: 7,
                name: "Us".into(),
                rgb: [0.0; 3],
                odd: true,
                recorded: Vec::new(),
                favorites: Vec::new(),
                none: "None".into(),
            }],
            kind: Kind::Single,
        };
        let mut app = App::new();
        app.init_resource::<Viewing>().add_systems(Update, stand);
        let world = app.world_mut();
        let (viewing, words) = (Viewing::default(), ["Replay", "Exit"].map(String::from));
        offer(&mut world.commands(), &results, &viewing, true, words);
        world.flush();
        // Each that's there, with a mark before those chosen.
        let there = |app: &mut App| {
            app.update();
            let marked = |c: crate::components::Listed| match c.chosen {
                true => format!("*{}", c.words),
                false => c.words,
            };
            let listed = list(app.world_mut()).into_iter();
            listed.map(marked).collect::<Vec<_>>()
        };
        assert_eq!(
            there(&mut app),
            [
                "*Units", "Money", "*KILLS", "LOSSES", "*Us", "Replay", "Exit"
            ]
        );
        activate(app.world_mut(), "score.column.losses").unwrap();
        activate(app.world_mut(), "score.side.7").unwrap();
        assert_eq!(
            there(&mut app),
            [
                "*Units", "Money", "KILLS", "*LOSSES", "Us", "Replay", "Exit"
            ]
        );
        activate(app.world_mut(), "score.tab.money").unwrap();
        assert_eq!(
            there(&mut app),
            ["Units", "*Money", "*OIL", "Us", "Replay", "Exit"]
        );
    }

    #[test]
    fn a_match_with_others_isnt_replayed_and_a_mission_leads_back() {
        let offered = |kind| {
            let results = Results {
                tabs: Vec::new(),
                sides: Vec::new(),
                kind,
            };
            let mut world = World::new();
            let (viewing, words) = (Viewing::default(), ["Replay", "Exit"].map(String::from));
            offer(&mut world.commands(), &results, &viewing, true, words);
            world.flush();
            let listed = crate::components::list(&mut world).into_iter();
            listed.map(|c| c.id).collect::<Vec<_>>()
        };
        assert_eq!(offered(Kind::Multiplayer), ["score.exit"]);
        assert_eq!(offered(Kind::Mission), ["score.replay", "score.back"]);
    }

    #[test]
    fn a_favourite_is_named_with_a_sides_gem_before_it_or_there_is_none() {
        // `scoring#favourite-shown`
        let column = |ids: &str| ScoreColumn {
            ids: ids.into(),
            name: ids.into(),
            shown: ShownAs::Name,
        };
        let named = |name: &str, gem| Named {
            name: name.into(),
            gem,
        };
        let red = [1.0, 0.0, 0.0];
        let side = Side {
            id: 1,
            name: "Us".into(),
            rgb: [0.0; 3],
            odd: true,
            recorded: Vec::new(),
            favorites: vec![
                ("unit".into(), named("Tank", None)),
                ("enemy".into(), named("Them", Some(red))),
            ],
            none: "None".into(),
        };
        let shown = |ids: &str| (side.said(&column(ids)), side.gem(&column(ids)));
        assert_eq!(shown("unit"), ("Tank".to_string(), None));
        assert_eq!(shown("enemy"), ("Them".to_string(), Some(red)));
        assert_eq!(shown("building"), ("None".to_string(), None));
    }

    #[test]
    fn rows_are_every_side_by_its_place_on_the_map_as_made() {
        // `scoring#score-rows`
        let world = crate::orders::testing::fresh();
        let ids: Vec<u32> = (tgmap::sides(&world.sides.players).map(|p| p.id)).collect();
        let first = ids[0];
        let rows = |places: &[u32]| {
            let named = |p: &tgmap::Player| p.name.clone();
            sides(&world, places, named, Id::to_string, "None")
        };
        let odd = |places: &[u32]| rows(places)[0].odd;
        assert_eq!(rows(&ids).len(), ids.len());
        assert!(odd(&ids));
        // After a place nobody took.
        assert!(!odd(&[first + 1000, first]));
    }
}
