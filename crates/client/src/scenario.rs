//! The lobby's scenario map dialog: the maps to play, what the one picked
//! is, and the world rules to play it under, taken back to the lobby on
//! Load. It's described here, and drawn by [`modern`] or [`original`].

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use map::Brief;

use crate::components::{Control, ControlOf};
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

const LOAD: &str = "scenario.load";
const CANCEL: &str = "scenario.cancel";

/// The dialog while it's up, with what it has picked so far.
#[derive(Component)]
pub(crate) struct Picking {
    map: String,
    brief: Brief,
    /// The last map clicked, for a second click soon after to load it.
    clicked: ui::LastClick<String>,
}

impl Picking {
    /// Describes the map as the game does
    /// ([scenario-map-dialog#description-lines]).
    ///
    /// [scenario-map-dialog#description-lines]: ../../../docs/spec/scenario-map-dialog.toml
    fn shown(&self, game: &data::GameData) -> Shown {
        let brief = &self.brief;
        let strings = game.strings();
        let said = ui::said(&strings);
        let file = self.map.rsplit('/').next().unwrap_or(&self.map).to_string();
        let mut lines = vec![(said("staging_map_preview_file_name", "File"), file)];
        if let Some([w, h]) = brief.size.map(|size| size.map(|v| v as u32)) {
            let size = said("staging_map_preview_map_size_format_string|dd", "%dx%d");
            let size = crate::messages::filled(&size, &[&w.to_string(), &h.to_string()]);
            lines.push((said("staging_map_preview_map_size", "Size"), size));
        }
        let [least, most] = brief.described.count.map(|n| n.to_string());
        let count = match least == most {
            true => most,
            false => {
                let key = "staging_map_preview_num_req_kingdoms_format_string|dd";
                crate::messages::filled(&said(key, "%d-%d"), &[&least, &most])
            }
        };
        let sides = said("staging_map_preview_num_kingdoms_format_string", "Sides");
        lines.push((sides, count));
        lines.extend(game.saved_rules_shown(&brief.described.rules));
        let players = (brief.described.sides.iter())
            .filter_map(|id| brief.players.iter().find(|p| p.id == *id))
            .map(|player| PlayerLine {
                rgb: player.rgb,
                spaced: true,
                name: brief.title(player).to_string(),
            })
            .collect();
        Shown {
            title: brief.name.clone(),
            lines,
            players,
            story: brief.description.clone(),
        }
    }
}

/// On a control, the map it picks, by archive path.
#[derive(Component)]
struct MapPick(String);

/// On the control that loads what's picked.
#[derive(Component)]
struct Loads;

/// The dialog, until it's drawn.
type Undrawn = (With<Picking>, Without<Drawn>);

pub struct ScenarioPlugin;

impl Plugin for ScenarioPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                mark_picked,
                drawn::redraw::<Picking>.run_if(resource_changed::<Hud>),
                (modern::draw, modern::details)
                    .chain()
                    .run_if(resource_exists_and_equals(Hud::Modern)),
                (
                    original::draw,
                    original::details,
                    original::rules,
                    original::list,
                )
                    .chain()
                    .run_if(resource_exists_and_equals(Hud::Original)),
            )
                .chain()
                .after(rules::Describe)
                .before(rules::modern::Draw)
                .in_set(lobby::Draw)
                .run_if(in_state(Screen::Lobby)),
        );
    }
}

/// The maps to pick from, by the names they're listed under, in order, and
/// their archive paths. Of those with the same title, all but the last are
/// told apart by their files ([scenario-map-dialog#map-names]).
///
/// [scenario-map-dialog#map-names]: ../../../docs/spec/scenario-map-dialog.toml
fn listed(mut maps: Vec<(String, String)>) -> Vec<(String, String)> {
    maps.sort_by_cached_key(|(title, map)| (title.to_lowercase(), map.to_lowercase()));
    let titles: Vec<String> = maps.iter().map(|(title, _)| title.clone()).collect();
    for ((title, map), next) in maps.iter_mut().zip(titles.iter().skip(1)) {
        if title == next {
            *title = format!("{title} [{}]", data::map_title(map));
        }
    }
    maps
}

