//! The campaigns: the screen that picks a campaign, a mission and a
//! difficulty, playing missions one after another with no lobby, and the
//! progress kept between runs. `docs/spec/campaigns.toml` is what it's built to.
//!
//! Progress is kept in the original's files, in this project's own
//! folder beside the options file.

mod load;
mod modern;
mod original;
mod progress;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use tgdata::{Campaign, Id, MissionKind};

use crate::components::{Control, ControlOf};
use crate::drawn;
use crate::hud::Hud;
use crate::keys::Chord;
use crate::loading::Pending;
use crate::options::Options;
use crate::ui::{Chosen, LastClick, visible};
use crate::{Data, Screen, Seed, confirm, menu};
pub(crate) use load::load as load_save;
pub(crate) use progress::COMPLETE;
pub(crate) use progress::Progress;
use progress::{LOCKED, OPEN};

/// The world rule a campaign's difficulty sets.
pub(crate) const DIFFICULTY: &str = tgdata::DIFFICULTY_LEVEL;

pub struct CampaignsPlugin;

/// Where the screen's described and drawn, ahead of whatever keeps what's
/// drawn looking as it stands.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw;

impl Plugin for CampaignsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Picked>()
            .init_resource::<DifficultyOpen>()
            .init_resource::<Remembered>()
            .add_systems(OnEnter(Screen::MainMenu), |mut commands: Commands| {
                commands.remove_resource::<Playing>()
            })
            .add_systems(
                OnEnter(Screen::Campaign),
                (
                    (arrive, describe).chain(),
                    crate::background::start,
                    bind_complete,
                    go_on,
                ),
            )
            .add_systems(
                Update,
                (
                    // Ahead of the Load dialog's name box, whose Enter can
                    // close the dialog.
                    play_or_leave_by_key
                        .run_if(not(resource_exists::<crate::saves::Dialog>))
                        .before(crate::fields::type_in),
                    complete_by_key.run_if(not(resource_exists::<crate::saves::Dialog>)),
                    close_difficulty,
                    (offer_missions, offer_difficulties, picture, tell),
                    (modern::draw, modern::missions, modern::difficulty)
                        .chain()
                        .run_if(resource_equals(Hud::Modern)),
                    (
                        original::draw,
                        original::missions,
                        original::difficulties,
                        original::settle,
                    )
                        .chain()
                        .run_if(resource_equals(Hud::Original)),
                    show_play,
                )
                    .chain()
                    .in_set(Draw)
                    .run_if(in_state(Screen::Campaign)),
            );
    }
}

/// The campaigns, in the order the screen lists them, and the
/// difficulties they can be played at.
#[derive(Resource)]
pub(crate) struct Campaigns {
    pub(crate) list: Vec<Campaign>,
    /// Each difficulty's id and name, easiest first.
    pub(crate) difficulties: Vec<(Id, String)>,
    /// What a campaign starts at.
    pub(crate) default: Id,
    /// What a cutscene's name is drawn in, complete or not.
    pub(crate) cutscene_colour: [f32; 3],
    /// Where progress and saves are kept in the user folder.
    pub(crate) folder: Option<tgdata::CampaignFolder>,
}

impl Campaigns {
    pub(crate) fn of(game: &tgdata::GameData) -> Self {
        let rule = game.lobby_rules().into_iter().find(|r| r.id == DIFFICULTY);
        let difficulties = match rule.as_ref().map(|r| &r.kind) {
            Some(tgdata::RuleKind::Choice(choices)) => (choices.iter())
                .map(|c| (c.id.clone(), c.name.clone()))
                .collect(),
            _ => Vec::new(),
        };
        // Spelt as the choice is.
        let default = Id::from(rule.map_or(String::new(), |r| r.default));
        let default = (difficulties.iter())
            .find(|(id, _)| *id == default)
            .map_or(default, |(id, _)| id.clone());
        Campaigns {
            list: game.campaigns(),
            difficulties,
            default,
            cutscene_colour: game.cutscene_colour().unwrap_or([0.0, 1.0, 0.0]),
            folder: game.campaign_folder(),
        }
    }
}

/// What the campaign screen remembers between runs, kept with the
/// options.
#[derive(Resource, Default, Clone, PartialEq, Debug)]
pub(crate) struct Remembered {
    /// The campaign last chosen, by id.
    pub(crate) last: Option<String>,
    /// Whether the screen has stopped suggesting a campaign be finished
    /// before the one after it.
    pub(crate) dependencies_waived: bool,
}

