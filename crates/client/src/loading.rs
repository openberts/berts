//! Loading a match: reading its map and setting up the sim while the
//! loading screen shows how far it's got, joining a host elsewhere, and
//! waiting for everyone to be ready.

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::prelude::*;
use data::GameData;
use host::protocol::Welcome;
use map::Recruits;
use sim::World;

use crate::components::{Control, ControlOf};
use crate::drawn::{self, Drawn};
use crate::hud::Hud;
use crate::hud::original::{Drawing, laid};
use crate::orders::Orders;
use crate::{
    Data, Leaders, Loaded, Local, Nickname, Raising, Screen, Side, Sim, control_groups, effects,
    lan, lobby, orders, sunlight, ui,
};

mod original;

/// The map to play, which [`load`] sets up off the main thread.
#[derive(Resource)]
pub(crate) struct Pending {
    pub(crate) setup: host::Setup,
    /// What the loading screen calls it.
    pub(crate) title: String,
    /// What the loading screen says of it.
    pub(crate) description: String,
    /// The pictures side by side behind the loading screen, by archive path.
    pub(crate) pictures: Option<[String; 2]>,
    /// The player the person plays, or none to watch, when launched from
    /// the lobby.
    pub(crate) person: Option<u32>,
    /// Whether it was launched from the lobby, which failing to load it goes
    /// back to and which waits for the person to continue once it's loaded,
    /// rather than given on the command line, which it exits or starts.
    pub(crate) from_menu: bool,
    /// Whether it's a campaign mission, played from the campaign screen.
    pub(crate) mission: bool,
    /// The screen a failed load goes back to; none to exit.
    pub(crate) back: Option<Screen>,
    /// The link to its host, what the host let the game in with, and
    /// where the host is, where the match is between machines.
    pub(crate) joined: Option<(orders::Line, Welcome, HostedAt)>,
}

/// What the match just played was launched with, to play it again
/// ([scoring#score-replay]).
///
/// [scoring#score-replay]: ../../../docs/spec/scoring.toml
#[derive(Resource)]
pub(crate) struct Again {
    setup: host::Setup,
    title: String,
    description: String,
    pictures: Option<[String; 2]>,
    person: Option<u32>,
    from_menu: bool,
    mission: bool,
}

impl Again {
    fn of(pending: &Pending) -> Again {
        Again {
            setup: pending.setup.clone(),
            title: pending.title.clone(),
            description: pending.description.clone(),
            pictures: pending.pictures.clone(),
            person: pending.person,
            from_menu: pending.from_menu,
            mission: pending.mission,
        }
    }

    /// What loads it once more, a failed load going `back`.
    pub(crate) fn pending(self, back: Screen) -> Pending {
        Pending {
            setup: self.setup,
            title: self.title,
            description: self.description,
            pictures: self.pictures,
            person: self.person,
            from_menu: self.from_menu,
            mission: self.mission,
            back: Some(back),
            joined: None,
        }
    }
}

/// The map's sides as made, by player id in its order, those nobody took
/// included.
#[derive(Resource)]
pub(crate) struct Places(pub(crate) Vec<u32>);

/// Where the host of a match between machines is.
pub(crate) enum HostedAt {
    /// Elsewhere, at this address.
    Elsewhere(String),
    /// Here, in the game, to be given its copy of the match once it's set
    /// up.
    Here(Box<host::Host<orders::Line>>),
}

/// The loading screen, which stays over the match while it's set up.
#[derive(Component)]
pub(crate) struct LoadingScreen;

/// Where the loading screen puts its left (0) or right (1) picture.
#[derive(Component)]
struct PicturePlace(usize);

/// The space beside the loading screen's pictures, left (0) or right (1),
/// on a window wider than they are, which takes a dark shade of the
/// picture it's beside.
#[derive(Component)]
struct PictureFill(usize);

/// The height of the layout the loading screen's laid out in, and of the
/// bars above and below its pictures.
const SCREEN_HEIGHT: f32 = 768.0;
const BAR: f32 = 128.0;

/// What the loading screen says it's doing.
#[derive(Component)]
pub(crate) struct LoadingStatus;

/// How far loading a match has got, which the loading screen says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Stage {
    Data,
    Objects,
    Resources,
    Finished,
    /// Set up, and waiting on the match's host to begin it.
    Waiting,
}

