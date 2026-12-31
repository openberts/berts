//! The lobby's Random Map dialog: the random map types, the size and
//! sliders of the one picked, what it makes, and the world rules to play it
//! under, settled and taken back to the lobby on OK. It's described here,
//! and drawn by [`modern`] or [`original`].

use std::collections::BTreeMap;

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};
use data::{Id, Name, RandomMapSetup};
use map::{Brief, RandomMap, Sliders, group_scale, slider_step};

use crate::components::{Control, ControlOf, Level};
use crate::confirm::Answer;
use crate::drawn::{self, Drawn};
use crate::hud::Hud;
use crate::lan::Staged;
use crate::lobby::{self, Lobby};
use crate::rules::{self, RuleChoices, WorldRules};
use crate::saves::{PlayerLine, Shown};
use crate::ui::{self, Chosen, layer, slug};
use crate::{Data, Screen, Side, confirm};

mod modern;
mod original;

const OK: &str = "random.ok";
const CANCEL: &str = "random.cancel";
const SIZE: &str = "random.size";

/// What the dialog's words are, as the game has them.
#[derive(Resource)]
pub struct Words {
    button: String,
    types: String,
    description: String,
    terrain: String,
    world_rules: String,
    map_size: String,
    size: String,
    sides: String,
    recommended: String,
}

impl Words {
    pub fn of(strings: &data::Strings) -> Self {
        let said = ui::said(strings);
        Words {
            button: said("staging_RMCButton_Client_View_text", "Random Map"),
            types: said("random_map_dialog_Child_text", "Types"),
            description: said("random_map_dialog_Child_text_2", "Description"),
            terrain: said("random_map_dialog_Child_text_3", "Terrain"),
            world_rules: said("random_map_dialog_Child_text_5", "World Rules"),
            map_size: said(
                "random_map_dialog_MapSizePanel_MapSizeLabel_Label_text",
                "Map Size",
            ),
            size: said("staging_map_preview_map_size", "Size"),
            sides: said("staging_map_preview_num_kingdoms_format_string", "Sides"),
            recommended: said("staging_map_preview_recommended", "%s Recommended"),
        }
    }

    /// What the lobby's button that opens the dialog says.
    pub(crate) fn button(&self) -> String {
        self.button.clone()
    }

    /// The sides `size` is recommended for, e.g. "2-4 Recommended".
    pub(crate) fn recommended(&self, (low, high): (u32, u32)) -> String {
        let range = match low == high {
            true => low.to_string(),
            false => format!("{low}-{high}"),
        };
        self.recommended.replace("%s", &range)
    }
}

words_default!(Words);

/// The random map setups, in the order the game reads them.
#[derive(Resource)]
pub(crate) struct Setups(pub(crate) Vec<RandomMapSetup>);

impl Setups {
    fn find(&self, id: &Id) -> Option<&RandomMapSetup> {
        self.0.iter().find(|s| s.id == *id)
    }

    /// Those the dialog lists, by name ([random-map-dialog#types-list]).
    ///
    /// [random-map-dialog#types-list]: ../../../docs/spec/random-map-dialog.toml
    fn listed(&self) -> Vec<&RandomMapSetup> {
        let mut listed: Vec<_> = self.0.iter().filter(|s| s.listed).collect();
        listed.sort_by_cached_key(|s| s.name.to_lowercase());
        listed
    }

    /// The sides the size of `random` is recommended for.
    pub(crate) fn recommended(&self, random: &RandomMap) -> Option<(u32, u32)> {
        let setup = self.find(&random.setup)?;
        let size = setup
            .sizes
            .iter()
            .find(|z| [z.width, z.height] == random.size);
        size.map(|z| z.recommended)
    }
}

/// Each setup's settings as the dialog last settled them, which the
/// player's options keep.
#[derive(Resource, Debug, Default, Clone, PartialEq)]
pub(crate) struct Remembered {
    setups: BTreeMap<Id, Sliders>,
}

impl Remembered {
    /// What's offered for `setup`: what was last settled for it, unless
    /// it has changed since.
    fn offered(&self, setup: &RandomMapSetup) -> Sliders {
        (self.setups.get(&setup.id))
            .filter(|s| s.fit(setup))
            .cloned()
            .unwrap_or_else(|| Sliders::middle(setup))
    }

