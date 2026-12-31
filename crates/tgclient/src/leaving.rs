//! Leaving a match for its score, or a campaign mission for its
//! debriefing, and putting the match away behind it so the menus, and
//! another match, can follow. `docs/spec/outcome.toml` and
//! `docs/spec/objectives.toml` say what the debriefing shows.

use std::collections::HashSet;

use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use tgsim::{Objective, Outcome, Standing};

use crate::campaigns::{Campaigns, Playing, Progress};
use crate::components::{Control, ControlOf, Described};
use crate::drawn::{self, Drawn};
use crate::hud::Hud;
use crate::hud::original::Drawing;
use crate::orders::Orders;
use crate::score::Kind;
use crate::ui::{Font, Ink, Surface, label, panel};
use crate::{Loaded, Local, Screen, Sim, confirm};

mod original;

pub struct LeavingPlugin;

impl Plugin for LeavingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnExit(Screen::Match), put_away)
            .add_systems(Update, note_people.run_if(resource_added::<Sim>))
            .add_systems(
                OnEnter(Screen::Debriefing),
                (
                    describe,
                    draw_original.run_if(resource_equals(Hud::Original)),
                    draw_modern.run_if(resource_equals(Hud::Modern)),
                )
                    .chain(),
            );
        // A match can also be left, or fail to load, before it's begun.
        for entered in [
            Screen::MainMenu,
            Screen::Lobby,
            Screen::Lan,
            Screen::Campaign,
        ] {
            let left = OnTransition {
                exited: Screen::Loading,
                entered,
            };
            app.add_systems(left, put_away);
        }
    }
}

/// What's being played, as the menus launched it.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct Mission {
    /// What the loading screen called it.
    pub(crate) title: String,
}

/// How the match came out for the player's side, as it stood when they
/// left, for the debriefing.
#[derive(Resource, Clone, Debug)]
pub(crate) struct Debrief {
    /// Lost, or still playing when left, is a defeat.
    pub(crate) won: bool,
    pub(crate) objectives: Vec<Objective>,
    /// The boxes a completed objective and any other are drawn behind.
    icons: [Option<String>; 2],
    /// The campaign mission it was, if one: only those have a debriefing.
    campaign: Option<Debriefed>,
}

#[cfg(test)]
impl Debrief {
    /// One of a match `won` or not, with nothing more to say.
    pub(crate) fn came_out(won: bool) -> Debrief {
        Debrief {
            won,
            objectives: Vec::new(),
            icons: [None, None],
            campaign: None,
        }
    }
}

/// What the debriefing of a campaign mission adds.
#[derive(Clone, Debug)]
struct Debriefed {
    playing: Playing,
    /// The campaign's name, which heads it (campaigns#debriefing-title).
    name: String,
    /// What the campaign says of it, won or not.
    said: String,
    /// Whether there's a mission after it to go on to: there is once it's
    /// complete, unless it's the campaign's last.
    next: bool,
}

/// The entities that were there before the match began loading, which
/// putting it away leaves.
#[derive(Resource)]
pub(crate) struct Kept(HashSet<Entity>);

/// What's drawn or laid out, the entities a match can leave behind. Not
/// the app's own, such as its observers and systems.
type Shown = Or<(With<Transform>, With<Node>)>;

/// Notes what's there as a match begins loading. Many of the things a
/// match spawns aren't tied to its screen, so this is how they're found
/// once it's left.
pub(crate) fn note_kept(world: &mut World) {
    let mut shown = world.query_filtered::<Entity, Shown>();
    let kept = shown.iter(world).collect();
    world.insert_resource(Kept(kept));
}

/// The campaign mission being played, if one, and the campaigns' state.
type InCampaign<'w> = (
    Option<Res<'w, Playing>>,
    Option<Res<'w, Campaigns>>,
    Option<ResMut<'w, Progress>>,
);

/// Leaves the match, as [`leave_match`] does.
pub(crate) fn end_mission(_: On<Activate>, mut commands: Commands) {
    commands.run_system_cached(leave_match);
}