/// What the loading screen says for each [`Stage`], in the game's words.
#[derive(Resource)]
pub(crate) struct StageWords(pub(crate) [String; 5]);

impl StageWords {
    pub(crate) fn of(strings: &data::Strings) -> Self {
        let said = ui::said(strings);
        StageWords([
            said("app_status_loading_data", "Loading Data"),
            said("app_status_loading_objects", "Loading Objects"),
            said("app_status_loading_resources", "Loading Resources"),
            said("app_status_finished", "Finished Loading"),
            said(
                "app_status_waiting_on_other_players",
                "Waiting on Other Players",
            ),
        ])
    }

    fn of_stage(&self, stage: Stage) -> &str {
        &self.0[stage as usize]
    }
}

/// A match set up behind the loading screen; whether it waits there for the
/// person to continue.
#[derive(Resource)]
pub(crate) struct Readying {
    wait: bool,
}

/// A loading screen left up over a match that's started, until its first
/// tick has been played. Its map's triggers first run then, and may change
/// how it looks from the start (its sun, say), so nothing before that is
/// shown. A host elsewhere may hold that tick until every copy is set up.
/// It also waits for the pipelines models are drawn with to compile, which
/// can hold up a frame.
#[derive(Component)]
pub(crate) struct AwaitingPlay;

/// Takes down a loading screen that's [`AwaitingPlay`] once the match's
/// first tick has been played and nothing is left warming, or its host has
/// gone.
pub(crate) fn stop_awaiting(
    mut commands: Commands,
    sim: Res<Sim>,
    orders: Res<Orders>,
    awaiting: Query<Entity, With<AwaitingPlay>>,
    warming: Query<(), With<render::warm::Warming>>,
) {
    if (sim.0.steps > 0 && warming.is_empty()) || orders.gone() {
        awaiting.iter().for_each(|e| commands.entity(e).despawn());
    }
}

/// The loading screen's Continue, and the button an interface draws for it,
/// hidden but while the screen waits on it.
#[derive(Component)]
pub(crate) struct Continue;

/// A match being set up off the main thread, which would otherwise stop the
/// window responding. A thread of its own rather than a task pool's, which
/// would hold up quitting mid-load until it finished.
#[derive(Resource)]
pub(crate) struct Preparing {
    thread: std::thread::JoinHandle<Result<Prepared, String>>,
    /// Where the thread has got to.
    stage: Arc<Mutex<Stage>>,
    /// The pictures for the loading screen, once the thread knows them.
    pictures: Arc<Mutex<Option<[String; 2]>>>,
    /// What the loading screen last said.
    shown: Stage,
    from_menu: bool,
    back: Option<Screen>,
}

/// What [`prepare`] tells the loading screen as it goes.
pub(crate) struct Progress {
    stage: Arc<Mutex<Stage>>,
    pictures: Arc<Mutex<Option<[String; 2]>>>,
}

/// What [`prepare`] sets a match up with.
pub(crate) struct Prepared {
    loaded: Loaded,
    places: Vec<u32>,
    /// Those of a match hosted here; a match hosted elsewhere has had its
    /// own since it began loading.
    orders: Option<Orders>,
    sim: World,
    raising: Recruits,
    person: Option<u32>,
    leaders: Leaders,
    computers: lobby::Computers,
    /// What the computer players a host here runs play by.
    profiles: host::Profiles,
    effects: effects::Effects,
}

/// How long the host of a match is waited on to say whether the game is
/// let in.
const ANSWERED: Duration = Duration::from_secs(10);

/// Asks the host at `at` to let the game in to its match to give the
/// orders of `players`, for a person going by `name` on a machine with
/// `install`: the link to it, and what it let the game in with.
pub(crate) fn join(
    at: SocketAddr,
    players: Vec<u32>,
    name: String,
    install: data::Install,
) -> Result<(orders::Line, Welcome, HostedAt, crate::handover::Reachable), String> {
    // From where it listens for the others, should the host go.
    let reachable = crate::handover::Reachable::listen()?;
    let mut link = reachable.dial_host(at).wait(ANSWERED)?;
    let welcome = host::enter(&mut link, players, name, install, ANSWERED)
        .map_err(|e| format!("{at}: not let in: {e:?}"))?;
    let at = HostedAt::Elsewhere(at.to_string());
    Ok((Box::new(link), welcome, at, reachable))
}