    /// As the options keep it.
    pub(crate) fn kept(&self) -> crate::saved::RandomMaps {
        let round = |v: f32| (f64::from(v) * 10_000.0).round() / 10_000.0;
        let setups = (self.setups.iter())
            .map(|(id, s)| {
                let kept = crate::saved::RandomMapKept {
                    size: s.size.map(round),
                    terrain: s.terrain.iter().map(|&v| round(v)).collect(),
                    groups: (s.groups.iter())
                        .map(|(g, &v)| (g.to_string(), round(v)))
                        .collect(),
                };
                (id.to_string(), kept)
            })
            .collect();
        crate::saved::RandomMaps { setups }
    }

    /// Starts as `kept` has it; what no longer fits its setup is passed
    /// over as it's offered.
    pub(crate) fn take(&mut self, kept: &crate::saved::RandomMaps) {
        self.setups = (kept.setups.iter())
            .map(|(id, k)| {
                let sliders = Sliders {
                    size: k.size.map(|v| v as f32),
                    terrain: k.terrain.iter().map(|&v| v as f32).collect(),
                    groups: (k.groups.iter())
                        .map(|(g, &v)| (Name::from(g.as_str()), v as f32))
                        .collect(),
                };
                (Id::from(id.as_str()), sliders)
            })
            .collect();
    }
}

/// The dialog while it's up, with what it has picked so far.
#[derive(Component)]
pub(crate) struct Rolling {
    setup: Id,
    sliders: Sliders,
    /// Whether the list of sizes is open.
    sizes_open: bool,
    /// Counts each time a type's settings are taken up, for the sliders to
    /// be described afresh only then, so as not to take one from under the
    /// person using it.
    started: u32,
    /// The last type clicked, for a second click soon after to accept it.
    clicked: ui::LastClick<Id>,
}

/// The type picked and its size in whole metres, which what's said of it
/// goes by.
type Picked = (Id, [u32; 2]);

impl Rolling {
    fn picked(&self) -> Picked {
        (self.setup.clone(), self.sliders.size.map(|v| v as u32))
    }

    /// Describes the type picked, at the size chosen
    /// ([random-map-dialog#description-pane]).
    ///
    /// [random-map-dialog#description-pane]: ../../../docs/spec/random-map-dialog.toml
    fn shown(&self, game: &data::GameData, setups: &Setups, words: &Words) -> Option<Shown> {
        let setup = setups.find(&self.setup)?;
        let size = self.sliders.size;
        let [w, h] = size.map(|v| v as u32);
        let mut lines = vec![(words.size.clone(), format!("{w}x{h}"))];
        let sized = setup.sizes.iter().find(|z| [z.width, z.height] == size);
        if let Some(sized) = sized {
            lines.push((words.sides.clone(), words.recommended(sized.recommended)));
        }
        lines.extend(game.setup_rules_shown(setup));
        let brief = Brief::random(game, &setup.id).ok();
        let players = (brief.iter().flat_map(|b| b.sides()))
            .filter(|player| player.playable)
            .map(|player| PlayerLine {
                rgb: player.rgb,
                spaced: true,
                name: player.name.clone(),
            })
            .collect();
        Some(Shown {
            title: setup.name.clone(),
            lines,
            players,
            story: setup.description.clone(),
        })
    }
}

/// On a control, the type it picks, by its setup's id.
#[derive(Component)]
struct TypePick(Id);

/// On a control, the size it picks, in metres.
#[derive(Component)]
struct SizePick([f32; 2]);

/// On the control that opens the list of sizes.
#[derive(Component)]
struct SizeOpener;

/// On the control that accepts what's picked.
#[derive(Component)]
struct Accepts;

/// On a control, what of the type picked it slides.
#[derive(Component, Clone, PartialEq, Debug)]
enum Slides {
    /// A terrain entry, by its place in the setup.
    Terrain(usize),
    /// A group, as the setup writes it.
    Group(Name),
}

/// On what's drawn of the list of sizes or opens it, for a press anywhere
/// else to close it.
#[derive(Component, Clone)]
struct InSizes;

/// The dialog, until it's drawn.
type Undrawn = (With<Rolling>, Without<Drawn>);

pub struct RandomMapPlugin;