impl Remembered {
    pub(crate) fn kept(&self) -> crate::saved::CampaignsKept {
        crate::saved::CampaignsKept {
            last: self.last.clone(),
            dependencies_waived: Some(self.dependencies_waived),
        }
    }

    pub(crate) fn take(&mut self, kept: &crate::saved::CampaignsKept) {
        self.last.clone_from(&kept.last);
        self.dependencies_waived = kept.dependencies_waived.unwrap_or(false);
    }
}

/// What the campaign screen has picked.
#[derive(Resource, Default, Clone, Debug)]
pub(crate) struct Picked {
    pub(crate) campaign: usize,
    /// None where every mission is complete and none's been picked.
    mission: Option<usize>,
}

/// The campaign mission being played, from launching it until the menus.
#[derive(Resource, Clone, Debug)]
pub(crate) struct Playing {
    pub(crate) campaign: usize,
    pub(crate) mission: usize,
    /// Whether it was chosen to be seen again, so nothing follows it.
    pub(crate) replay: bool,
    /// Whether its map is a scene that plays itself
    /// ([campaigns#cutscene-ends]).
    ///
    /// [campaigns#cutscene-ends]: ../../../docs/spec/campaigns.toml
    pub(crate) scene: bool,
}

/// The missions of `campaign` the screen lists, by place: all but those
/// locked.
fn listed(progress: &Progress, campaign: &Campaign) -> Vec<usize> {
    let missions = 0..campaign.missions.len();
    missions
        .filter(|&m| progress.state(&campaign.id, m) != LOCKED)
        .collect()
}

/// The mission picked on arriving at a campaign: the first open, if any.
fn open(progress: &Progress, campaign: &Campaign) -> Option<usize> {
    (0..campaign.missions.len()).find(|&m| progress.state(&campaign.id, m) == OPEN)
}

/// Reads every campaign's progress, and picks the campaign last chosen,
/// its open mission and its difficulty.
fn arrive(
    mut commands: Commands,
    mut picked: ResMut<Picked>,
    campaigns: Res<Campaigns>,
    mut progress: ResMut<Progress>,
    remembered: Res<Remembered>,
    mut open: ResMut<DifficultyOpen>,
) {
    open.set_if_neq(DifficultyOpen(false));
    let drawer = crate::hud::original::laid::Drawer;
    commands.spawn((Camera2d, drawer, DespawnOnExit(Screen::Campaign)));
    for c in &campaigns.list {
        progress.need(&c.id, c.missions.len());
    }
    let last = remembered.last.as_deref().map(Id::from);
    let at = |id: &Id| campaigns.list.iter().position(|c| &c.id == id);
    let campaign = last.as_ref().and_then(at).unwrap_or(0);
    *picked = pick(&campaigns, &progress, campaign);
}

fn pick(campaigns: &Campaigns, progress: &Progress, campaign: usize) -> Picked {
    let Some(c) = campaigns.list.get(campaign) else {
        return Picked::default();
    };
    Picked {
        campaign,
        mission: open(progress, c),
    }
}

/// What the screen is put up on, with its controls. Either interface draws
/// it ([`drawn`]).
#[derive(Component)]
struct CampaignScreen;

/// The screen, until it's drawn.
type Undrawn = (With<CampaignScreen>, Without<drawn::Drawn>);

/// The missions the screen has controls for: their campaign's, by place,
/// with how each stands.
#[derive(Component, Default, PartialEq)]
struct Offered {
    campaign: usize,
    missions: Vec<(usize, u32)>,
}

#[derive(Component)]
struct CampaignChoice(usize);

/// The picture a campaign's button has, by its archive path.
#[derive(Component, PartialEq)]
struct Pictured(Option<String>);

impl Pictured {
    fn of(campaign: &Campaign, progress: &Progress) -> Self {
        Pictured(match progress.complete(&campaign.id) {
            true => campaign.complete_picture.clone(),
            false => campaign.incomplete_picture.clone(),
        })
    }
}

#[derive(Component)]
struct MissionChoice(usize);

/// What a mission's name is drawn in.
#[derive(Component)]
struct NameColour(Color);

/// The control that opens the list of difficulties, which says the one
/// chosen.
#[derive(Component)]
struct DifficultyOpener;

#[derive(Component)]
struct DifficultyChoice(Id);

/// The control that plays the mission picked, and what it says of one not
/// yet complete and of one that is.
#[derive(Component)]
struct PlayButton([String; 2]);

impl PlayButton {
    fn says(&self, state: u32) -> &str {
        &self.0[usize::from(state == COMPLETE)]
    }
}