/// Loads a map and sets up the sim and recruits for a match on it, given
/// the players the game was let in to give the orders of and the name it
/// was let in by, where it's `joined` a match hosted elsewhere.
pub(crate) fn prepare(
    game: Arc<GameData>,
    pending: Pending,
    joined: Option<(Vec<u32>, String)>,
    side: Side,
    enemies: Option<data::Id>,
    name: String,
    progress: &Progress,
) -> Result<Prepared, String> {
    let reached = |s| *progress.stage.lock().unwrap_or_else(|e| e.into_inner()) = s;
    let Pending {
        mut setup,
        mut person,
        from_menu,
        mission,
        pictures,
        ..
    } = pending;
    let elsewhere = joined.is_some();
    // A map played straight from the command line, with no lobby to say
    // who plays which side.
    if !from_menu && !elsewhere {
        let brief = match (&setup.random, &setup.saved) {
            (_, Some(path)) => map::Brief::load_saved(&game, path),
            (Some(random), None) => map::Brief::random(&game, &random.setup),
            (None, None) => map::Brief::load(&game, &setup.map),
        };
        match brief {
            Ok(mut brief) => {
                if let Some(random) = &setup.random {
                    setup.open = few_sides(&game, random, &mut brief.players);
                }
                person = match (&setup.saved, side.0) {
                    (Some(_), None) => lobby::saved_person(&brief, &name),
                    _ => lobby::default_person(&brief.players, side),
                };
                setup.computers = lobby::computer_sides(&brief.players, person);
                if let (Some(handicap), Some(person)) = (enemies, person) {
                    setup.handicaps = against(&brief, person)
                        .map(|side| (side, handicap.clone()))
                        .collect();
                }
            }
            Err(e) => warn!("{e}: no computer players"),
        }
    }
    info!("seed {}", setup.seed);
    let host::Started {
        map,
        raising,
        world: sim,
        places,
        factions,
        computers,
        profiles,
    } = host::start(
        &game,
        &setup,
        |settled| {
            // A mission's own pictures are up already.
            if pictures.is_some() {
                return;
            }
            let playing = match &joined {
                Some((players, _)) => players.first().copied(),
                None => person,
            };
            // A side left to chance shows the loading screen's own, whatever
            // nation it's drawn.
            let nation = playing.and_then(|p| settled.get(&p));
            let pictures = (nation.and_then(|n| n.loading_pictures.clone()))
                .or_else(|| game.loading_pictures());
            *progress.pictures.lock().unwrap_or_else(|e| e.into_inner()) = pictures;
        },
        || reached(Stage::Objects),
    )?;
    let person = match (&joined, from_menu) {
        // Its host says who the game plays.
        (Some((players, _)), _) => players.first().copied(),
        (None, true) => person,
        // Where the brief couldn't say.
        (None, false) => person.or_else(|| lobby::default_person(&map.players, side)),
    };
    let own = match joined {
        Some(own) => own,
        None => (person.into_iter().collect(), name.clone()),
    };
    let leaders = Leaders(factions, Some(own), mission);
    // Side 0 is nobody's.
    if !from_menu && side.0.is_some_and(|n| n > 0) && person.is_none() {
        warn!("{}: no such side to play", map.title);
    }
    let effects = effects::Effects::new(&game, &map);
    // Built here, off the main thread, and kept for the interface to read
    // as the match starts.
    game.strings();
    game.listings();
    game.technologies();
    game.property_looks();
    Ok(Prepared {
        loaded: Loaded { game, map },
        places,
        // The host's copy, made here to keep it off the window's thread.
        // A host elsewhere is heard from while the match is set up.
        orders: (!elsewhere).then(|| {
            let mut orders = Orders::hosting(setup, sim.clone(), person, &name);
            orders.computers_from(profiles.clone());
            orders
        }),
        sim,
        raising,
        person,
        leaders,
        computers: lobby::Computers(computers),
        profiles,
        effects,
    })
}