impl Plugin for RandomMapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Remembered>()
            .add_systems(OnEnter(Screen::Lobby), read_setups)
            .add_systems(
                PreUpdate,
                escape_sizes
                    .after(bevy::input::InputSystems)
                    .before(confirm::Answers),
            )
            .add_systems(
                Update,
                (
                    (close_sizes, offer_sliders, offer_sizes, tell).chain(),
                    drawn::redraw::<Rolling>.run_if(resource_changed::<Hud>),
                    (modern::draw, modern::details, modern::size, modern::sliders)
                        .chain()
                        .run_if(resource_exists_and_equals(Hud::Modern)),
                    (
                        original::draw,
                        original::details,
                        original::sliders,
                        original::sizes,
                    )
                        .chain()
                        .run_if(resource_exists_and_equals(Hud::Original)),
                )
                    .chain()
                    .after(rules::Describe)
                    .before(rules::Draw)
                    .in_set(lobby::Draw)
                    .run_if(in_state(Screen::Lobby)),
            );
    }
}

fn read_setups(mut commands: Commands, data: Res<Data>, setups: Option<Res<Setups>>) {
    if setups.is_none() {
        commands.insert_resource(Setups(data.0.random_map_setups()));
    }
}

/// The world rules a setup starts from, and those it doesn't offer.
fn setup_rules(data: &Data, setup: &Id) -> (data::RuleValues, Vec<Id>) {
    match Brief::random(&data.0, setup) {
        Ok(b) => (b.rules.values, b.rules.fixed),
        Err(_) => Default::default(),
    }
}

/// Puts the dialog up over the lobby, on the lobby's random map type if
/// it's one listed, else the first.
#[allow(clippy::too_many_arguments)]
pub(crate) fn open(
    _: On<Activate>,
    mut commands: Commands,
    data: Res<Data>,
    lobby: Option<Res<Lobby>>,
    setups: Res<Setups>,
    remembered: Res<Remembered>,
    words: Res<confirm::Words>,
) {
    let playing = (lobby.as_ref())
        .and_then(|l| l.random())
        .and_then(|r| setups.find(&r.setup))
        .filter(|s| s.listed);
    let Some(setup) = playing.or_else(|| setups.listed().first().copied()) else {
        warn!("there are no random map types to offer");
        return;
    };
    // Never what was picked before, even for the lobby's own type.
    let (values, fixed) = setup_rules(&data, &setup.id);
    let choices = RuleChoices::new("random", values, fixed);
    let root = commands
        .spawn((
            confirm::Question,
            DespawnOnExit(Screen::Lobby),
            ui::scrim(layer::DIALOG),
            choices,
        ))
        .id();
    for listed in setups.listed() {
        let id = format!("random.type.{}", slug(listed.id.as_str()));
        let control = (Control::new(id, listed.name.clone()), ControlOf(root));
        let chosen = Chosen(listed.id == setup.id);
        (commands.spawn((control, chosen, TypePick(listed.id.clone())))).observe(pick_type);
    }
    let sliders = remembered.offered(setup);
    let size = (
        Control::new(SIZE, size_words(sliders.size)),
        ControlOf(root),
    );
    commands.spawn((size, SizeOpener)).observe(open_sizes);
    let answer = |id: &str, words: String| (Control::new(id, words), ControlOf(root));
    let accepts = Answer {
        accepts: true,
        ..default()
    };
    (commands.spawn((answer(OK, words.ok.clone()), accepts, Accepts))).observe(confirm);
    let cancels = Answer {
        cancels: true,
        ..default()
    };
    (commands.spawn((answer(CANCEL, words.cancel()), cancels))).observe(close);
    commands.entity(root).insert(Rolling {
        setup: setup.id.clone(),
        sliders,
        sizes_open: false,
        started: 0,
        clicked: default(),
    });
}