/// On what's drawn for Play, there only with a mission picked: for one
/// that's complete, for one that isn't, or for either.
#[derive(Component)]
struct Plays(Option<bool>);

#[derive(Component)]
struct LoadButton;

/// The control that leaves the screen.
#[derive(Component)]
struct BackButton;

/// Whether the list of difficulties is open.
#[derive(Resource, Default, PartialEq)]
struct DifficultyOpen(bool);

/// Part of the list of difficulties, which a click anywhere else closes.
#[derive(Component, Clone)]
struct InList;

/// Describes the screen, but for what goes with the campaign picked.
fn describe(
    mut commands: Commands,
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    data: Res<Data>,
) {
    let strings = data.0.strings();
    let said = crate::ui::said(&strings);
    let whole = Node {
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let on_screen = DespawnOnExit(Screen::Campaign);
    let screen = (commands.spawn((CampaignScreen, Offered::default(), whole, on_screen))).id();
    let control = |id: &str, words: String| (Control::new(id, words), ControlOf(screen));
    for (i, c) in campaigns.list.iter().enumerate() {
        commands
            .spawn((
                control(&format!("campaign.{}", c.id), c.name.clone()),
                CampaignChoice(i),
                Pictured::of(c, &progress),
                Chosen(false),
            ))
            .observe(choose_campaign);
    }
    (commands.spawn((control("difficulty", String::new()), DifficultyOpener)))
        .observe(|_: On<Activate>, mut open: ResMut<DifficultyOpen>| open.0 = !open.0);
    let play = PlayButton([
        said("choose_campaign_Client_View_text", "Play"),
        said("choose_campaign_Client_View_text_2", "Replay"),
    ]);
    (commands.spawn((
        control("campaign.play", String::new()),
        play,
        Visibility::Hidden,
    )))
    .observe(ask_play);
    if campaigns.folder.is_some() {
        let load = said("choose_campaign_Client_View_text_3", "Load");
        (commands.spawn((control("campaign.load", load), LoadButton))).observe(
            |_: On<Activate>, mut commands: Commands| commands.run_system_cached(load::open),
        );
    }
    let back = said("choose_campaign_Client_View_text_4", "Back");
    (commands.spawn((control("campaign.back", back), BackButton)))
        .observe(menu::open(menu::MenuPage::NewGame));
}

/// Offers the missions of the campaign picked, in place of the last one's
/// or as more of them open.
fn offer_missions(
    mut commands: Commands,
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    picked: Res<Picked>,
    screen: Single<(Entity, &mut Offered)>,
    old: Query<Entity, With<MissionChoice>>,
) {
    let Some(c) = campaigns.list.get(picked.campaign) else {
        return;
    };
    let (screen, mut offered) = screen.into_inner();
    let missions = listed(&progress, c).into_iter();
    let missions = missions.map(|m| (m, progress.state(&c.id, m))).collect();
    let campaign = picked.campaign;
    if !offered.set_if_neq(Offered { campaign, missions }) {
        return;
    }
    for mission in &old {
        commands.entity(mission).despawn();
    }
    for &(i, state) in &offered.missions {
        let m = &c.missions[i];
        let colour = match state {
            _ if matches!(m.kind, MissionKind::Cutscene(_)) => campaigns.cutscene_colour,
            COMPLETE => c.complete_colour,
            _ => c.incomplete_colour,
        };
        commands
            .spawn((
                Control::new(mission_name(m), &m.name),
                MissionChoice(i),
                NameColour(Color::srgb_from_array(colour)),
                Chosen(picked.mission == Some(i)),
                ControlOf(screen),
            ))
            .observe(choose_mission);
    }
}

/// Offers the difficulties while their list is open.
fn offer_difficulties(
    mut commands: Commands,
    campaigns: Res<Campaigns>,
    open: Res<DifficultyOpen>,
    screen: Single<Entity, With<CampaignScreen>>,
    old: Query<Entity, With<DifficultyChoice>>,
) {
    if !open.is_changed() {
        return;
    }
    for choice in &old {
        commands.entity(choice).despawn();
    }
    for (id, name) in campaigns.difficulties.iter().filter(|_| open.0) {
        commands
            .spawn((
                Control::new(format!("difficulty.{id}"), name),
                DifficultyChoice(id.clone()),
                ControlOf(*screen),
            ))
            .observe(choose_difficulty);
    }
}

/// Has the screen drawn again as a campaign's picture changes with it
/// complete.
fn picture(
    mut commands: Commands,
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    mut choices: Query<(&CampaignChoice, &mut Pictured)>,
) {
    if !progress.is_changed() {
        return;
    }
    let mut changed = false;
    for (choice, mut pictured) in &mut choices {
        if let Some(c) = campaigns.list.get(choice.0) {
            changed |= pictured.set_if_neq(Pictured::of(c, &progress));
        }
    }
    if changed {
        commands.run_system_cached(drawn::redraw::<CampaignScreen>);
    }
}

/// Whether the mission picked, if one is, is complete.
fn played(campaigns: &Campaigns, progress: &Progress, picked: &Picked) -> Option<bool> {
    let c = campaigns.list.get(picked.campaign)?;
    Some(progress.state(&c.id, picked.mission?) == COMPLETE)
}

/// Keeps the controls as chosen as what's picked, and Play and the
/// difficulty saying what goes with it.
#[allow(clippy::type_complexity)]
fn tell(
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    picked: Res<Picked>,
    mut choices: Query<(&CampaignChoice, &mut Chosen), Without<MissionChoice>>,
    mut missions: Query<(&MissionChoice, &mut Chosen)>,
    opener: Single<&mut Control, (With<DifficultyOpener>, Without<PlayButton>)>,
    play: Single<(&PlayButton, &mut Control, &mut Visibility)>,
) {
    for (choice, mut chosen) in &mut choices {
        chosen.set_if_neq(Chosen(choice.0 == picked.campaign));
    }
    for (choice, mut chosen) in &mut missions {
        chosen.set_if_neq(Chosen(picked.mission == Some(choice.0)));
    }
    let say = |mut control: Mut<Control>, words: &str| {
        if control.words != words {
            control.words = words.to_string();
        }
    };
    let c = campaigns.list.get(picked.campaign);
    let difficulty =
        (c.and_then(|c| progress.difficulty(&c.id))).unwrap_or(campaigns.default.clone());
    let mut difficulties = campaigns.difficulties.iter();
    let name = difficulties.find(|(id, _)| *id == difficulty);
    say(opener.into_inner(), name.map_or("", |(_, name)| name));
    let (button, control, mut shown) = play.into_inner();
    shown.set_if_neq(visible(picked.mission.is_some()));
    if let Some((c, mission)) = c.zip(picked.mission) {
        say(control, button.says(progress.state(&c.id, mission)));
    }
}

/// Shows what's drawn for Play while it's there for the mission picked.
fn show_play(
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    picked: Res<Picked>,
    mut drawn: Query<(&Plays, &mut Visibility)>,
) {
    let played = played(&campaigns, &progress, &picked);
    for (plays, mut shown) in &mut drawn {
        let there = played.is_some_and(|played| plays.0.is_none_or(|of| of == played));
        shown.set_if_neq(visible(there));
    }
}

fn choose_campaign(
    activate: On<Activate>,
    choices: Query<&CampaignChoice>,
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    mut picked: ResMut<Picked>,
    mut remembered: ResMut<Remembered>,
) {
    if let Ok(CampaignChoice(i)) = choices.get(activate.entity) {
        *picked = pick(&campaigns, &progress, *i);
        remembered.last = campaigns.list.get(*i).map(|c| c.id.to_string());
    }
}

/// Picks a mission. A second click on it soon after does what Play does
/// ([campaigns#play-replay]).
///
/// [campaigns#play-replay]: ../../../docs/spec/campaigns.toml
#[allow(clippy::too_many_arguments)]
fn choose_mission(
    activate: On<Activate>,
    mut commands: Commands,
    choices: Query<&MissionChoice>,
    play: Query<Entity, With<PlayButton>>,
    campaigns: Res<Campaigns>,
    mut progress: ResMut<Progress>,
    mut picked: ResMut<Picked>,
    time: Res<Time<Real>>,
    mut last: Local<LastClick<(usize, usize)>>,
) {
    let Ok(&MissionChoice(i)) = choices.get(activate.entity) else {
        return;
    };
    picked.mission = Some(i);
    if let Some(c) = campaigns.list.get(picked.campaign) {
        progress.select(&c.id, i);
    }
    if last.again((picked.campaign, i), time.elapsed())
        && let Ok(entity) = play.single()
    {
        commands.trigger(Activate { entity });
    }
}

fn choose_difficulty(
    activate: On<Activate>,
    choices: Query<&DifficultyChoice>,
    campaigns: Res<Campaigns>,
    mut progress: ResMut<Progress>,
    picked: Res<Picked>,
    mut open: ResMut<DifficultyOpen>,
) {
    open.0 = false;
    if let (Ok(DifficultyChoice(id)), Some(c)) = (
        choices.get(activate.entity),
        campaigns.list.get(picked.campaign),
    ) {
        progress.choose(&c.id, id);
    }
}

/// Closes the list of difficulties on a click anywhere but on it.
fn close_difficulty(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut open: ResMut<DifficultyOpen>,
    list: Query<&bevy::picking::hover::Hovered, With<InList>>,
) {
    let pressed = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if pressed && !list.iter().any(|h| h.get()) {
        open.set_if_neq(DifficultyOpen(false));
    }
}

/// The keys that complete the campaign picked, which the hotkey files
/// bind on the campaign screen.
#[derive(Resource, Default)]
struct CompleteKeys(Vec<Chord>);

/// What the hotkey files call the campaign screen, and completing a
/// campaign on it.
const SCREEN: &str = "ChooseCampaign";
const COMPLETE_ACTION: &str = "CampaignComplete";

fn bind_complete(mut commands: Commands, data: Res<Data>, options: Res<Options>) {
    let hotkeys = data.0.hotkeys(options.hotkeys());
    commands.insert_resource(CompleteKeys(complete_chords(&hotkeys)));
}

/// The keys among `hotkeys` that complete a campaign on its screen.
fn complete_chords(hotkeys: &[tgdata::Hotkey]) -> Vec<Chord> {
    let on_screen = |h: &&tgdata::Hotkey| {
        let place = h.target.split('|').next().unwrap_or_default();
        place.eq_ignore_ascii_case(SCREEN) && h.action() == COMPLETE_ACTION
    };
    let chords = hotkeys.iter().filter(on_screen);
    chords.filter_map(|h| Chord::parse(&h.chord)).collect()
}

/// Marks every mission of the campaign picked complete, when its key is
/// pressed.
fn complete_by_key(
    keys: Res<ButtonInput<KeyCode>>,
    bound: Res<CompleteKeys>,
    campaigns: Res<Campaigns>,
    picked: Res<Picked>,
    mut progress: ResMut<Progress>,
) {
    if !bound.0.iter().any(|chord| chord.pressed(&keys)) {
        return;
    }
    if let Some(c) = campaigns.list.get(picked.campaign) {
        progress.all_completed(&c.id);
    }
}

/// What over the screen has its keys.
type Over = Or<(With<confirm::Question>, With<crate::video::Playing>)>;

/// The screen's own keys ([campaigns#play-replay]): Enter plays the mission
/// picked, suggesting no other campaign first, and Escape closes the list of
/// difficulties if it's open or else is Back. Both are left to a question
/// asked over the screen, or a video, which only takes the keys itself from
/// the frame after it starts.
///
/// [campaigns#play-replay]: ../../../docs/spec/campaigns.toml
fn play_or_leave_by_key(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    over: Query<(), Over>,
    mut open: ResMut<DifficultyOpen>,
    back: Query<Entity, With<BackButton>>,
) {
    if !over.is_empty() {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if open.0 {
            open.0 = false;
        } else if let Ok(entity) = back.single() {
            commands.trigger(Activate { entity });
        }
    } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
        commands.queue(play_picked);
    }
}