/// Puts a [`prepare`]d match in place.
pub(crate) fn begin(world: &mut bevy::ecs::world::World, prepared: Prepared) {
    let Prepared {
        loaded,
        places,
        orders,
        sim,
        raising,
        person,
        leaders,
        computers,
        effects,
        profiles: _,
    } = prepared;
    let lineup = lobby::Lineup::new(&loaded.map.players, person);
    for &(id, control) in &lineup.0 {
        if let Some(p) = sim.sides.player(id) {
            let team = p
                .team
                .map_or("no team".into(), |t| format!("team {}", t + 1));
            let nation = p.nation.as_deref().unwrap_or("no nation");
            let faction = leaders.0.get(&id).map_or("no faction", |g| g.id.as_str());
            let sai = computers
                .0
                .get(&id)
                .map_or(String::new(), |s| format!(" ({s})"));
            info!(
                "{} ({}, {team}, {nation}, {faction}): {control:?}{sai}",
                p.name, p.color
            );
        }
    }
    world.insert_resource(Local(lineup.person()));
    world.insert_resource(leaders);
    world.insert_resource(Places(places));
    world.insert_resource(lineup);
    world.insert_resource(computers);
    if let Some(orders) = orders {
        world.insert_resource(orders);
    }
    // Ticks fall due as often as the game's data has them.
    let step = Duration::from_secs_f32(sim.step());
    (world.resource_mut::<Time<Fixed>>()).set_timestep(step);
    world.insert_resource(Sim(sim));
    world.insert_resource(control_groups::ControlGroups::default());
    world.insert_resource(Raising(raising));
    world.insert_resource(effects);
    world.insert_resource(sunlight::Sunlight::new(&loaded.game));
    world.insert_resource(loaded);
}

/// Shows the map being loaded, as the game does: its name, what it's about,
/// the pictures and how loading goes, drawn by whichever interface is
/// chosen.
pub(crate) fn open_screen(
    mut commands: Commands,
    pending: Res<Pending>,
    words: Res<StageWords>,
    data: Res<Data>,
    hud: Res<Hud>,
    mut drawing: Drawing,
) {
    // After the map's camera, which is set up behind the screen and draws
    // to a texture of its own.
    let camera = Camera {
        order: 1,
        ..default()
    };
    let camera = (Camera2d, camera, DespawnOnExit(Screen::Loading));
    let camera = commands.spawn(camera).id();
    let root = commands
        .spawn((
            LoadingScreen,
            Drawn,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(Color::BLACK),
            GlobalZIndex(ui::layer::PAGE),
        ))
        .id();
    let said = (data.0.strings()).or("loading_screen_Client_View_text_2", "Continue");
    let go_on = commands
        .spawn((
            Continue,
            Control::new("loading.continue", said.clone()),
            ControlOf(root),
            Visibility::Hidden,
        ))
        .observe(start)
        .id();
    let status = words.of_stage(Stage::Data);
    match *hud {
        Hud::Original => {
            commands.entity(camera).insert(laid::Drawer);
            drawing.draw(|kit| {
                original::draw(&mut commands, root, &pending, status, go_on, kit);
            });
        }
        Hud::Modern => draw_modern(&mut commands, root, &pending, status, (go_on, said)),
    }
    if let Some(paths) = pending.pictures.clone() {
        commands.run_system_cached_with(show_pictures, paths);
    }
}