/// Picks the type clicked, the one already picked included, taking up its
/// settings afresh, and accepts it on a second click soon after
/// ([random-map-dialog#type-chosen]).
///
/// [random-map-dialog#type-chosen]: ../../../docs/spec/random-map-dialog.toml
fn pick_type(
    activate: On<Activate>,
    mut commands: Commands,
    picks: Query<&TypePick>,
    mut rolling: Single<(&mut Rolling, &mut RuleChoices)>,
    accepts: Single<Entity, With<Accepts>>,
    (data, setups, remembered): (Res<Data>, Res<Setups>, Res<Remembered>),
    time: Res<Time<Real>>,
) {
    let Ok(TypePick(id)) = picks.get(activate.entity) else {
        return;
    };
    let Some(setup) = setups.find(id) else {
        return;
    };
    let (rolling, choices) = &mut *rolling;
    rolling.setup = id.clone();
    rolling.sliders = remembered.offered(setup);
    rolling.sizes_open = false;
    rolling.started += 1;
    // The rules start again from what this type sets.
    let (values, fixed) = setup_rules(&data, id);
    choices.start(values, fixed);
    if rolling.clicked.again(id.clone(), time.elapsed()) {
        commands.trigger(Activate { entity: *accepts });
    }
}

fn open_sizes(_: On<Activate>, mut rolling: Single<&mut Rolling>) {
    rolling.sizes_open = !rolling.sizes_open;
}

fn pick_size(activate: On<Activate>, picks: Query<&SizePick>, mut rolling: Single<&mut Rolling>) {
    if let Ok(SizePick(size)) = picks.get(activate.entity) {
        rolling.sliders.size = *size;
        rolling.sizes_open = false;
    }
}

/// The value a slider moved to `share` of the way along gives, for a
/// range shown `scale` times as big, in its steps: whole ones where
/// `whole`, so a whole number of them fills it.
fn slid([low, high]: [f32; 2], scale: f32, whole: bool, share: f32) -> f32 {
    let span = (high - low) * scale;
    if span <= 0.0 {
        return low;
    }
    let step = slider_step(span, whole);
    let along = (share.clamp(0.0, 1.0) * span / step).round() * step;
    low + along.min(span) / scale
}

/// How far along `range` `value` is.
fn share([low, high]: [f32; 2], value: f32) -> f32 {
    match high > low {
        true => ((value - low) / (high - low)).clamp(0.0, 1.0),
        false => 0.0,
    }
}

/// Sets the value a terrain or group slider's moved to, in its steps.
fn slide(
    change: On<ValueChange<f32>>,
    sliders: Query<&Slides>,
    setups: Res<Setups>,
    mut rolling: Single<&mut Rolling>,
) {
    let (Ok(slides), Some(setup)) = (sliders.get(change.source), setups.find(&rolling.setup))
    else {
        return;
    };
    match slides {
        &Slides::Terrain(i) => {
            if let Some(brush) = setup.brushes.get(i) {
                rolling.sliders.terrain[i] = slid(brush.range, 1.0, false, change.value);
            }
        }
        Slides::Group(id) => {
            if let Some(g) = setup.groups.iter().find(|g| g.setting == *id) {
                let scale = group_scale(setup, g.area_factor, rolling.sliders.size[0]);
                let value = slid(g.range, scale, true, change.value);
                rolling.sliders.groups.insert(id.clone(), value);
            }
        }
    }
}

/// Where a slider is with the settings at `sliders`: a group's says how many
/// that places, and a terrain's nothing
/// ([random-map-dialog#object-sliders]).
///
/// [random-map-dialog#object-sliders]: ../../../docs/spec/random-map-dialog.toml
fn level(slides: &Slides, setup: &RandomMapSetup, sliders: &Sliders) -> Level {
    let mut words = String::new();
    let (range, value) = match slides {
        &Slides::Terrain(i) => (
            setup.brushes.get(i).map(|b| b.range),
            sliders.terrain.get(i),
        ),
        Slides::Group(id) => {
            let group = setup.groups.iter().find(|g| g.setting == *id);
            if let (Some(g), Some(value)) = (group, sliders.groups.get(id)) {
                let scale = group_scale(setup, g.area_factor, sliders.size[0]);
                words = (value * scale).round().to_string();
            }
            (group.map(|g| g.range), sliders.groups.get(id))
        }
    };
    let share = match (range, value) {
        (Some(range), Some(&value)) => share(range, value),
        _ => 0.0,
    };
    Level { share, words }
}