/// Plays the picked mission, first suggesting the campaign before it be
/// finished, unless that's been waved.
#[allow(clippy::too_many_arguments)]
fn ask_play(
    _: On<Activate>,
    mut commands: Commands,
    campaigns: Res<Campaigns>,
    progress: Res<Progress>,
    remembered: Res<Remembered>,
    picked: Res<Picked>,
    data: Res<Data>,
    words: Res<confirm::Words>,
) {
    let Some(c) = campaigns.list.get(picked.campaign) else {
        return;
    };
    let before = c
        .depends_on
        .as_ref()
        .and_then(|d| campaigns.list.iter().find(|b| &b.id == d));
    let unfinished = before.filter(|b| !progress.complete(&b.id));
    match unfinished {
        Some(before) if !remembered.dependencies_waived => {
            let strings = data.0.strings();
            let question = crate::actions::fill(
                &crate::ui::said(&strings)(
                    "campaign_dependent_campaign_confirm|ss",
                    "Playing the %s is recommended before playing %s. Do you wish to continue?",
                ),
                &[&before.name, &c.name],
            );
            let yes =
                |_: On<Activate>, mut commands: Commands, mut remembered: ResMut<Remembered>| {
                    remembered.dependencies_waived = true;
                    commands.queue(play_picked);
                };
            confirm::confirm(&mut commands, &words, Screen::Campaign, question, yes);
        }
        _ => commands.queue(play_picked),
    }
}