/// Leaves the match for its score, or a campaign mission for its
/// debriefing, or for the menus if it hasn't begun. A campaign mission
/// won is complete from here, as is a cutscene however it's left, which
/// goes on to what follows it instead. A match hosted here for others
/// that's over ends for everyone.
#[allow(clippy::too_many_arguments)]
pub(crate) fn leave_match(
    mut commands: Commands,
    sim: Option<ResMut<Sim>>,
    local: Res<Local>,
    loaded: Option<Res<Loaded>>,
    rows: crate::score::Rows,
    opposed: Option<Res<PeopleOpposed>>,
    mut campaign: InCampaign<'_>,
    mut orders: Option<ResMut<Orders>>,
    mut next: ResMut<NextState<Screen>>,
) {
    // Left already this frame: what's played may be the next mission by now.
    if !matches!(*next, NextState::Unchanged) {
        return;
    }
    if let (Some(playing), Some(campaigns), Some(progress)) = &mut campaign
        && playing.scene
        && sim.is_some()
    {
        if let Some(c) = campaigns.list.get(playing.campaign) {
            progress.completed(&c.id, playing.mission);
        }
        let Playing {
            campaign,
            mission,
            replay,
            ..
        } = **playing;
        commands.queue(move |world: &mut World| {
            crate::campaigns::follow_scene(world, campaign, mission, replay)
        });
        return;
    }
    let (Some(mut sim), Some(loaded)) = (sim, loaded) else {
        next.set(Screen::MainMenu);
        return;
    };
    let multiplayer = orders.as_ref().is_some_and(|o| o.multiplayer());
    let side = local.0;
    let opposed = opposed.is_some_and(|o| o.0);
    // Leaving one that isn't over, as an observer or with people still
    // against it, leaves it to the rest.
    if let Some(orders) = orders.as_deref_mut()
        && (sim.0.over || aborts(&sim.0, side, orders, opposed))
    {
        crate::returning::close(&mut commands, orders, false);
    }
    let won = side.is_some_and(|s| sim.0.outcome(s) == Outcome::Won);
    let held = side.and_then(|s| sim.0.objectives.get(&s));
    let looks = loaded.game.objective_looks();
    let debriefed = match campaign {
        (Some(playing), Some(campaigns), Some(mut progress)) => {
            debrief(&playing, &campaigns, &mut progress, won)
        }
        _ => None,
    };
    let (kind, screen) = match (&debriefed, multiplayer) {
        (Some(_), _) => (Kind::Mission, Screen::Debriefing),
        (None, true) => (Kind::Multiplayer, Screen::Score),
        (None, false) => (Kind::Single, Screen::Score),
    };
    commands.insert_resource(Debrief {
        won,
        objectives: held.map(|h| h.0.clone()).unwrap_or_default(),
        icons: [looks.completed.icon, looks.failed.icon],
        campaign: debriefed,
    });
    crate::score::keep(&mut commands, &mut sim, &loaded.game, &rows, kind);
    next.set(screen);
}

/// Whether the people in the match started it on opposing sides, noted
/// as it begins ([game-menu#leave-words]).
///
/// [game-menu#leave-words]: ../../../docs/spec/game-menu.toml
#[derive(Resource, Clone, Copy, Default)]
pub(crate) struct PeopleOpposed(pub(crate) bool);

/// Notes whether the people in the match the game has just been given
/// start it opposed.
pub(crate) fn note_people(mut commands: Commands, sim: Res<Sim>) {
    let opposed = any_opposed(&sim.0, &people(&sim.0));
    commands.insert_resource(PeopleOpposed(opposed));
}

/// The sides people play that are still in the match: held, and neither
/// lost nor won.
pub(crate) fn people(world: &tgsim::World) -> Vec<u32> {
    let still = |&p: &u32| world.held(p) && world.outcome(p) == Outcome::Playing;
    world.sides.names.keys().copied().filter(still).collect()
}

/// Whether the people playing `a` and `b` oppose each other: they're on
/// different teams, or either is on none.
fn oppose(world: &tgsim::World, a: u32, b: u32) -> bool {
    let team = |p: u32| world.sides.player(p).and_then(|p| p.team);
    match (team(a), team(b)) {
        (Some(a), Some(b)) => a != b,
        _ => true,
    }
}