/// Describes a slider for each terrain entry and group the type offers, in
/// place of the last type's.
fn offer_sliders(
    mut commands: Commands,
    rolling: Single<(Entity, &Rolling), Changed<Rolling>>,
    last: Query<Entity, With<Slides>>,
    (data, setups): (Res<Data>, Res<Setups>),
    mut offered: Local<Option<(Entity, u32)>>,
) {
    let (dialog, rolling) = *rolling;
    let now = Some((dialog, rolling.started));
    if *offered == now {
        return;
    }
    *offered = now;
    for slider in &last {
        commands.entity(slider).despawn();
    }
    let Some(setup) = setups.find(&rolling.setup) else {
        return;
    };
    let mut offer = |id: String, name: String, slides: Slides, locked: bool| {
        let level = level(&slides, setup, &rolling.sliders);
        let control = (Control::new(id, name), ControlOf(dialog), slides, level);
        let mut control = commands.spawn(control);
        control.observe(slide);
        if locked {
            control.insert(InteractionDisabled);
        }
    };
    let terrains = data.0.painted_terrains();
    // Numbered as they're shown, from 1.
    let shown = setup.brushes.iter().enumerate().filter(|(_, b)| b.shown);
    for (n, (i, brush)) in shown.enumerate() {
        let name = (terrains.get(&brush.terrain))
            .map_or_else(|| brush.terrain.to_string(), |t| t.name.clone());
        let id = format!("random.terrain.{}", n + 1);
        offer(id, name, Slides::Terrain(i), brush.locked);
    }
    // Doodad groups, then actor groups, each once.
    let mut groups: Vec<_> = setup.groups.iter().filter(|g| g.shown).collect();
    groups.sort_by_key(|g| g.actor);
    groups.dedup_by(|a, b| a.setting == b.setting);
    for g in groups {
        let id = format!("random.group.{}", slug(g.setting.as_str()));
        let slides = Slides::Group(g.setting.clone());
        offer(id, g.name.clone(), slides, g.locked);
    }
}

/// Describes the sizes the type can be, in order as text, while their list's
/// open ([random-map-dialog#size-dropdown]).
///
/// [random-map-dialog#size-dropdown]: ../../../docs/spec/random-map-dialog.toml
fn offer_sizes(
    mut commands: Commands,
    rolling: Single<(Entity, &Rolling), Changed<Rolling>>,
    last: Query<Entity, With<SizePick>>,
    setups: Res<Setups>,
) {
    for size in &last {
        commands.entity(size).despawn();
    }
    let (dialog, rolling) = *rolling;
    let setup = setups.find(&rolling.setup).filter(|_| rolling.sizes_open);
    let sizes = setup.iter().flat_map(|s| &s.sizes);
    let mut sizes: Vec<_> = sizes.map(|z| [z.width, z.height]).collect();
    sizes.sort_by_cached_key(|&size| size_words(size));
    for size in sizes {
        let [w, h] = size.map(|v| v as u32);
        let id = format!("{SIZE}.{w}x{h}");
        let control = (Control::new(id, size_words(size)), ControlOf(dialog));
        let chosen = Chosen(rolling.sliders.size == size);
        (commands.spawn((control, chosen, SizePick(size)))).observe(pick_size);
    }
}

/// Keeps each control as what's chosen has it.
fn tell(
    rolling: Single<&Rolling, Changed<Rolling>>,
    setups: Res<Setups>,
    mut types: Query<(&TypePick, &mut Chosen)>,
    mut size: Query<&mut Control, With<SizeOpener>>,
    mut sliders: Query<(&Slides, &mut Level)>,
) {
    for (pick, mut chosen) in &mut types {
        chosen.set_if_neq(Chosen(pick.0 == rolling.setup));
    }
    let words = size_words(rolling.sliders.size);
    for mut control in &mut size {
        if control.words != words {
            control.words.clone_from(&words);
        }
    }
    let Some(setup) = setups.find(&rolling.setup) else {
        return;
    };
    for (slides, mut at) in &mut sliders {
        at.set_if_neq(level(slides, setup, &rolling.sliders));
    }
}

/// Closes the list of sizes on the cancel key, which then does nothing else
/// ([random-map-dialog#ok-and-cancel]).
///
/// [random-map-dialog#ok-and-cancel]: ../../../docs/spec/random-map-dialog.toml
fn escape_sizes(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    chords: Res<confirm::Keys>,
    mut rolling: Single<&mut Rolling>,
) {
    if rolling.sizes_open && confirm::take_cancel(&mut keys, &chords) {
        rolling.sizes_open = false;
    }
}