fn play_picked(world: &mut World) {
    let picked = world.resource::<Picked>().clone();
    let Some(mission) = picked.mission else {
        return;
    };
    let campaigns = world.resource::<Campaigns>();
    let Some(c) = campaigns.list.get(picked.campaign) else {
        return;
    };
    let id = c.id.to_string();
    // One in a state the files don't define can't be played.
    let replay = match world.resource::<Progress>().state(&c.id, mission) {
        OPEN => false,
        COMPLETE => true,
        _ => return,
    };
    world.resource_mut::<Remembered>().last = Some(id);
    play(world, picked.campaign, mission, replay);
}

/// Plays mission `mission` of campaign `campaign`. A video or a cutscene
/// is complete once it ends, and [`follow`] says what's next.
pub(crate) fn play(world: &mut World, campaign: usize, mission: usize, replay: bool) {
    let campaigns = world.resource::<Campaigns>();
    let Some(c) = campaigns.list.get(campaign).cloned() else {
        return;
    };
    let default = campaigns.default.clone();
    let mut progress = world.resource_mut::<Progress>();
    progress.need(&c.id, c.missions.len());
    let difficulty = progress.difficulty(&c.id).unwrap_or(default);
    let at = mission;
    let Some(m) = c.missions.get(at) else {
        world
            .resource_mut::<NextState<Screen>>()
            .set_if_different(Screen::Campaign);
        return;
    };
    world.resource_mut::<Progress>().select(&c.id, at);
    let map = match &m.kind {
        MissionKind::Cinematic(video) => {
            let id = c.id.clone();
            crate::video::play(world, video, false, move |world| {
                world.resource_mut::<Progress>().completed(&id, at);
                follow(world, campaign, at, replay);
            });
            return;
        }
        MissionKind::Playable(map) | MissionKind::Cutscene(map) => map,
    };
    let game = world.resource::<Data>().0.clone();
    let Some(found) = game.find_map(map) else {
        error!("{}: no such map", map);
        world
            .resource_mut::<NextState<Screen>>()
            .set_if_different(Screen::Campaign);
        return;
    };
    let brief = match tgmap::Brief::load(&game, &found) {
        Ok(brief) => brief,
        Err(e) => {
            error!("{e}");
            world
                .resource_mut::<NextState<Screen>>()
                .set_if_different(Screen::Campaign);
            return;
        }
    };
    let person = brief
        .local
        .or_else(|| crate::lobby::default_person(&brief.players, crate::Side(None)));
    let seed = world.resource::<Seed>().get();
    let setup = tghost::Setup {
        map: found,
        seed,
        computers: crate::lobby::computer_sides(&brief.players, person),
        rules: [(Id::from(DIFFICULTY), difficulty.to_string())]
            .into_iter()
            .collect(),
        ..Default::default()
    };
    launch(world, campaign, at, replay, brief, person, setup);
}