/// Draws the loading screen in this project's own interface: the map's name
/// over the pictures, and what it's about over the left one.
fn draw_modern(
    commands: &mut Commands,
    root: Entity,
    pending: &Pending,
    status: &str,
    (go_on, said): (Entity, String),
) {
    use ui::{Edge, Font, Ink, Surface, label, text};
    // The pictures' band takes the middle of the height, as at 1024x768,
    // the bars above and below the rest.
    let bar = |justify| Node {
        height: percent(100.0 * BAR / SCREEN_HEIGHT),
        padding: UiRect::axes(px(40), px(16)),
        align_items: justify,
        justify_content: JustifyContent::SpaceBetween,
        ..default()
    };
    commands.spawn((
        ChildOf(root),
        bar(AlignItems::End),
        children![text(pending.title.clone(), Font::Title)],
    ));
    let band = commands
        .spawn((
            ChildOf(root),
            Node {
                height: percent(100.0 * (SCREEN_HEIGHT - 2.0 * BAR) / SCREEN_HEIGHT),
                ..default()
            },
        ))
        .id();
    let fill = |side| {
        (
            ChildOf(band),
            PictureFill(side),
            Node {
                flex_grow: 1.0,
                ..default()
            },
            BackgroundColor(Color::BLACK),
        )
    };
    commands.spawn(fill(0));
    // The pictures at their own shape, two squares, whatever the window's.
    let pictures = commands
        .spawn((
            ChildOf(band),
            Node {
                height: percent(100),
                aspect_ratio: Some(2.0),
                flex_shrink: 0.0,
                ..default()
            },
        ))
        .id();
    commands.spawn(fill(1));
    for side in 0..2 {
        let half = Node {
            width: percent(50),
            height: percent(100),
            ..default()
        };
        commands.spawn((ChildOf(pictures), PicturePlace(side), half));
    }
    if !pending.description.is_empty() {
        // Over the left picture, where the game has it at 1024x768.
        let of = |x: f32, whole: f32| percent(100.0 * x / whole);
        commands.spawn((
            ChildOf(pictures),
            Node {
                position_type: PositionType::Absolute,
                left: of(21.0, 1024.0),
                top: of(12.0, 512.0),
                width: of(481.0, 1024.0),
                height: of(313.0, 512.0),
                padding: UiRect::all(px(16)),
                border: UiRect::all(px(2)),
                ..default()
            },
            ZIndex(1),
            Surface::Popup,
            Edge::Accent,
            children![text(pending.description.clone(), Font::Body)],
        ));
    }
    let foot = (ChildOf(root), bar(AlignItems::Center));
    let foot = commands.spawn(foot).id();
    commands.spawn((
        ChildOf(foot),
        LoadingStatus,
        label(status, Font::Body, Ink::Help),
    ));
    let button = ui::button(said, Font::Large);
    let mut button = commands.spawn((ChildOf(foot), button, Continue, Visibility::Hidden));
    drawn::draws(&mut button, go_on);
}

/// Starts [`prepare`]ing the pending map, then once it's ready starts the
/// match on it behind the loading screen, or goes back to the lobby or exits
/// if it can't be loaded.
pub(crate) fn load(world: &mut bevy::ecs::world::World) {
    if let Some(mut pending) = world.remove_resource::<Pending>() {
        let Some(game) = world.get_resource::<Data>().map(|d| d.0.clone()) else {
            return;
        };
        let side = *world.resource::<Side>();
        let enemies = world.resource::<crate::Enemies>().0.clone();
        let name = world.resource::<Nickname>().0.clone();
        let (from_menu, back) = (pending.from_menu, pending.back);
        // A match between machines isn't played again.
        match &pending.joined {
            None => world.insert_resource(Again::of(&pending)),
            Some(_) => _ = world.remove_resource::<Again>(),
        }
        world.insert_resource(crate::leaving::Mission {
            title: pending.title.clone(),
        });
        // Heard from all the while the match is set up, as its host hears
        // from the game.
        let joined = pending.joined.take().map(|(link, welcome, at)| {
            let own = (welcome.players.clone(), welcome.name.clone());
            let reach = world.remove_resource::<crate::handover::Reachable>();
            let mut orders = match at {
                HostedAt::Elsewhere(at) => Orders::joined(link, welcome, at),
                HostedAt::Here(host) => Orders::sharing(*host, link, welcome),
            };
            // So the match carries on should its host go.
            if let Some(reach) = reach.filter(|_| !orders.hosts()) {
                orders.reach(
                    reach,
                    host::Naming::of(&game.strings(), &Default::default()),
                );
            }
            world.insert_resource(orders);
            own
        });
        let stage = Arc::new(Mutex::new(Stage::Data));
        let pictures = Arc::new(Mutex::new(None));
        let progress = Progress {
            stage: stage.clone(),
            pictures: pictures.clone(),
        };
        let thread = std::thread::spawn(move || {
            prepare(game, pending, joined, side, enemies, name, &progress)
        });
        world.insert_resource(Preparing {
            thread,
            stage,
            pictures,
            shown: Stage::Data,
            from_menu,
            back,
        });
        return;
    }
    let Some(preparing) = world.get_resource::<Preparing>() else {
        return;
    };
    let pictures = (preparing.pictures.lock().unwrap_or_else(|e| e.into_inner())).take();
    if let Some(pictures) = pictures
        && let Err(e) = world.run_system_cached_with(show_pictures, pictures)
    {
        error!("can't show the loading pictures: {e}");
    }
    let Some(mut preparing) = world.get_resource_mut::<Preparing>() else {
        return;
    };
    if !preparing.thread.is_finished() {
        let stage = *preparing.stage.lock().unwrap_or_else(|e| e.into_inner());
        if stage != preparing.shown {
            preparing.shown = stage;
            show_stage(world, stage);
        }
        return;
    }
    let Some(Preparing {
        thread,
        from_menu,
        back,
        ..
    }) = world.remove_resource::<Preparing>()
    else {
        return;
    };
    let prepared = thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
    match prepared {
        Ok(prepared) => {
            if let Some(mut orders) = world.get_resource_mut::<Orders>() {
                orders.build(prepared.sim.clone());
                orders.computers_from(prepared.profiles.clone());
            }
            // Shown this frame, before the match is set up on the next.
            show_stage(world, Stage::Resources);
            begin(world, prepared);
            world.insert_resource(Readying { wait: from_menu });
            world.resource_mut::<NextState<Screen>>().set(Screen::Match);
        }
        // A match between machines begins nowhere, but the game waits on
        // the loading screen, as it stood, for every other to say how it
        // went before they all go back to the lobby
        // ([multiplayer#load-failure]).
        Err(e) if let Some(mut orders) = world.get_resource_mut::<Orders>() => {
            error!("{e}");
            orders.fail();
        }
        Err(e) if let Some(back) = back => {
            error!("{e}");
            let mut screens = world.query_filtered::<Entity, With<LoadingScreen>>();
            for screen in screens.iter(world).collect::<Vec<_>>() {
                world.despawn(screen);
            }
            // Leaving any match between machines it was to be.
            world.remove_resource::<Orders>();
            world.resource_mut::<NextState<Screen>>().set(back);
            if back == Screen::Lan {
                let failed = world.resource::<lan::Words>().failed.clone();
                world.insert_resource(lan::Notice(failed));
            }
        }
        Err(e) => {
            error!("{e}");
            world.write_message(AppExit::error());
        }
    }
}