/// Puts the dialog up over the lobby, at the lobby's map and rules, or at
/// the first map where the lobby's is a random map or a saved game.
pub(crate) fn open(
    _: On<Activate>,
    mut commands: Commands,
    data: Res<Data>,
    lobby: Option<Res<Lobby>>,
    words: Res<confirm::Words>,
) {
    let mut briefs: BTreeMap<String, Brief> = (lobby::scenarios(&data).into_iter())
        .filter_map(|map| Some((map.clone(), Brief::load(&data.0, &map).ok()?)))
        .collect();
    let titled = briefs.iter().map(|(map, b)| (b.name.clone(), map.clone()));
    let maps = listed(titled.collect());
    let lobby = lobby
        .filter(|l| l.random().is_none() && l.saved().is_none() && briefs.contains_key(l.map()));
    let map = lobby.as_ref().map(|l| l.map().to_string());
    let Some(map) = map.or_else(|| Some(maps.first()?.1.clone())) else {
        warn!("there are no maps to offer");
        return;
    };
    let Some(brief) = briefs.remove(&map) else {
        return;
    };
    let rules = &brief.rules;
    let values = lobby.map_or_else(|| rules.values.clone(), |l| l.rules().clone());
    let choices = RuleChoices::new("scenario", values, rules.fixed.clone());
    let root = commands
        .spawn((
            confirm::Question,
            DespawnOnExit(Screen::Lobby),
            ui::scrim(layer::DIALOG),
            choices,
        ))
        .id();
    for (title, name) in maps {
        let id = format!("scenario.map.{}", slug(data::map_title(&name)));
        let control = (Control::new(id, title), ControlOf(root));
        let chosen = Chosen(name == map);
        (commands.spawn((control, chosen, MapPick(name)))).observe(pick_map);
    }
    commands.entity(root).insert(Picking {
        map,
        brief,
        clicked: default(),
    });
    let answer = |id: &str, words: String| (Control::new(id, words), ControlOf(root));
    let load_words = data.0.strings().or("staging_file_load_button", "Load");
    let accepts = Answer {
        accepts: true,
        ..default()
    };
    (commands.spawn((answer(LOAD, load_words), accepts, Loads))).observe(load);
    let cancels = Answer {
        cancels: true,
        ..default()
    };
    (commands.spawn((answer(CANCEL, words.cancel()), cancels))).observe(close);
}

/// Picks the map clicked, and loads it on a second click soon after.
fn pick_map(
    activate: On<Activate>,
    mut commands: Commands,
    picks: Query<&MapPick>,
    mut picking: Single<(&mut Picking, &mut RuleChoices)>,
    loads: Single<Entity, With<Loads>>,
    data: Res<Data>,
    time: Res<Time<Real>>,
) {
    let Ok(MapPick(map)) = picks.get(activate.entity) else {
        return;
    };
    let Ok(brief) = Brief::load(&data.0, map) else {
        return;
    };
    let (picking, choices) = &mut *picking;
    // The rules start again from what this map stores.
    choices.start(brief.rules.values.clone(), brief.rules.fixed.clone());
    picking.brief = brief;
    picking.map.clone_from(map);
    if picking.clicked.again(map.clone(), time.elapsed()) {
        commands.trigger(Activate { entity: *loads });
    }
}

/// Takes the picked map and rules back to the lobby, and the dialog down.
fn load(
    _: On<Activate>,
    mut commands: Commands,
    picking: Single<(Entity, &Picking, &RuleChoices)>,
    (data, asked): (Res<Data>, Res<Side>),
    (lobby, nickname): (Option<ResMut<Lobby>>, Res<crate::Nickname>),
    staged: Option<ResMut<Staged>>,
    world_rules: Res<WorldRules>,
) {
    let (root, picking, choices) = *picking;
    let rules = choices.settled(&world_rules);
    lobby::play(
        &mut commands,
        &data,
        (*asked, lobby),
        staged,
        (picking.map.clone(), None, None),
        (rules, &nickname.0),
    );
    commands.entity(root).despawn();
}

fn close(_: On<Activate>, mut commands: Commands, picking: Single<Entity, With<Picking>>) {
    commands.entity(*picking).despawn();
}

fn mark_picked(
    picking: Single<&Picking, Changed<Picking>>,
    mut maps: Query<(&MapPick, &mut Chosen)>,
) {
    for (pick, mut chosen) in &mut maps {
        chosen.set_if_neq(Chosen(pick.0 == picking.map));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_of_the_same_title_are_told_apart_by_their_files() {
        let map = |title: &str, file: &str| (title.to_string(), format!("Maps/{file}.RMP"));
        let maps = vec![
            map("Moscow", "moscow"),
            map("Berlin", "b"),
            map("Berlin", "a"),
            map("berlin", "c"),
        ];
        let names: Vec<String> = listed(maps).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["Berlin [a]", "Berlin", "berlin", "Moscow"]);
    }

    #[test]
    fn only_two_clicks_running_on_a_map_load_it() {
        let mut clicked = ui::LastClick::<String>::default();
        let now = std::time::Duration::ZERO;
        let mut click = |map: &str| clicked.again(map.into(), now);
        assert_eq!(
            ["a", "b", "a", "a"].map(&mut click),
            [false, false, false, true]
        );
    }
}