/// Whether any two of `sides` oppose each other.
fn any_opposed(world: &tgsim::World, sides: &[u32]) -> bool {
    let mut pairs =
        (sides.iter().enumerate()).flat_map(|(i, &a)| sides[i + 1..].iter().map(move |&b| (a, b)));
    pairs.any(|(a, b)| oppose(world, a, b))
}

/// Whether leaving the match, not yet over, aborts it for everyone
/// ([game-menu#leave-words]): it's hosted here, and either no other
/// person with a side still in it is in the game, or the people started
/// out `opposed` and those still in it no longer oppose each other.
/// `side` is the side played here, if any.
///
/// [game-menu#leave-words]: ../../../docs/spec/game-menu.toml
pub(crate) fn aborts(
    world: &tgsim::World,
    side: Option<u32>,
    orders: &Orders,
    opposed: bool,
) -> bool {
    let hosting = orders.hosts() && !orders.backup();
    if world.over || !hosting {
        return false;
    }
    let people = people(world);
    let others = people.iter().filter(|&&p| Some(p) != side).count();
    others == 0 || opposed && !any_opposed(world, &people)
}

/// What the debriefing of a campaign mission says, marking it complete
/// if it was `won`.
fn debrief(
    playing: &Playing,
    campaigns: &Campaigns,
    progress: &mut Progress,
    won: bool,
) -> Option<Debriefed> {
    let c = campaigns.list.get(playing.campaign)?;
    let m = c.missions.get(playing.mission)?;
    if won {
        progress.completed(&c.id, playing.mission);
    }
    let complete = progress.state(&c.id, playing.mission) == crate::campaigns::COMPLETE;
    Some(Debriefed {
        name: c.name.clone(),
        said: if won { &m.success } else { &m.failure }.clone(),
        next: complete && playing.mission + 1 < c.missions.len(),
        playing: playing.clone(),
    })
}

/// Asks whether to end the mission, and leaves for the debriefing if so.
pub(crate) fn ask_end(_: On<Activate>, mut commands: Commands, words: Res<confirm::Words>) {
    let question = words.sure.clone();
    confirm::confirm(&mut commands, &words, Screen::Match, question, end_mission);
}

/// Takes down everything the match spawned and the state it was played
/// from, leaving its host if there's one here, and lets the clock run
/// again for the menus.
fn put_away(world: &mut World) {
    let kept = world
        .remove_resource::<Kept>()
        .map(|k| k.0)
        .unwrap_or_default();
    let mut shown = world.query_filtered::<Entity, (Shown, Without<ChildOf>)>();
    let spawned: Vec<Entity> = shown.iter(world).filter(|e| !kept.contains(e)).collect();
    for entity in spawned {
        world.despawn(entity);
    }
    // Dropping the orders leaves the match.
    world.remove_resource::<crate::Orders>();
    world.remove_resource::<Sim>();
    world.remove_resource::<Loaded>();
    world.remove_resource::<crate::Drawn>();
    world.remove_resource::<crate::views::Viewed>();
    world.remove_resource::<crate::Leaders>();
    world.remove_resource::<crate::lobby::Lineup>();
    world.remove_resource::<crate::lobby::Computers>();
    world.remove_resource::<crate::Raising>();
    world.remove_resource::<crate::effects::Effects>();
    world.remove_resource::<crate::sunlight::Sunlight>();
    world.remove_resource::<crate::fog::Fog>();
    world.remove_resource::<Mission>();
    world.remove_resource::<crate::loading::Places>();
    // Its thread is left to finish on its own.
    world.remove_resource::<crate::loading::Preparing>();
    world.insert_resource(Local(None));
    let mut time = world.resource_mut::<Time<Virtual>>();
    time.unpause();
    time.set_relative_speed(1.0);
}