/// Says on the loading screen how far loading has got.
fn show_stage(world: &mut bevy::ecs::world::World, stage: Stage) {
    let said = world.resource::<StageWords>().of_stage(stage).to_string();
    let mut status = world.query_filtered::<&mut Text, With<LoadingStatus>>();
    for mut text in status.iter_mut(world) {
        text.0.clone_from(&said);
    }
}

/// Puts the pictures at `paths` on the loading screen, unless it has some.
#[allow(clippy::too_many_arguments)]
fn show_pictures(
    In(paths): In<[String; 2]>,
    mut commands: Commands,
    places: Query<(Entity, &PicturePlace), Without<ImageNode>>,
    mut fills: Query<(&PictureFill, &mut BackgroundColor)>,
    data: Res<Data>,
    hud: Res<Hud>,
    formats: Res<bevy::image::CompressedImageFormatSupport>,
    mut drawing: Drawing,
) {
    if places.is_empty() {
        return;
    }
    let mut shades = [Color::BLACK; 2];
    let read = drawing.draw(|kit| {
        [0, 1].map(|side| {
            let path = &paths[side];
            let picture = match *hud {
                Hud::Original => kit.pictures.sized(path).map(|(image, _)| image),
                Hud::Modern => ui::read_image(&data.0, path, formats.0).map(|image| {
                    shades[side] = dark_shade(&image);
                    kit.pictures.images().add(image)
                }),
            };
            if picture.is_none() {
                warn!("{path}: can't read the loading picture");
            }
            picture
        })
    });
    let Some([Some(left), Some(right)]) = read else {
        return;
    };
    for (fill, mut colour) in &mut fills {
        colour.0 = shades[fill.0];
    }
    let pictures = [left, right];
    for (place, side) in &places {
        let picture = ImageNode::new(pictures[side.0].clone());
        let picture = picture.with_mode(NodeImageMode::Stretch);
        commands.entity(place).insert(picture);
    }
}