/// Closes the list of sizes on a press anywhere but on it or on what opens
/// it.
fn close_sizes(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut rolling: Single<&mut Rolling>,
    list: Query<&Hovered, With<InSizes>>,
) {
    let pressed = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if pressed && rolling.sizes_open && !list.iter().any(|h| h.get()) {
        rolling.sizes_open = false;
    }
}

/// Settles what's chosen, keeps it for next time, and takes it back to the
/// lobby, and the dialog down.
#[allow(clippy::too_many_arguments)]
fn confirm(
    _: On<Activate>,
    mut commands: Commands,
    rolling: Single<(Entity, &Rolling, &RuleChoices)>,
    (data, asked, setups): (Res<Data>, Res<Side>, Res<Setups>),
    mut remembered: ResMut<Remembered>,
    (lobby, nickname): (Option<ResMut<Lobby>>, Res<crate::Nickname>),
    staged: Option<ResMut<Staged>>,
    world_rules: Res<WorldRules>,
) {
    let (root, rolling, choices) = *rolling;
    let Some(setup) = setups.find(&rolling.setup) else {
        return;
    };
    // The values not offered are this machine's own draw, not the match's.
    let mut numbers = crate::random::Random::of_launch();
    let random = RandomMap::settle(setup, &rolling.sliders, || numbers.next());
    (remembered.setups).insert(setup.id.clone(), random.sliders());
    let rules = choices.settled(&world_rules);
    let map = (setup.name.clone(), Some(random), None);
    let chosen = (rules, nickname.0.as_str());
    lobby::play(&mut commands, &data, (*asked, lobby), staged, map, chosen);
    commands.entity(root).despawn();
}

fn close(_: On<Activate>, mut commands: Commands, rolling: Single<Entity, With<Rolling>>) {
    commands.entity(*rolling).despawn();
}