/// The objectives the debriefing lists: not those taken away, which the
/// side no longer holds, nor the line a side with none is shown.
fn listed(objectives: &[Objective], primary: bool) -> impl Iterator<Item = &Objective> {
    objectives.iter().filter(move |o| o.primary == primary)
}

/// What the debriefing's controls are on.
#[derive(Component)]
struct DebriefingControls;

/// Which of the debriefing's controls one is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// There only when there's a mission to go on to.
    Next,
    Replay,
    Score,
    Exit,
}

/// Describes the debriefing's controls, for either interface to draw.
fn describe(mut commands: Commands, debrief: Res<Debrief>, data: Res<crate::Data>) {
    let Some(debriefed) = &debrief.campaign else {
        return;
    };
    offer(&mut commands, debriefed, &data.0.strings());
}

fn offer(commands: &mut Commands, debriefed: &Debriefed, strings: &tgdata::Strings) {
    let said = crate::ui::said(strings);
    let up = (DebriefingControls, DespawnOnExit(Screen::Debriefing));
    let root = commands.spawn(up).id();
    let control = |part, id: &str, words: String| (Control::new(id, words), part, ControlOf(root));
    let Playing {
        campaign, mission, ..
    } = debriefed.playing;
    if debriefed.next {
        let words = said("debriefing_Client_View_text_4", "Next Mission");
        (commands.spawn(control(Part::Next, "debriefing.next", words))).observe(play(
            campaign,
            mission + 1,
            false,
        ));
    }
    let words = said("debriefing_Client_View_text_3", "Replay Mission");
    (commands.spawn(control(Part::Replay, "debriefing.replay", words)))
        .observe(play(campaign, mission, true));
    let words = said("debriefing_Client_View_text_2", "Score");
    (commands.spawn(control(Part::Score, "debriefing.score", words)))
        .observe(crate::menu::go(Screen::Score));
    let words = said("debriefing_Client_View_text_5", "Exit");
    (commands.spawn(control(Part::Exit, "debriefing.exit", words)))
        .observe(crate::menu::go(Screen::Campaign));
}

/// Plays a mission of a campaign, as a `replay` if it's the one just left.
fn play(campaign: usize, mission: usize, replay: bool) -> impl Fn(On<Activate>, Commands) {
    move |_, mut commands| {
        commands.queue(move |world: &mut World| {
            crate::campaigns::play(world, campaign, mission, replay)
        });
    }
}

/// Draws the debriefing as the original interface does.
fn draw_original(
    mut commands: Commands,
    controls: Single<Entity, With<DebriefingControls>>,
    debrief: Res<Debrief>,
    mut drawing: Drawing,
) {
    if let Some(debriefed) = &debrief.campaign {
        commands.entity(*controls).insert(Drawn);
        drawing.draw(|kit| original::spawn(&mut commands, &debrief, debriefed, kit));
    }
}