/// Goes on from a video or cutscene that's ended: to the mission after it,
/// or back to the campaign screen if it was `replay`ed or was the last.
fn follow(world: &mut World, campaign: usize, mission: usize, replay: bool) {
    match replay {
        true => world
            .resource_mut::<NextState<Screen>>()
            .set_if_different(Screen::Campaign),
        false => play(world, campaign, mission + 1, false),
    }
}

/// The campaign and mission to go on from once the match is put away.
#[derive(Resource)]
struct GoingOn(usize, usize);

/// Goes on from a cutscene, as [`follow`] does. A video after it waits for
/// the campaign screen, as the match would play on beneath it.
pub(crate) fn follow_scene(world: &mut World, campaign: usize, mission: usize, replay: bool) {
    let list = &world.resource::<Campaigns>().list;
    let after = (list.get(campaign)).and_then(|c| c.missions.get(mission + 1));
    let video = after.is_some_and(|m| matches!(m.kind, MissionKind::Cinematic(_)));
    if replay || !video {
        return follow(world, campaign, mission, replay);
    }
    world.insert_resource(GoingOn(campaign, mission));
    world
        .resource_mut::<NextState<Screen>>()
        .set(Screen::Campaign);
}

fn go_on(mut commands: Commands, going: Option<Res<GoingOn>>) {
    if let Some(&GoingOn(campaign, mission)) = going.as_deref() {
        commands.remove_resource::<GoingOn>();
        commands.queue(move |world: &mut World| follow(world, campaign, mission, false));
    }
}