/// The size as "W x H", in whole metres.
fn size_words([w, h]: [f32; 2]) -> String {
    format!("{} x {}", w as u32, h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terrain_slider_steps_in_tenths_or_wholes_of_its_range() {
        assert_eq!(slid([0.0, 20.0], 1.0, false, 0.26), 5.0);
        assert_eq!(slid([0.0, 20.0], 1.0, false, 1.0), 20.0);
        assert!((slid([0.2, 0.8], 1.0, false, 0.5) - 0.5).abs() < 1e-6);
        assert_eq!(slid([3.0, 3.0], 1.0, false, 0.7), 3.0);
    }

    #[test]
    fn a_group_slider_steps_in_wholes_of_its_scaled_range() {
        // Shown twice as big, 0 to 10 spans 20, so a step is half a value.
        assert_eq!(slid([0.0, 10.0], 2.0, true, 0.33), 3.5);
        assert_eq!(slid([0.0, 10.0], 2.0, true, 1.0), 10.0);
    }

    #[test]
    fn sides_recommended_are_a_range_or_one_number() {
        let words = Words::default();
        assert_eq!(words.recommended((2, 4)), "2-4 Recommended");
        assert_eq!(words.recommended((4, 4)), "4 Recommended");
    }

    #[test]
    fn settings_remembered_are_kept_and_taken_back() {
        let sliders = Sliders {
            size: [384.0, 384.0],
            terrain: vec![1.5, 0.3, 7.0],
            groups: BTreeMap::from([(Name::from("trees"), 4.5)]),
        };
        let remembered = Remembered {
            setups: BTreeMap::from([(Id::from("rmc_france"), sliders)]),
        };
        let text = toml::to_string(&remembered.kept()).unwrap();
        // Written as they read, not as single precision widens them.
        assert!(text.contains("terrain = [1.5, 0.3, 7.0]"), "{text}");
        let mut taken = Remembered::default();
        taken.take(&toml::from_str(&text).unwrap());
        assert_eq!(taken, remembered);
    }

    /// The dialog on a setup with one terrain slider, over `range`.
    fn rolling(range: [f32; 2]) -> (RandomMapSetup, Rolling) {
        let setup = RandomMapSetup {
            id: "rmc_test".into(),
            name: "Test".into(),
            description: String::new(),
            listed: true,
            biome: None,
            reference_size: 320.0,
            sizes: Vec::new(),
            suns: Vec::new(),
            weathers: Vec::new(),
            max_water: None,
            max_mountain: None,
            balanced: true,
            team_distance: 0.0,
            noise: Vec::new(),
            rules: Vec::new(),
            brushes: vec![data::TerrainBrush {
                kind: data::BrushKind::Blob,
                terrain: "grass".into(),
                range,
                shown: true,
                locked: false,
                override_same: false,
                first_variation_only: false,
                attach: Vec::new(),
                attach_range: 0.0,
                blob: data::BlobShape {
                    size: [0.0; 2],
                    consistency: 0.0,
                    proximity: 0.0,
                    fuzzy: 0.0,
                    bias: None,
                    bias_factor: 0.0,
                    micro: None,
                },
                streak: data::StreakShape {
                    count: [0; 2],
                    length: [0.0; 2],
                    width: [0.0; 2],
                    angle: [0.0; 2],
                },
            }],
            kingdoms: Vec::new(),
            groups: Vec::new(),
            teams: Vec::new(),
            heroes: data::RandomMapHeroes {
                min: 0,
                max: 0,
                shown: false,
            },
        };
        let rolling = Rolling {
            setup: setup.id.clone(),
            sliders: Sliders::middle(&setup),
            sizes_open: true,
            started: 0,
            clicked: default(),
        };
        (setup, rolling)
    }

    #[test]
    fn a_slider_moved_goes_to_its_nearest_step() {
        let (setup, rolling) = rolling([10.0, 20.0]);
        let grass = Slides::Terrain(0);
        assert_eq!(level(&grass, &setup, &rolling.sliders).share, 0.5);
        let mut world = World::new();
        let dialog = world.spawn(rolling).id();
        let source = world.spawn(grass.clone()).observe(slide).id();
        world.insert_resource(Setups(vec![setup.clone()]));
        world.trigger(ValueChange {
            source,
            value: 0.77f32,
            is_final: true,
        });
        world.flush();
        let sliders = &world.get::<Rolling>(dialog).unwrap().sliders;
        assert_eq!(sliders.terrain, [18.0]);
        assert_eq!(level(&grass, &setup, sliders).share, 0.8);
    }

    #[test]
    fn a_press_off_the_list_of_sizes_closes_it() {
        let mut app = App::new();
        app.add_systems(Update, close_sizes);
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        app.insert_resource(mouse);
        let world = app.world_mut();
        let dialog = world.spawn(rolling([0.0, 1.0]).1).id();
        let list = world.spawn((InSizes, Hovered(true))).id();
        let open = |app: &App| app.world().get::<Rolling>(dialog).unwrap().sizes_open;
        app.update();
        assert!(open(&app));
        app.world_mut().entity_mut(list).insert(Hovered(false));
        app.update();
        assert!(!open(&app));
    }

    #[test]
    fn the_cancel_key_closes_the_list_of_sizes_and_nothing_else() {
        let mut app = App::new();
        app.init_resource::<confirm::Keys>()
            .add_systems(Update, escape_sizes);
        let world = app.world_mut();
        let dialog = world.spawn(rolling([0.0, 1.0]).1).id();
        let open = |app: &App| app.world().get::<Rolling>(dialog).unwrap().sizes_open;
        let press = |app: &mut App| {
            let mut keys = ButtonInput::default();
            keys.press(KeyCode::Escape);
            app.insert_resource(keys);
            app.update();
            let keys = app.world().resource::<ButtonInput<KeyCode>>();
            keys.just_pressed(KeyCode::Escape)
        };
        assert!(!press(&mut app), "the list takes the key");
        assert!(!open(&app));
        assert!(press(&mut app), "left for the dialog");
    }

    #[test]
    fn types_are_listed_by_name() {
        let named = |name: &str| RandomMapSetup {
            name: name.into(),
            ..rolling([0.0, 1.0]).0
        };
        let hidden = RandomMapSetup {
            listed: false,
            ..named("Arctic")
        };
        let setups = Setups(vec![named("Midlands"), hidden, named("Barrens")]);
        let names: Vec<_> = setups.listed().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Barrens", "Midlands"]);
    }
}