/// Draws the debriefing in this project's own interface.
#[allow(clippy::too_many_arguments)]
fn draw_modern(
    mut commands: Commands,
    controls: Single<Entity, With<DebriefingControls>>,
    described: Described,
    debrief: Res<Debrief>,
    data: Res<crate::Data>,
    outcome: Res<crate::outcome::Words>,
    mut images: ResMut<Assets<Image>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    let game = &data.0;
    let Some(debriefed) = &debrief.campaign else {
        return;
    };
    let controls = *controls;
    commands.entity(controls).insert(Drawn);
    let strings = game.strings();
    let said = crate::ui::said(&strings);
    let [completed, failed] = debrief.icons.clone().map(|path| {
        let image = path.and_then(|p| crate::ui::read_image(game, &p, formats.0));
        image.map(|i| images.add(i)).unwrap_or_default()
    });
    commands.spawn((Camera2d, DespawnOnExit(Screen::Debriefing)));
    let root = commands
        .spawn((
            DespawnOnExit(Screen::Debriefing),
            Node {
                width: percent(100),
                height: percent(100),
                padding: UiRect::all(px(16)),
                column_gap: px(16),
                ..default()
            },
        ))
        .id();
    let left = commands
        .spawn((
            ChildOf(root),
            Node {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    let block = |commands: &mut Commands, heading: String| {
        commands.spawn((label(heading, Font::Heading, Ink::Body), ChildOf(left)));
        commands
            .spawn((
                ChildOf(left),
                panel(
                    Surface::Panel,
                    Node {
                        flex_direction: FlexDirection::Column,
                        padding: UiRect::all(px(12)),
                        row_gap: px(4),
                        ..default()
                    },
                ),
            ))
            .id()
    };
    let name = block(&mut commands, said("debriefing_Label_text", "Mission Name"));
    commands.spawn((
        label(debriefed.name.clone(), Font::Body, Ink::Body),
        ChildOf(name),
    ));
    let status = block(
        &mut commands,
        said(
            "debriefing_MissionStatusViewport_ItemPanel_MissionStatusLabel_Label_text",
            "Mission Status",
        ),
    );
    let result = if debrief.won {
        &outcome.won
    } else {
        &outcome.lost
    };
    commands.spawn((
        label(result.clone(), Font::Body, Ink::Body),
        ChildOf(status),
    ));
    if !debriefed.said.is_empty() {
        commands.spawn((
            label(debriefed.said.clone(), Font::Body, Ink::Body),
            ChildOf(status),
        ));
    }
    let headings = [
        (said("debriefing_Label_text_2", "Primary Objectives"), true),
        (
            said("debriefing_Label_text_3", "Secondary Objectives"),
            false,
        ),
    ];
    for (heading, primary) in headings {
        let list = block(&mut commands, heading);
        for objective in listed(&debrief.objectives, primary) {
            // One still active at the end counts as failed.
            let done = objective.standing == Standing::Completed;
            let icon = if done { &completed } else { &failed };
            commands.spawn((
                ChildOf(list),
                Node {
                    column_gap: px(4),
                    align_items: AlignItems::Center,
                    ..default()
                },
                children![
                    (
                        ImageNode::new(icon.clone()),
                        Node {
                            width: px(20),
                            height: px(20),
                            flex_shrink: 0.0,
                            ..default()
                        },
                    ),
                    label(objective.text.clone(), Font::Body, Ink::Body),
                ],
            ));
        }
    }
    let right = commands
        .spawn((
            ChildOf(root),
            Node {
                width: px(320),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::End,
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    for part in described.controls(controls) {
        let button = crate::ui::button(part.control.words.clone(), Font::Large);
        let mut button = commands.spawn((button, ChildOf(right)));
        drawn::draws(&mut button, part.entity);
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;

    fn objective(text: &str, primary: bool, standing: Standing) -> Objective {
        Objective {
            name: text.into(),
            text: text.into(),
            primary,
            standing,
        }
    }

    #[test]
    fn the_debriefing_splits_objectives_into_primary_and_secondary() {
        let all = [
            objective("Take the bridge", true, Standing::Completed),
            objective("Save the tanks", false, Standing::Active),
            objective("Hold the town", true, Standing::Failed),
        ];
        let texts =
            |primary| -> Vec<_> { listed(&all, primary).map(|o| o.text.as_str()).collect() };
        assert_eq!(texts(true), ["Take the bridge", "Hold the town"]);
        assert_eq!(texts(false), ["Save the tanks"]);
    }

    #[test]
    fn the_next_mission_is_offered_only_when_there_is_one_to_go_on_to() {
        let offered = |next| {
            let debriefed = Debriefed {
                playing: Playing {
                    campaign: 0,
                    mission: 1,
                    replay: false,
                    scene: false,
                },
                name: String::new(),
                said: String::new(),
                next,
            };
            let mut world = World::new();
            let strings = tgdata::Strings::default();
            offer(&mut world.commands(), &debriefed, &strings);
            world.flush();
            let listed = crate::components::list(&mut world).into_iter();
            listed.map(|c| c.id).collect::<Vec<_>>()
        };
        let rest = ["debriefing.replay", "debriefing.score", "debriefing.exit"];
        assert_eq!(offered(false), rest);
        assert_eq!(offered(true)[0], "debriefing.next");
        assert_eq!(offered(true)[1..], rest);
    }

    #[derive(Component)]
    struct FromMatch;

    #[test]
    fn leaving_before_the_match_has_begun_goes_to_the_menus() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(Screen::Loading)
            .insert_resource(Local(None))
            .add_plugins(LeavingPlugin);
        app.world_mut().run_system_cached(note_kept).unwrap();
        let world = app.world_mut();
        let screen = world.spawn(Node::default()).id();
        world.insert_resource(Mission::default());
        let entity = world.spawn_empty().observe(end_mission).id();
        world.trigger(Activate { entity });
        app.update();
        let world = app.world();
        assert_eq!(*world.resource::<State<Screen>>().get(), Screen::MainMenu);
        assert!(world.get_entity(screen).is_err());
        assert!(!world.contains_resource::<Mission>());
        assert!(!world.contains_resource::<Kept>());
    }

    #[test]
    fn a_cutscene_is_complete_however_it_s_left_and_has_no_debriefing() {
        let mission = tgdata::Mission {
            name: String::new(),
            kind: tgdata::MissionKind::Cutscene("Maps/one.rmp".into()),
            loading_pictures: None,
            success: String::new(),
            failure: String::new(),
            last: false,
        };
        let id = tgdata::Id::from("kow");
        let mut progress = Progress::beside(None, None, Vec::new(), &id);
        progress.need(&id, 3);
        let campaign = tgdata::Campaign {
            id: id.clone(),
            name: String::new(),
            depends_on: None,
            complete_picture: None,
            incomplete_picture: None,
            complete_colour: [0.0; 3],
            incomplete_colour: [1.0; 3],
            missions: vec![mission; 3],
        };
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(Screen::Match)
            .insert_resource(Local(Some(1)))
            .insert_resource(Sim(crate::orders::testing::fresh()))
            .insert_resource(Campaigns {
                list: vec![campaign],
                difficulties: Vec::new(),
                default: id.clone(),
                cutscene_colour: [0.0; 3],
                folder: None,
            })
            .insert_resource(progress)
            .insert_resource(Playing {
                campaign: 0,
                mission: 0,
                replay: true,
                scene: true,
            });
        // Skipped as it's decided, it's left twice in a frame.
        let world = app.world_mut();
        world.run_system_cached(leave_match).unwrap();
        world.resource_mut::<Playing>().mission = 1;
        world.run_system_cached(leave_match).unwrap();
        app.update();
        let world = app.world();
        assert_eq!(*world.resource::<State<Screen>>().get(), Screen::Campaign);
        assert!(!world.contains_resource::<Debrief>());
        let progress = world.resource::<Progress>();
        assert_eq!(progress.state(&id, 0), crate::campaigns::COMPLETE);
        assert_ne!(progress.state(&id, 1), crate::campaigns::COMPLETE);
    }

    #[test]
    fn putting_a_match_away_takes_what_it_spawned_and_leaves_the_rest() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(Screen::Match)
            .add_systems(OnExit(Screen::Match), put_away);
        let before = app.world_mut().spawn(Transform::default()).id();
        app.world_mut().run_system_cached(note_kept).unwrap();
        let world = app.world_mut();
        let spawned = world.spawn((FromMatch, Transform::default())).id();
        let child = world.spawn((Node::default(), ChildOf(spawned))).id();
        world.insert_resource(Sim(crate::orders::testing::fresh()));
        world.insert_resource(Local(Some(1)));
        world.insert_resource(Mission::default());
        world.resource_mut::<Time<Virtual>>().pause();
        app.update();
        let world = app.world_mut();
        world
            .resource_mut::<NextState<Screen>>()
            .set(Screen::MainMenu);
        app.update();
        let world = app.world();
        assert!(world.get_entity(before).is_ok());
        assert!(world.get_entity(spawned).is_err());
        assert!(world.get_entity(child).is_err());
        assert!(!world.contains_resource::<Sim>());
        assert!(!world.contains_resource::<Mission>());
        assert_eq!(world.resource::<Local>().0, None);
        assert!(!world.resource::<Time<Virtual>>().is_paused());
    }
}