/// A very dark shade of a picture's overall hue.
fn dark_shade(image: &Image) -> Color {
    let (w, h) = (image.width(), image.height());
    // A grid of samples is enough for an average.
    const SAMPLES: u32 = 16;
    let mut sum = LinearRgba::NONE;
    let mut count = 0.0;
    for y in 0..SAMPLES {
        for x in 0..SAMPLES {
            let at = (x * w / SAMPLES, y * h / SAMPLES);
            if let Ok(c) = image.get_color_at(at.0, at.1) {
                let c = c.to_linear();
                sum = LinearRgba::rgb(sum.red + c.red, sum.green + c.green, sum.blue + c.blue);
                count += 1.0;
            }
        }
    }
    if count == 0.0 {
        return Color::BLACK;
    }
    let average = Color::from(LinearRgba::rgb(
        sum.red / count,
        sum.green / count,
        sum.blue / count,
    ));
    let hsl = Hsla::from(average);
    Color::from(
        hsl.with_lightness(0.07)
            .with_saturation(hsl.saturation.min(0.5)),
    )
}

/// Once the match is set up, says so and holds it until the person
/// continues, or starts it straight away: which, for a match hosted
/// elsewhere, is to tell its host and wait for it to begin.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ready(
    mut commands: Commands,
    mut orders: ResMut<Orders>,
    readying: Option<Res<Readying>>,
    mut time: ResMut<Time<Virtual>>,
    mut status: Query<&mut Text, With<LoadingStatus>>,
    words: Res<StageWords>,
    mut go_on: Query<&mut Visibility, With<Continue>>,
    screen: Query<Entity, With<LoadingScreen>>,
) {
    let Some(readying) = readying else {
        return;
    };
    commands.remove_resource::<Readying>();
    if !readying.wait {
        orders.ready();
        for screen in &screen {
            commands.entity(screen).insert(AwaitingPlay);
        }
        if orders.waiting() {
            for mut text in &mut status {
                text.0 = words.of_stage(Stage::Waiting).into();
            }
        }
        return;
    }
    time.pause();
    for mut text in &mut status {
        text.0 = words.of_stage(Stage::Finished).into();
    }
    for mut shown in &mut go_on {
        *shown = Visibility::Inherited;
    }
}

/// Starts the match, leaving the loading screen to go once it's played its
/// first tick.
#[allow(clippy::too_many_arguments)]
pub(crate) fn start(
    _: On<bevy::ui_widgets::Activate>,
    mut commands: Commands,
    mut orders: ResMut<Orders>,
    mut time: ResMut<Time<Virtual>>,
    mut status: Query<&mut Text, With<LoadingStatus>>,
    words: Res<StageWords>,
    mut go_on: Query<&mut Visibility, With<Continue>>,
    screen: Query<Entity, With<LoadingScreen>>,
) {
    orders.ready();
    if orders.waiting() {
        for mut text in &mut status {
            text.0 = words.of_stage(Stage::Waiting).into();
        }
    }
    for mut shown in &mut go_on {
        *shown = Visibility::Hidden;
    }
    for screen in &screen {
        commands.entity(screen).insert(AwaitingPlay);
    }
    time.unpause();
}

/// The sides at war with `person`'s, by player id.
fn against(brief: &map::Brief, person: u32) -> impl Iterator<Item = u32> {
    map::sides(&brief.players).map(|p| p.id).filter(move |&p| {
        map::relation(&brief.players, &brief.teams, person, p) == map::Relation::Enemy
    })
}