/// Loads mission `mission` of campaign `campaign` from `setup`, through
/// the loading screen, to be played by `person`.
fn launch(
    world: &mut World,
    campaign: usize,
    mission: usize,
    replay: bool,
    brief: tgmap::Brief,
    person: Option<u32>,
    setup: tghost::Setup,
) {
    let campaigns = world.resource::<Campaigns>();
    let played = (campaigns.list.get(campaign)).and_then(|c| c.missions.get(mission));
    let pictures = played.and_then(|m| m.loading_pictures.clone());
    let scene = played.is_some_and(|m| matches!(m.kind, MissionKind::Cutscene(_)));
    if let Some(c) = campaigns.list.get(campaign).map(|c| c.id.clone()) {
        world.resource_mut::<Progress>().select(&c, mission);
    }
    world.insert_resource(Pending {
        title: brief.name,
        description: brief.description,
        pictures,
        person,
        from_menu: true,
        mission: true,
        back: Some(Screen::Campaign),
        joined: None,
        setup,
    });
    world.insert_resource(Playing {
        campaign,
        mission,
        replay,
        scene,
    });
    world
        .resource_mut::<NextState<Screen>>()
        .set(Screen::Loading);
}

/// What scripts call a mission's entry: by the map it's played on, or
/// the video it shows, as the data names the file.
fn mission_name(mission: &tgdata::Mission) -> String {
    let (tgdata::MissionKind::Playable(path)
    | tgdata::MissionKind::Cutscene(path)
    | tgdata::MissionKind::Cinematic(path)) = &mission.kind;
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("mission.{}", crate::ui::slug(stem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mission_is_named_by_its_map_or_video() {
        let mission = |kind| tgdata::Mission {
            name: "El Alamein".into(),
            kind,
            loading_pictures: None,
            success: String::new(),
            failure: String::new(),
            last: false,
        };
        let map = tgdata::MissionKind::Playable("Maps/Campaign/allies01_el_alamein.rmp".into());
        assert_eq!(mission_name(&mission(map)), "mission.allies01-el-alamein");
        let video = tgdata::MissionKind::Cinematic("Movies\\Intro.bik".into());
        assert_eq!(mission_name(&mission(video)), "mission.intro");
    }

    fn campaign(missions: usize) -> Campaign {
        let mission = tgdata::Mission {
            name: String::new(),
            kind: MissionKind::Cinematic(String::new()),
            loading_pictures: None,
            success: String::new(),
            failure: String::new(),
            last: false,
        };
        Campaign {
            id: Id::from("allies"),
            name: String::new(),
            depends_on: None,
            complete_picture: None,
            incomplete_picture: None,
            complete_colour: [0.0; 3],
            incomplete_colour: [1.0; 3],
            missions: vec![mission; missions],
        }
    }

    #[test]
    fn a_video_after_a_cutscene_waits_for_the_match_to_be_put_away() {
        let mut world = World::new();
        world.init_resource::<NextState<Screen>>();
        world.insert_resource(Campaigns {
            list: vec![campaign(2)],
            difficulties: Vec::new(),
            default: Id::from("medium"),
            cutscene_colour: [0.0; 3],
            folder: None,
        });
        // With nothing to play it by, playing it here would panic.
        follow_scene(&mut world, 0, 0, false);
        let next = world.resource::<NextState<Screen>>();
        assert!(matches!(next, NextState::Pending(Screen::Campaign)));
        assert!(world.contains_resource::<GoingOn>());
    }

    /// How many times Back was pressed.
    #[derive(Resource, Default)]
    struct Left(u32);

    /// The campaign screen's keys, with a campaign picked that suggests
    /// another be finished first, whose one mission is a video there's no
    /// file of.
    fn keyed(name: &str) -> App {
        let dir = std::env::temp_dir().join(format!("campaign-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Data.rwd"), "").unwrap();
        let data = tgdata::GameData::open(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let mut tutorial = campaign(1);
        tutorial.id = Id::from("tutorial");
        let mut allies = campaign(1);
        allies.depends_on = Some(tutorial.id.clone());
        let medium = Id::from("medium");
        let mut progress = Progress::beside(None, None, vec![medium.clone()], &medium);
        progress.need(&tutorial.id, 1);
        progress.need(&allies.id, 1);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<NextState<Screen>>()
            .init_resource::<DifficultyOpen>()
            .init_resource::<Remembered>()
            .init_resource::<Left>()
            .insert_resource(Data(std::sync::Arc::new(data)))
            .insert_resource(progress)
            .insert_resource(Picked {
                campaign: 1,
                mission: Some(0),
            })
            .insert_resource(Campaigns {
                list: vec![tutorial, allies],
                difficulties: Vec::new(),
                default: medium,
                cutscene_colour: [0.0; 3],
                folder: None,
            })
            .add_systems(Update, play_or_leave_by_key);
        (app.world_mut().spawn(BackButton))
            .observe(|_: On<Activate>, mut left: ResMut<Left>| left.0 += 1);
        app
    }

    /// Presses `key`, and gives whether the mission picked has been played
    /// and how many times Back has been pressed.
    fn press(app: &mut App, key: KeyCode) -> (bool, u32) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.reset_all();
        keys.press(key);
        app.update();
        let world = app.world();
        let played = world.resource::<Progress>().complete(&Id::from("allies"));
        (played, world.resource::<Left>().0)
    }

    #[test]
    fn enter_plays_the_mission_picked_without_suggesting_another_campaign() {
        for key in [KeyCode::Enter, KeyCode::NumpadEnter] {
            let mut app = keyed(&format!("{key:?}"));
            assert_eq!(press(&mut app, key), (true, 0));
            let world = app.world_mut();
            assert!(!world.resource::<Remembered>().dependencies_waived);
            let mut questions = world.query::<&confirm::Question>();
            assert_eq!(questions.iter(world).count(), 0);
        }
    }

    #[test]
    fn enter_plays_nothing_with_no_mission_picked() {
        let mut app = keyed("none");
        app.world_mut().resource_mut::<Picked>().mission = None;
        assert_eq!(press(&mut app, KeyCode::Enter), (false, 0));
    }

    #[test]
    fn escape_closes_the_list_of_difficulties_before_going_back() {
        let mut app = keyed("escape");
        app.world_mut().resource_mut::<DifficultyOpen>().0 = true;
        assert_eq!(press(&mut app, KeyCode::Escape), (false, 0));
        assert!(!app.world().resource::<DifficultyOpen>().0);
        assert_eq!(press(&mut app, KeyCode::Escape), (false, 1));
    }

    #[test]
    fn a_question_over_the_screen_keeps_its_keys() {
        let mut app = keyed("question");
        app.world_mut().spawn(confirm::Question);
        for key in [KeyCode::Enter, KeyCode::Escape] {
            assert_eq!(press(&mut app, key), (false, 0));
        }
    }

    #[test]
    fn a_second_click_on_a_mission_does_what_play_does() {
        let mut app = keyed("double");
        app.init_resource::<Time<Real>>();
        let world = app.world_mut();
        world.resource_mut::<Picked>().mission = None;
        let play = PlayButton(["Play".into(), "Replay".into()]);
        // Counting its presses as Back's are.
        (world.spawn(play)).observe(|_: On<Activate>, mut left: ResMut<Left>| left.0 += 1);
        let mission = world.spawn(MissionChoice(0)).observe(choose_mission).id();
        for presses in [0, 1] {
            world.trigger(Activate { entity: mission });
            world.flush();
            assert_eq!(world.resource::<Picked>().mission, Some(0));
            assert_eq!(world.resource::<Left>().0, presses);
        }
    }

    #[test]
    fn a_complete_mission_is_replayed() {
        let button = PlayButton(["Play".into(), "Replay".into()]);
        assert_eq!([OPEN, COMPLETE].map(|s| button.says(s)), ["Play", "Replay"]);
    }

    #[test]
    fn the_missions_listed_are_those_not_locked_and_the_first_open_is_picked() {
        let c = campaign(4);
        let levels = vec![Id::from("medium")];
        let mut progress = Progress::beside(None, None, levels, &Id::from("medium"));
        progress.need(&c.id, 4);
        assert_eq!(
            (listed(&progress, &c), open(&progress, &c)),
            (vec![0], Some(0))
        );
        progress.completed(&c.id, 0);
        assert_eq!(
            (listed(&progress, &c), open(&progress, &c)),
            (vec![0, 1], Some(1))
        );
        progress.all_completed(&c.id);
        assert_eq!(
            (listed(&progress, &c), open(&progress, &c)),
            (vec![0, 1, 2, 3], None)
        );
    }

    #[test]
    fn the_complete_key_is_the_one_the_hotkey_files_bind() {
        let hotkey = |chord: &str, target: &str, command: &str| tgdata::Hotkey {
            chord: chord.to_string(),
            target: target.to_string(),
            command: Some(command.to_string()),
        };
        let hotkeys = [
            hotkey("alt-shift-a", "ChooseCampaign", "CampaignComplete"),
            hotkey("a", "game", "ActorCommand attack"),
        ];
        let chords = complete_chords(&hotkeys);
        assert_eq!(chords.len(), 1);
        assert!(chords[0].alt && chords[0].shift && !chords[0].ctrl);
        assert_eq!(chords[0].key, KeyCode::KeyA);
    }
}