/// The sides a random map played straight from the command line leaves
/// open, taken out of `players`: all but as few as its size suits.
fn few_sides(
    game: &GameData,
    random: &map::RandomMap,
    players: &mut Vec<map::Player>,
) -> BTreeSet<u32> {
    let setups = game.random_map_setups();
    let sized = (setups.iter())
        .find(|s| s.id == random.setup)
        .and_then(|s| s.sizes.iter().find(|z| [z.width, z.height] == random.size));
    let wanted = sized.map_or(2, |z| z.recommended.0.max(1)) as usize;
    let open: BTreeSet<u32> = (map::sides(players).filter(|p| p.playable))
        .skip(wanted)
        .map(|p| p.id)
        .collect();
    players.retain(|p| !open.contains(&p.id));
    open
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sides_at_war_with_the_person_are_against_them() {
        use map::Relation::{Ally, Enemy, Itself};
        let mut players: Vec<_> = (1..=4).map(crate::tests::player).collect();
        players[0].relations = vec![Itself, Ally, Enemy, Enemy];
        players[3].independent = true;
        let brief = map::Brief {
            name: String::new(),
            description: String::new(),
            size: None,
            players,
            teams: Vec::new(),
            rules: Default::default(),
            local: None,
            named: Vec::new(),
            titles: Default::default(),
            described: Default::default(),
        };
        assert_eq!(against(&brief, 1).collect::<Vec<_>>(), [3]);
    }

    #[test]
    fn the_loading_screen_stays_up_until_the_first_tick_has_been_played() {
        let pathing = map::Pathing::uniform(4, map::Domain::Land);
        let sim = World::from_organizations(Default::default(), pathing, &[]);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Sim(sim))
            .init_resource::<Orders>()
            .add_systems(Update, stop_awaiting);
        let screen = app.world_mut().spawn((LoadingScreen, AwaitingPlay)).id();
        app.update();
        assert!(app.world().get_entity(screen).is_ok());
        app.world_mut().resource_mut::<Sim>().0.tick();
        app.update();
        assert!(app.world().get_entity(screen).is_err());
    }

    #[test]
    fn the_loading_screen_stays_up_while_pipelines_warm() {
        let pathing = map::Pathing::uniform(4, map::Domain::Land);
        let sim = World::from_organizations(Default::default(), pathing, &[]);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Sim(sim))
            .init_resource::<Orders>()
            .add_systems(Update, stop_awaiting);
        let screen = app.world_mut().spawn((LoadingScreen, AwaitingPlay)).id();
        let warming = app.world_mut().spawn(render::warm::Warming::default()).id();
        app.world_mut().resource_mut::<Sim>().0.tick();
        app.update();
        assert!(app.world().get_entity(screen).is_ok());
        app.world_mut().despawn(warming);
        app.update();
        assert!(app.world().get_entity(screen).is_err());
    }

    #[test]
    fn the_loading_screen_comes_down_if_the_host_goes_before_the_first_tick() {
        let (host, orders, sim) = orders::testing::joined(&[1]);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(Sim(sim))
            .insert_resource(orders)
            .add_systems(Update, stop_awaiting);
        let screen = app.world_mut().spawn((LoadingScreen, AwaitingPlay)).id();
        app.update();
        assert!(app.world().get_entity(screen).is_ok());
        drop(host);
        let world = app.world_mut();
        world.resource_scope(|world, mut orders: Mut<Orders>| {
            orders.step(&mut world.resource_mut::<Sim>().0);
        });
        assert_eq!(app.world().resource::<Sim>().0.steps, 0);
        app.update();
        assert!(app.world().get_entity(screen).is_err());
    }

    /// Continue as described and as drawn, in an app waiting on it.
    fn waiting_on_continue() -> (App, [Entity; 2]) {
        let said = StageWords(std::array::from_fn(|stage| stage.to_string()));
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<Orders>()
            .insert_resource(said)
            .insert_resource(Readying { wait: true })
            .add_systems(Update, ready);
        let world = app.world_mut();
        let screen = world.spawn(LoadingScreen).id();
        world.spawn((LoadingStatus, Text::default()));
        let hidden = || (Continue, Visibility::Hidden);
        let control = Control::new("loading.continue", "Continue");
        let control = world.spawn((control, ControlOf(screen), hidden()));
        let control = control.id();
        world.entity_mut(control).observe(start);
        let drawn = world.spawn(hidden()).id();
        (app, [control, drawn])
    }

    #[test]
    fn continue_is_there_only_while_the_loading_screen_waits_on_it() {
        let (mut app, continues) = waiting_on_continue();
        let shown = |app: &App| {
            continues.map(|e| app.world().get::<Visibility>(e) == Some(&Visibility::Inherited))
        };
        let there =
            |app: &mut App| crate::components::read(app.world_mut(), "loading.continue").is_some();
        assert_eq!(shown(&app), [false; 2]);
        assert!(!there(&mut app));
        app.update();
        assert_eq!(shown(&app), [true; 2]);
        assert!(there(&mut app));
        crate::components::activate(app.world_mut(), "loading.continue").unwrap();
        assert_eq!(shown(&app), [false; 2]);
        let mut awaiting = app.world_mut().query::<&AwaitingPlay>();
        assert_eq!(awaiting.iter(app.world()).count(), 1);
    }
}
