//! The lobby of a custom game: pick a map, how its sides are teamed up, and
//! the side you play on it, or watch, and the computer plays every other
//! side.

mod again;
mod listed;
mod modern;
mod original;

pub(crate) use modern::button;
pub(crate) use original::has_background;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use bevy::image::CompressedImageFormatSupport;
use bevy::picking::events::PointerDragDrop;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use data::{Handicap, Id, Nation, RuleValues, Sai};
use map::{Brief, Player, RandomMap};

use crate::hud::Hud;
use crate::lan::Staged;
use crate::last_launch::{Launches, Start, hand_out, in_side_order};
use crate::loading::Pending;
use crate::menu::{MenuPage, open};
use crate::presets::Preset;
use crate::saves::game_menu::UserFolder;
use crate::ui::GLYPH_DIR;
use crate::ui::Shown;
use crate::{Data, Screen, Seed, Side, confirm};

/// What the sides on no team are listed under, with teams or without any.
const NO_TEAM: &str = "No team";
const FREE_FOR_ALL: &str = "Free For All";

/// Who plays a side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Person,
    Computer,
}

/// Who plays each side of a match, by player id, in side order.
#[derive(Resource, Debug, Clone, PartialEq)]
pub struct Lineup(pub Vec<(u32, Control)>);

impl Lineup {
    /// A person at the `person` player's side, if any, and the computer at
    /// the rest.
    pub fn new(players: &[Player], person: Option<u32>) -> Lineup {
        let mut lineup = Lineup(
            map::sides(players)
                .map(|p| (p.id, Control::Computer))
                .collect(),
        );
        lineup.seat(person);
        lineup
    }

    /// The player the person plays; none while they watch.
    pub fn person(&self) -> Option<u32> {
        self.0
            .iter()
            .find(|(_, c)| *c == Control::Person)
            .map(|&(p, _)| p)
    }

    /// Moves the person to `player`'s side, or out to watch where it isn't
    /// one, the computer taking over the side they leave.
    pub fn seat(&mut self, player: Option<u32>) {
        for (p, control) in &mut self.0 {
            *control = match Some(*p) == player {
                true => Control::Person,
                false => Control::Computer,
            };
        }
    }
}

/// The profile each computer player of a match plays by, by player id.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct Computers(pub BTreeMap<u32, Id>);

/// The player a person plays unless they choose another: the side asked for
/// on the command line, else the first a person may play; none for side 0.
pub fn default_person(players: &[Player], asked: Side) -> Option<u32> {
    let mut sides = map::sides(players);
    let side = match asked.0 {
        // Nobody's: computer players play every side.
        Some(0) => None,
        Some(n) => sides.nth(n - 1),
        None => sides.find(|p| p.playable),
    };
    side.map(|p| p.id)
}

/// The player a person named `name` plays in a saved game: the side its
/// player list marks as played here, else the one it lists under their
/// name, none for one listed with no side, else the first a person may
/// play ([saved-games#load-who-plays]).
///
/// [saved-games#load-who-plays]: ../../../docs/spec/saved-games.toml
pub fn saved_person(brief: &Brief, name: &str) -> Option<u32> {
    match (brief.local, saved_side(brief, name)) {
        (Some(local), _) => Some(local),
        (None, Some(side)) => side,
        (None, None) => default_person(&brief.players, Side(None)),
    }
}

/// The side a saved game lists for the player named `name`, exactly as
/// it's spelled: none for one it lists with no side; nothing for one it
/// doesn't list.
fn saved_side(brief: &Brief, name: &str) -> Option<Option<u32>> {
    brief
        .named
        .iter()
        .find(|(n, _)| n == name)
        .map(|&(_, side)| side)
}

/// The sides a match with no lobby gives computer players: every side but
/// the `person`'s.
pub fn computer_sides(players: &[Player], person: Option<u32>) -> BTreeMap<u32, Option<Id>> {
    map::sides(players)
        .filter(|p| Some(p.id) != person)
        .map(|p| (p.id, None))
        .collect()
}

/// The game's question before leaving the lobby.
#[derive(Resource)]
pub struct Leaving(String);

impl Leaving {
    pub fn of(strings: &data::Strings) -> Self {
        let question = strings.get("ui_staging_confirm_exit");
        Leaving(question.map_or("Exit Staging?", String::as_str).to_string())
    }
}

/// What the Teams dropdown calls the setups it can't write as counts.
#[derive(Resource, Default)]
pub struct TeamLabels(pub crate::presets::Labels);

impl TeamLabels {
    pub fn of(strings: &data::Strings) -> Self {
        let words = crate::presets::Labels::default();
        let said = |key: &str, or: String| strings.get(key).cloned().unwrap_or(or);
        TeamLabels(crate::presets::Labels {
            custom: said("team_format_custom", words.custom),
            free_for_all: said("team_management_ffa_label", words.free_for_all),
        })
    }
}

/// The nations sides can play as.
#[derive(Resource)]
pub struct Nations(pub Vec<Nation>);

/// The computer player profiles, those the lobby offers among them.
#[derive(Resource)]
pub struct Sais(pub Vec<Sai>);

impl Sais {
    fn find(&self, id: &Id) -> Option<&Sai> {
        self.0.iter().find(|s| s.id == *id)
    }

    /// Those the lobby offers.
    fn offered(&self) -> impl Iterator<Item = &Sai> {
        self.0.iter().filter(|s| s.public)
    }
}

/// The flags the lobby shows for the nations, by id, and for a nation left
/// to chance.
#[derive(Resource)]
struct Flags {
    nations: HashMap<Id, Handle<Image>>,
    random: Option<Handle<Image>>,
}

impl Flags {
    fn of(&self, nation: Option<&str>) -> Option<Handle<Image>> {
        match nation {
            Some(n) => self.nations.get(&Id::from(n)).cloned(),
            None => self.random.clone(),
        }
    }
}

/// The handicaps the lobby offers the computer's sides, with their icons
/// by id once the lobby has been shown.
#[derive(Resource)]
pub struct Handicaps {
    pub all: Vec<Handicap>,
    icons: HashMap<Id, Handle<Image>>,
}

impl Handicaps {
    pub fn new(all: Vec<Handicap>) -> Handicaps {
        Handicaps {
            all,
            icons: HashMap::new(),
        }
    }

    fn find(&self, id: &Id) -> Option<&Handicap> {
        self.all.iter().find(|h| h.id == *id)
    }

    /// The one a side has: the one `chosen` for it, else the map's, else
    /// the one that changes nothing, as having none doesn't either.
    fn of(&self, chosen: Option<&Id>, map: Option<&Id>) -> Option<&Handicap> {
        (chosen.or(map).and_then(|id| self.find(id)))
            .or_else(|| self.all.iter().find(|h| h.property.is_none()))
            .or(self.all.first())
    }

    fn shown(&self, handicap: &Handicap) -> Shown {
        let icon = self.icons.get(&handicap.id).cloned();
        let words = match (&icon, &handicap.name) {
            (Some(_), _) => String::new(),
            (None, Some(name)) => name.clone(),
            (None, None) => handicap.id.to_string(),
        };
        Shown {
            icon,
            words,
            hint: Some(handicap.description.clone()).filter(|d| !d.is_empty()),
            ink: None,
        }
    }
}

/// The handicaps chosen for the sides the computer plays, by player id; the
/// lobby offers none for the person's.
fn computer_handicaps(
    players: &[Player],
    person: Option<u32>,
    chosen: &BTreeMap<u32, Id>,
) -> BTreeMap<u32, Id> {
    let lineup = Lineup::new(players, person);
    (lineup.0.into_iter())
        .filter(|&(_, control)| control == Control::Computer)
        .filter_map(|(p, _)| Some((p, chosen.get(&p)?.clone())))
        .collect()
}

/// Which of the lobby's lists is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    Nothing,
    Presets,
    /// The nations for this player's side.
    Nations(u32),
    /// The factions for this player's side.
    Factions(u32),
    /// The handicaps for this player's side.
    Handicaps(u32),
    /// The computer player profiles for this player's side.
    Computers(u32),
}

/// What the lobby has chosen.
#[derive(Resource)]
pub struct Lobby {
    /// The map's archive path, a random map's name, or a saved game's path
    /// in the user folder.
    map: String,
    /// The random map played in place of a map from its archive.
    random: Option<RandomMap>,
    /// The file of the saved game carried on in place of a map, on this
    /// machine.
    saved: Option<PathBuf>,
    brief: Result<Brief, String>,
    preset: Preset,
    /// The player the person plays; none to watch.
    person: Option<u32>,
    /// The sides others take in a game between machines, by player id.
    others: Vec<u32>,
    /// The sides computer players of other machines play in a game between
    /// machines, by player id, with whose machine each belongs to.
    theirs: BTreeMap<u32, String>,
    /// What's chosen for each side: a nation or faction at random, and
    /// the default handicap, where none is.
    slots: host::Slots,
    /// What each world rule is set to, by id.
    rules: RuleValues,
    open: Open,
}

impl Lobby {
    fn new(data: &Data, map: String, random: Option<RandomMap>, asked: Side) -> Lobby {
        Lobby::of(data, map, random, None, asked)
    }

    /// A lobby on `map`, `random` in its place or the saved game in the
    /// file `saved`, with the person on `asked`'s side.
    fn of(
        data: &Data,
        map: String,
        random: Option<RandomMap>,
        saved: Option<PathBuf>,
        asked: Side,
    ) -> Lobby {
        let brief = chosen_brief(&data.0, &map, random.as_ref(), saved.as_deref());
        let (preset, person) = match &brief {
            // A saved game's sides stay in the teams it saved.
            Ok(b) if saved.is_some() => (Preset::Custom, default_person(&b.players, asked)),
            Ok(b) => (
                Preset::made_for(&b.players),
                default_person(&b.players, asked),
            ),
            Err(_) => (Preset::Custom, None),
        };
        let mut lobby = Lobby {
            map,
            random,
            saved,
            preset,
            person,
            others: Vec::new(),
            theirs: BTreeMap::new(),
            slots: host::Slots::default(),
            open: Open::Nothing,
            // As the map stores them, until the scenario map dialog
            // changes them.
            rules: (brief.as_ref())
                .map(|b| b.rules.values.clone())
                .unwrap_or_default(),
            brief,
        };
        lobby.keep_person_playing();
        lobby
    }

    /// A hosted lobby as it starts, with the person on `asked`'s side.
    fn started(data: &Data, start: Start, asked: Side) -> Lobby {
        let mut lobby = Lobby::new(data, start.map, start.random, asked);
        lobby.preset = start.preset;
        lobby.rules = start.rules;
        lobby.keep_person_playing();
        lobby
    }

    /// The team setup as games advertise it, e.g. `4v4`; none without a
    /// map.
    pub(crate) fn written_teams(&self) -> Option<String> {
        let brief = self.brief.as_ref().ok()?;
        Some(self.preset.written(&brief.players, brief.teams.len()))
    }

    /// The sides playing that a computer player holds, in side order, by
    /// the profile each plays by.
    fn computer_players(&self) -> Vec<Option<Id>> {
        let Ok(brief) = &self.brief else {
            return Vec::new();
        };
        let playing: Vec<u32> = self.teams().into_iter().flat_map(|(_, t)| t).collect();
        (in_side_order(&brief.players, &playing).into_iter())
            .filter(|&p| self.computer(p))
            .map(|p| self.slots.computers.get(&p).cloned())
            .collect()
    }

    /// Hands every side playing that the person doesn't hold to a computer
    /// player, as a single-player lobby does: those in `had` first.
    fn hand_out(&mut self, had: Vec<Option<Id>>) {
        let Ok(brief) = &self.brief else {
            return;
        };
        let playing: Vec<u32> = self.teams().into_iter().flat_map(|(_, t)| t).collect();
        let open: Vec<u32> = (in_side_order(&brief.players, &playing).into_iter())
            .filter(|&p| Some(p) != self.person)
            .collect();
        self.slots.computers.clear();
        for (side, profile) in hand_out(had, &open) {
            self.slots.computer(side, profile);
        }
    }

    /// The map's archive path, or a random map's name.
    pub(crate) fn map(&self) -> &str {
        &self.map
    }

    /// The side the person here plays, by player id; none while they watch.
    pub(crate) fn person(&self) -> Option<u32> {
        self.person
    }

    /// The random map played, if it's one.
    pub(crate) fn random(&self) -> Option<&RandomMap> {
        self.random.as_ref()
    }

    /// The file of the saved game carried on, if it's one.
    pub(crate) fn saved(&self) -> Option<&Path> {
        self.saved.as_deref()
    }

    /// The sides a person may take on each team with any, in order.
    fn their_teams(&self) -> Vec<Vec<u32>> {
        let playable = |p: &u32| {
            let brief = self.brief.as_ref().ok();
            brief.is_some_and(|b| b.players.iter().any(|q| q.id == *p && q.playable))
        };
        (self.teams().into_iter())
            .map(|(_, t)| t.into_iter().filter(playable).collect())
            .collect()
    }

    /// What each computer player on a side a person may take goes by, by
    /// player id: its profile's name, or "Random" on none, numbered in
    /// side order where one of `people` or another computer player has it
    /// already ([multiplayer#computer-player-names]).
    ///
    /// [multiplayer#computer-player-names]: ../../../docs/spec/multiplayer.toml
    fn computer_names(&self, sais: &Sais, people: &[&str]) -> BTreeMap<u32, String> {
        let mut names = BTreeMap::new();
        for p in self.their_teams().concat() {
            if !self.computer(p) {
                continue;
            }
            let profile = self.slots.computers.get(&p).and_then(|id| sais.find(id));
            let name = profile.map_or("Random", |s| s.name.as_str());
            let taken = |n: &str| people.contains(&n) || names.values().any(|m: &String| m == n);
            let name = std::iter::once(name.to_string())
                .chain((1..).map(|n| format!("{name} ({n})")))
                .find(|n| !taken(n))
                .expect("some number is free");
            names.insert(p, name);
        }
        names
    }

    /// Places those on `was`'s sides a person may take on this lobby's
    /// afresh: `people`, and `was`'s computer players, which keep their
    /// profiles and machines, and each its nation and faction where its
    /// new side leaves them open. Everyone `listed` by the name they go by
    /// first, then the rest. Where the people land, in order, and what's
    /// chosen for the sides then, every side a person may take that nobody
    /// lands on left open; the computer keeps the rest.
    fn placed_from(
        &self,
        was: &Lobby,
        people: &[again::Holder],
        listed: &BTreeMap<u32, Option<u32>>,
    ) -> (Vec<Option<u32>>, host::Slots) {
        let (was_teams, now_teams) = (was.their_teams(), self.their_teams());
        let computers: Vec<u32> = was_teams
            .concat()
            .into_iter()
            .filter(|&p| was.computer(p))
            .collect();
        let holders: Vec<again::Holder> = (people.iter().copied())
            .chain(computers.iter().map(|&p| again::Holder {
                held: Some(p),
                listed: listed.get(&p).copied(),
            }))
            .collect();
        let mut placed = again::placed(&was_teams, &now_teams, &holders, &mut BTreeSet::new());
        let landed = placed.split_off(people.len());
        let seats = placed;
        let mut slots = host::Slots::left_open(&now_teams.concat());
        for seat in seats.iter().flatten() {
            slots.open.remove(seat);
        }
        let player = |p| self.brief.as_ref().ok()?.players.iter().find(|q| q.id == p);
        for (&from, to) in computers.iter().zip(landed) {
            let Some(to) = to else {
                continue;
            };
            slots.computer(to, was.slots.computers.get(&from).cloned());
            if let Some(&owner) = was.slots.owners.get(&from) {
                slots.owners.insert(to, owner);
            }
            let open = player(to).filter(|q| q.nation.is_none());
            if let Some(nation) = was.slots.nations.get(&from).filter(|_| open.is_some()) {
                slots.nations.insert(to, nation.clone());
                let faction = was.slots.factions.get(&from);
                if let Some(faction) = faction.filter(|_| open.is_some_and(|q| q.faction.is_none()))
                {
                    slots.factions.insert(to, faction.clone());
                }
            }
        }
        (seats, slots)
    }

    /// The team setup `was` had, where it fits this lobby's map, else the
    /// one it opens with.
    fn keep_preset(&mut self, was: &Preset) {
        let Ok(brief) = &self.brief else {
            return;
        };
        if matches!(was, Preset::Custom) || was.arrange(&brief.players).is_some() {
            self.preset = was.clone();
        }
    }

    /// What each world rule is set to, by id.
    pub(crate) fn rules(&self) -> &RuleValues {
        &self.rules
    }

    /// The teams the sides play in, by player id, each with what to call
    /// it; a side not on one leaves the match.
    fn teams(&self) -> Vec<(String, Vec<u32>)> {
        let Ok(brief) = &self.brief else {
            return Vec::new();
        };
        let named = |teams: Vec<Vec<u32>>| -> Vec<(String, Vec<u32>)> {
            let n = |i: usize| format!("Team {}", i + 1);
            teams
                .into_iter()
                .enumerate()
                .map(|(i, t)| (n(i), t))
                .collect()
        };
        match &self.preset {
            Preset::Custom => {
                let on = |t| {
                    brief
                        .sides()
                        .filter(|p| p.team == t)
                        .map(|p| p.id)
                        .collect()
                };
                let teams = (0..brief.teams.len()).map(|t| on(Some(t)));
                let teams: Vec<Vec<u32>> = teams.filter(|t: &Vec<u32>| !t.is_empty()).collect();
                let mut named = named(teams);
                let alone: Vec<u32> = on(None);
                if !alone.is_empty() {
                    named.push((NO_TEAM.into(), alone));
                }
                named
            }
            Preset::Setup { teams, .. } => {
                let arranged = self.preset.arrange(&brief.players).unwrap_or_default();
                let (on_teams, alone) = arranged.split_at(teams.len().min(arranged.len()));
                // Named by the map's teams they're on.
                let mut named: Vec<(String, Vec<u32>)> = (on_teams.iter().enumerate())
                    .filter(|(_, t)| !t.is_empty())
                    .map(|(i, t)| (format!("Team {}", i + 1), t.clone()))
                    .collect();
                let alone = alone.concat();
                if !alone.is_empty() {
                    let heading = if named.is_empty() {
                        FREE_FOR_ALL
                    } else {
                        NO_TEAM
                    };
                    named.push((heading.into(), alone));
                }
                named
            }
        }
    }

    /// Has it read the map afresh as it next follows the host, for one
    /// the game's data has taken in since.
    pub(crate) fn reread(&mut self) {
        self.map.clear();
    }

    /// Takes what the host of a game between machines says it has come
    /// to, `me` being what the host knows the person here as.
    /// A saved game is found in `user`, the user folder.
    pub(crate) fn follow(
        &mut self,
        data: &Data,
        staging: &host::Staging,
        me: u32,
        user: Option<&Path>,
    ) {
        let saved = (staging.saved)
            .then(|| user.map(|u| u.join(&staging.map)))
            .flatten();
        if self.map != staging.map || self.random != staging.random || self.saved != saved {
            self.map.clone_from(&staging.map);
            self.random.clone_from(&staging.random);
            self.brief = match (staging.saved, &saved) {
                (true, None) => Err("no user folder to find saved games in".into()),
                _ => chosen_brief(
                    &data.0,
                    &staging.map,
                    staging.random.as_ref(),
                    saved.as_deref(),
                ),
            };
            self.saved = saved;
        }
        self.preset.clone_from(&staging.preset);
        self.rules.clone_from(&staging.rules);
        self.person = staging.guest(me).and_then(|g| g.side);
        let others = staging.guests.iter().filter(|g| g.client != me);
        self.others = others.filter_map(|g| g.side).collect();
        self.slots.clone_from(&staging.slots);
        let name = |client| staging.guest(client).map(|g| g.name.clone());
        let sides = self.brief.iter().flat_map(|b| b.sides().map(|p| p.id));
        self.theirs = (sides.filter(|&p| self.computer(p) && !staging.owns(me, p)))
            .filter_map(|p| Some((p, name(staging.owner(p)?)?)))
            .collect();
    }

    /// Whether nobody holds `player`'s side.
    fn empty(&self, player: u32) -> bool {
        self.slots.is_open(player)
    }

    /// Whether a computer player plays `player`'s side, as no person takes
    /// it and it isn't left open.
    fn computer(&self, player: u32) -> bool {
        self.person != Some(player) && !self.others.contains(&player) && !self.empty(player)
    }

    /// Whether a computer player belonging to the machine here plays
    /// `player`'s side, and so its choices are made here.
    fn mine(&self, player: u32) -> bool {
        self.computer(player) && !self.theirs.contains_key(&player)
    }

    /// What dropping the slot of side `from` on side `to` does, both sides
    /// a person may move to, `hosting` being whether this machine runs the
    /// host: the person moves, or one of the host's computer players does,
    /// either trading places with a computer player of this machine's
    /// already there. None where neither may.
    fn dropped(&self, from: u32, to: u32, hosting: bool) -> Option<Moved> {
        if from == to {
            return None;
        }
        let takes = self.empty(to) || self.mine(to);
        if self.person == Some(from) {
            return takes.then_some(Moved::Seat(to));
        }
        if !self.mine(from) || !hosting {
            return None;
        }
        if self.person == Some(to) {
            return Some(Moved::Seat(from));
        }
        takes.then_some(Moved::Shift(from, to))
    }

    /// The team side `player` is on in the lobby's team setup, by its
    /// place there; none on no team.
    fn team_of(&self, player: u32) -> Option<usize> {
        let brief = self.brief.as_ref().ok()?;
        match self.preset.arrange(&brief.players) {
            Some(teams) => teams.iter().position(|t| t.contains(&player)),
            None => brief.players.iter().find(|p| p.id == player)?.team,
        }
    }

    /// Whether what's said for their team from side `from` reaches a person
    /// on side `to`, none being one watching: those on a team reach its
    /// sides, and those watching each other.
    pub(crate) fn hears_team(&self, from: Option<u32>, to: Option<u32>) -> bool {
        match (from, to) {
            (None, None) => true,
            (Some(from), Some(to)) => self
                .team_of(from)
                .is_some_and(|t| self.team_of(to) == Some(t)),
            _ => false,
        }
    }

    /// The profile chosen for `player`'s side, while the computer plays it.
    fn profile<'a>(&self, sais: &'a Sais, player: u32) -> Option<&'a Sai> {
        let id = self.slots.computers.get(&player)?;
        sais.find(id).filter(|_| self.computer(player))
    }

    /// What the match is played on and by as the lobby has it, drawing
    /// its chances from `seed`, with what the loading screen says of it;
    /// none without a map to play.
    pub(crate) fn setup(&self, seed: u64) -> Option<(host::Setup, String, String)> {
        let brief = self.brief.as_ref().ok()?;
        let playing: Vec<u32> = self.teams().into_iter().flat_map(|(_, t)| t).collect();
        let computers: BTreeMap<u32, Option<Id>> = (playing.iter().copied())
            .filter(|&p| self.computer(p))
            .map(|p| (p, self.slots.computers.get(&p).cloned()))
            .collect();
        let open = playing.into_iter().filter(|&p| self.empty(p)).collect();
        let slots = &self.slots;
        let setup = host::Setup {
            map: self.map.clone(),
            seed,
            teams: self.preset.arrange(&brief.players),
            nations: slots.nations.clone(),
            factions: slots.factions.clone(),
            handicaps: computer_handicaps(&brief.players, self.person, &slots.handicaps),
            computers,
            open,
            rules: self.rules.clone(),
            random: self.random.clone(),
            saved: self.saved.clone(),
        };
        Some((setup, brief.name.clone(), brief.description.clone()))
    }

    /// The map's sides, as the match has them before it's set up.
    pub(crate) fn sides(&self) -> sim::Sides {
        let players = self.brief.as_ref().map(|b| b.players.clone());
        sim::Sides {
            players: players.unwrap_or_default(),
            ..Default::default()
        }
    }

    /// Moves the person to the first side they may play if theirs has left
    /// the match.
    fn keep_person_playing(&mut self) {
        let Ok(brief) = &self.brief else {
            return;
        };
        let playing: Vec<u32> = self.teams().into_iter().flat_map(|(_, t)| t).collect();
        if self.person.is_some_and(|p| !playing.contains(&p)) {
            let to = (brief.sides())
                .find(|p| p.playable && playing.contains(&p.id))
                .map(|p| p.id);
            let from = std::mem::replace(&mut self.person, to);
            self.slots.seat(from, to);
        }
    }
}

/// A player to play, or none to watch.
#[derive(Component)]
struct SideChoice(Option<u32>);

/// What a slot dropped on another moves.
#[derive(Debug, PartialEq)]
enum Moved {
    /// The person, to this side.
    Seat(u32),
    /// A computer player, from the first side to the second.
    Shift(u32, u32),
}

/// A side's slot, by player id, which can be dragged or dropped on, and
/// whether a person may move to it.
#[derive(Component, Clone)]
struct SlotRow {
    id: u32,
    movable: bool,
}

/// A team's header, which a slot from another team can be dropped on:
/// its sides, and the first of them a person may move to that nobody
/// holds.
#[derive(Component, Clone)]
struct TeamRow {
    members: Vec<u32>,
    free: Option<u32>,
}

/// A button that opens a list of choices, by the list.
#[derive(Component)]
struct Opener(Open);

/// One of the nations in a side's list, by player id; none for one at
/// random.
#[derive(Component)]
struct NationChoice(u32, Option<Id>);

/// One of the factions in a side's list, by player id; none for one at
/// random.
#[derive(Component)]
struct FactionChoice(u32, Option<Id>);

/// One of the handicaps in a side's list, by player id.
#[derive(Component)]
struct HandicapChoice(u32, Id);

/// One of the choices in the list of who plays a side, by player id.
#[derive(Component)]
struct ComputerChoice(u32, Holder);

/// Who a lobby can put on a side nobody takes.
#[derive(Clone, PartialEq)]
enum Holder {
    /// Nobody.
    Open,
    /// A computer player playing by a profile, or with none, one at
    /// random.
    Computer(Option<Id>),
}

/// One of the presets in their list.
#[derive(Component)]
struct PresetChoice(Preset);

/// Where the lobby's described and drawn, ahead of whatever keeps what's
/// drawn looking as it stands.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw;

pub struct LobbyPlugin;

impl Plugin for LobbyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Launches>()
            .init_resource::<listed::Listed>()
            .add_systems(
                OnEnter(Screen::Lobby),
                (load_pictures, enter, describe, original::enter).chain(),
            )
            .init_resource::<original::Selected>()
            .init_resource::<original::Clicked>()
            .add_systems(
                Update,
                (
                    original::close_list,
                    // An interface may have hidden some of what's listed.
                    listed::describe.run_if(
                        |lobby: Option<Res<Lobby>>, hud: Res<Hud>, name: Res<crate::Nickname>| {
                            let other = hud.is_changed() || name.is_changed();
                            lobby.is_some_and(|l| l.is_changed() || other)
                        },
                    ),
                    crate::drawn::redraw::<LobbyScreen>.run_if(resource_changed::<Hud>),
                    (modern::draw, modern::teams, modern::slots, modern::about)
                        .chain()
                        .distributive_run_if(|hud: Res<Hud>| *hud == Hud::Modern),
                    (
                        crate::background::start.run_if(original::wants_background),
                        original::draw,
                        original::teams,
                        original::rows,
                        original::actions,
                        original::about,
                        original::info,
                        original::log,
                        original::people,
                        (original::follow, original::bars),
                    )
                        .chain()
                        .distributive_run_if(|hud: Res<Hud>| *hud == Hud::Original),
                )
                    .chain()
                    .in_set(Draw)
                    // Each its own: a launch can take the lobby away between
                    // them, as what one does is carried out before the next.
                    .distributive_run_if(in_state(Screen::Lobby))
                    .distributive_run_if(resource_exists::<Lobby>),
            );
    }
}

/// Decodes the flags and handicap icons on the first visit; later ones
/// keep them.
fn load_pictures(
    mut commands: Commands,
    data: Res<Data>,
    all: Res<Nations>,
    flags: Option<Res<Flags>>,
    mut handicaps: ResMut<Handicaps>,
    formats: Res<CompressedImageFormatSupport>,
    mut images: ResMut<Assets<Image>>,
) {
    if flags.is_some() {
        return;
    }
    let random = data.0.random_flag();
    let mut load =
        |path: &str| crate::ui::read_image(&data.0, path, formats.0).map(|i| images.add(i));
    let nations = (all.0.iter())
        .filter_map(|n| Some((n.id.clone(), load(n.flag.as_deref()?)?)))
        .collect();
    let random = random.and_then(|p| load(&p));
    let icons = (handicaps.all.iter())
        .filter_map(|h| {
            let glyph = h.glyph.as_deref()?;
            Some((h.id.clone(), load(&format!("{GLYPH_DIR}/{glyph}.png"))?))
        })
        .collect();
    handicaps.icons = icons;
    commands.insert_resource(Flags { nations, random });
}

/// Starts on what was last launched, else the data's default random map,
/// unless the lobby has been here before; or for a game between machines,
/// what its host says.
fn enter(
    mut commands: Commands,
    data: Res<Data>,
    asked: Res<Side>,
    lobby: Option<ResMut<Lobby>>,
    staged: Option<Res<Staged>>,
    (launches, user): (Res<Launches>, Res<UserFolder>),
) {
    if let Some(staged) = staged {
        let staging = staged.entry.staging();
        let random = staging.random.clone();
        let mut lobby = Lobby::new(&data, staging.map.clone(), random, Side(None));
        lobby.follow(&data, staging, staged.entry.me(), user.0.as_deref());
        commands.insert_resource(lobby);
        return;
    }
    if let Some(mut lobby) = lobby {
        lobby.open = Open::Nothing;
        let had = lobby.computer_players();
        lobby.hand_out(had);
        return;
    }
    let lobby = match launches.start(&data, false) {
        Some(start) => Lobby::started(&data, start, *asked),
        None => {
            let Some(map) = scenarios(&data).into_iter().next() else {
                return;
            };
            Lobby::new(&data, map, None, *asked)
        }
    };
    commands.insert_resource(lobby);
}

/// The first map a custom game offers, by archive path.
pub(crate) fn first_scenario(data: &Data) -> Option<String> {
    scenarios(data).into_iter().next()
}

/// What the lobby shows of `map`, or of `random` in its place, at the
/// size chosen for it.
pub(crate) fn brief(
    game: &data::GameData,
    map: &str,
    random: Option<&RandomMap>,
) -> Result<Brief, String> {
    chosen_brief(game, map, random, None)
}

/// As [`brief`], or what it shows of the saved game in the file `saved`.
fn chosen_brief(
    game: &data::GameData,
    map: &str,
    random: Option<&RandomMap>,
    saved: Option<&Path>,
) -> Result<Brief, String> {
    if let Some(saved) = saved {
        return Brief::load_saved(game, saved);
    }
    let Some(random) = random else {
        return Brief::load(game, map);
    };
    let mut brief = Brief::random(game, &random.setup)?;
    brief.size = Some(random.size);
    Ok(brief)
}

/// How a game played on `map`, or `random` in its place, starts out: its
/// sides in teams as the map has them, and those a person may take.
pub(crate) fn opening(data: &Data, map: &str, random: Option<&RandomMap>) -> (Preset, Vec<u32>) {
    let Ok(brief) = brief(&data.0, map, random) else {
        return (Preset::Custom, Vec::new());
    };
    let preset = Preset::made_for(&brief.players);
    let sides = shared_sides(&brief, &preset);
    (preset, sides)
}

/// The sides a person may take in a lobby as it `start`s.
pub(crate) fn taken_sides(data: &Data, start: &Start) -> Vec<u32> {
    match brief(&data.0, &start.map, start.random.as_ref()) {
        Ok(brief) => shared_sides(&brief, &start.preset),
        Err(_) => Vec::new(),
    }
}

/// The sides of `brief`'s map a person may take with them in teams as
/// `preset` has them, by player id: those it plays that a person may.
fn shared_sides(brief: &Brief, preset: &Preset) -> Vec<u32> {
    let playing: Option<Vec<u32>> = preset.arrange(&brief.players).map(|t| t.concat());
    let sides = brief.sides().filter(|p| p.playable);
    sides
        .filter(|p| playing.as_ref().is_none_or(|t| t.contains(&p.id)))
        .map(|p| p.id)
        .collect()
}

/// Whether this machine has `map`, or the setup of `random` in its place,
/// to play it.
pub(crate) fn has_map(data: &Data, map: &str, random: Option<&RandomMap>) -> bool {
    brief(&data.0, map, random).is_ok()
}

/// The maps a custom game is played on, by archive path: those in the maps
/// folder itself, not the campaign's or the developers' below it.
pub(crate) fn scenarios(data: &Data) -> Vec<String> {
    let names = data.0.map_names().into_iter();
    let top = names.filter(|n| {
        n.rsplit_once('/')
            .is_some_and(|(f, _)| f.eq_ignore_ascii_case("Maps"))
    });
    top.map(str::to_string).collect()
}

/// What the lobby's put up on, with its controls. Either interface draws
/// it ([`crate::drawn`]).
#[derive(Component)]
pub(crate) struct LobbyScreen;

/// The lobby, until it's drawn.
type Undrawn = (With<LobbyScreen>, Without<crate::drawn::Drawn>);

/// One of the lobby's buttons that aren't for one of its sides.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Random,
    Scenario,
    Saved,
    Score,
    /// A game between machines' name and how full it is, pressed for its
    /// settings though nothing shows it can be.
    Bar,
    Settings,
    /// The options, on those for playing with others.
    Options,
    Launch,
    Abort,
    Ready,
    Exit,
}

/// Describes the lobby, but for what changes with what's chosen in it.
fn describe(
    mut commands: Commands,
    staged: Option<Res<Staged>>,
    words: Res<crate::random_map::Words>,
    (data, results): (Res<Data>, Option<Res<crate::score::Results>>),
) {
    let on_screen = DespawnOnExit(Screen::Lobby);
    let drawer = crate::hud::original::laid::Drawer;
    commands.spawn((Camera2d, drawer, on_screen.clone()));
    let whole = Node {
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let screen = commands.spawn((LobbyScreen, whole, on_screen)).id();
    let control = |id: &str, words: &str, which: Button| {
        let control = crate::components::Control::new(id, words);
        (control, which, crate::components::ControlOf(screen))
    };
    // Only the host of a game between machines chooses its map.
    if staged.as_ref().is_none_or(|s| s.hosting()) {
        commands
            .spawn(control("lobby.random", &words.button(), Button::Random))
            .observe(crate::random_map::open);
        commands
            .spawn(control("lobby.scenario", "Scenario Map", Button::Scenario))
            .observe(crate::scenario::open);
        commands
            .spawn(control("lobby.saved", "Saved Game", Button::Saved))
            .observe(open_saved);
    }
    commands
        .spawn(control("lobby.options", "Options", Button::Options))
        .observe(open_options);
    crate::staging::describe_send(&mut commands, screen);
    if staged.is_some() {
        crate::staging::describe(&mut commands, screen);
        return;
    }
    let strings = data.0.strings();
    let score = strings.or("staging_ActionPanel_ScoreButton_Client_View_text", "Score");
    let mut score = commands.spawn(control("lobby.score", &score, Button::Score));
    match results.is_some() {
        true => _ = score.observe(crate::score::open_from_lobby),
        false => _ = score.insert(bevy::ui::InteractionDisabled),
    }
    commands
        .spawn(control("lobby.launch", "Launch", Button::Launch))
        .observe(launch);
    commands
        .spawn(control("lobby.exit", "Exit", Button::Exit))
        .observe(ask_exit);
}

/// Opens the options over the lobby, on those for playing with others
/// ([multiplayer#lobby-side-buttons]).
///
/// [multiplayer#lobby-side-buttons]: ../../../docs/spec/multiplayer.toml
fn open_options(_: On<Activate>, mut commands: Commands, options: Res<crate::options::Options>) {
    let page = crate::options::network_page(&mut commands, &options);
    commands.entity(page).insert(DespawnOnExit(Screen::Lobby));
}

/// Asks whether to leave the lobby, and goes back to the new game menu if so.
fn ask_exit(_: On<Activate>, mut commands: Commands) {
    commands.run_system_cached(ask_leave);
}

/// Asks whether to leave the game, and does if so.
pub(crate) fn ask_leave(mut commands: Commands, words: Res<confirm::Words>, leaving: Res<Leaving>) {
    let question = leaving.0.clone();
    confirm::confirm(
        &mut commands,
        &words,
        Screen::Lobby,
        question,
        open(MenuPage::NewGame),
    );
}

/// What's chosen to play: a map by its archive path, a random map in its
/// place, or a saved game, by its path in the user folder and its file on
/// this machine.
pub(crate) type Played = (String, Option<RandomMap>, Option<PathBuf>);

/// Plays `map`, `random` in its place or a saved game, under the world
/// rules' choices in `rules`, as the scenario, random map and Load dialogs
/// load them, everyone placed afresh on its sides
/// ([multiplayer#players-placed-again]), the person here going by `name`.
///
/// [multiplayer#players-placed-again]: ../../../docs/spec/multiplayer.toml
pub(crate) fn play(
    commands: &mut Commands,
    data: &Data,
    (asked, mut lobby): (Side, Option<ResMut<Lobby>>),
    staged: Option<ResMut<Staged>>,
    (map, random, saved): Played,
    (rules, name): (RuleValues, &str),
) {
    if let Some(lobby) = lobby.as_deref_mut().filter(|_| saved.is_none())
        && lobby.saved.is_none()
    {
        let setup = |r: Option<&RandomMap>| r.map(|r| r.setup.clone());
        if lobby.map == map && lobby.random == random {
            // Only the rules change, so what's chosen for the sides stays.
            if !share(staged, host::Choice::Rules(rules.clone())) {
                lobby.rules = rules;
            }
            return;
        }
        if random.is_some() && setup(lobby.random()) == setup(random.as_ref()) {
            // The same type has the same sides, so what's chosen for them
            // stays.
            let choice = host::Choice::Random(random.clone(), rules.clone());
            if !share(staged, choice) {
                lobby.brief = brief(&data.0, &map, random.as_ref());
                lobby.random = random;
                lobby.rules = rules;
            }
            return;
        }
    }
    let mut now = Lobby::of(data, map, random, saved, asked);
    // A saved game is played under the rules it was saved with.
    if now.saved.is_none() {
        now.rules = rules;
    }
    let Some(was) = lobby.as_deref() else {
        now.hand_out(Vec::new());
        return commands.insert_resource(now);
    };
    if now.saved.is_none() {
        now.keep_preset(&was.preset);
    }
    let listed = |name: &str| match &now.brief {
        Ok(brief) if now.saved.is_some() => saved_side(brief, name),
        _ => None,
    };
    match staged {
        Some(mut staged) => {
            let staging = staged.entry.staging();
            let people: Vec<again::Holder> = (staging.guests.iter())
                .map(|g| again::Holder {
                    held: g.side,
                    listed: listed(&g.name),
                })
                .collect();
            // Computer players are matched to a save by name too.
            let computers = match now.saved {
                Some(_) => {
                    let people: Vec<&str> =
                        staging.guests.iter().map(|g| g.name.as_str()).collect();
                    let names = was.computer_names(&Sais(data.0.sais()), &people);
                    (names.iter())
                        .filter_map(|(&p, name)| Some((p, listed(name)?)))
                        .collect()
                }
                None => BTreeMap::new(),
            };
            let (seats, slots) = now.placed_from(was, &people, &computers);
            let seats = (staging.guests.iter().zip(seats))
                .filter_map(|(g, side)| Some((g.client, side?)))
                .collect();
            let sides =
                (now.brief.as_ref()).map_or_else(|_| Vec::new(), |b| shared_sides(b, &now.preset));
            // A saved game brings its own rules.
            let rules = match now.saved {
                Some(_) => RuleValues::new(),
                None => now.rules,
            };
            staged.choose(host::Choice::Map {
                saved: now.saved.is_some(),
                map: now.map,
                random: now.random,
                preset: now.preset,
                sides,
                rules,
                seats,
                slots: Box::new(slots),
            });
        }
        None => {
            // Played here, the person is the save's own player first.
            let local = (now.brief.as_ref().ok())
                .filter(|_| now.saved.is_some())
                .and_then(|b| b.local);
            let person = again::Holder {
                held: was.person,
                listed: local.map(Some).or_else(|| listed(name)),
            };
            let (seats, slots) = now.placed_from(was, &[person], &BTreeMap::new());
            now.person = seats[0];
            now.slots = slots;
            // The computer plays every other side.
            let open: Vec<u32> = now.slots.open.iter().copied().collect();
            for side in open.into_iter().filter(|&s| Some(s) != now.person) {
                now.slots.computer(side, None);
            }
            commands.insert_resource(now);
        }
    }
}

/// Opens the Load dialog on the saved games of single maps
/// ([saved-games#load-where]), for one to play.
///
/// [saved-games#load-where]: ../../../docs/spec/saved-games.toml
fn open_saved(_: On<Activate>, mut commands: Commands) {
    commands.queue(|world: &mut World| {
        let user = world.get_resource::<UserFolder>().and_then(|u| u.0.clone());
        let shown = world
            .get_resource::<Data>()
            .and_then(|d| d.0.saved_games_folder());
        let (Some(user), Some(shown)) = (user, shown) else {
            return;
        };
        let opening = crate::saves::Opening {
            folder: user.join(&shown),
            kind: crate::saves::Kind::SingleMap,
            shown,
            extension: crate::saves::SINGLE_MAP_EXTENSION.to_string(),
            purpose: crate::saves::Purpose::Load(choose_saved),
            screen: Screen::Lobby,
            title: String::new(),
        };
        crate::saves::open(world, opening);
    });
}

/// Puts the lobby on the save the Load dialog names, refusing those of
/// campaigns and World War II as loading them elsewhere does.
fn choose_saved(world: &mut World) {
    let Some(dialog) = world.get_resource::<crate::saves::Dialog>() else {
        return;
    };
    let words = crate::saves::Words::of(&world.resource::<Data>().0.strings());
    let (save, shown) = match dialog.to_load(world, &words) {
        Ok(chosen) => chosen,
        Err(said) => return crate::saves::tell(world, said),
    };
    if let Some(said) = words.not_plain(&save.header, &shown) {
        return crate::saves::tell(world, said);
    }
    let kind = dialog.kind;
    (world.resource_mut::<crate::saves::LastUsed>()).used(kind, save.file.clone());
    crate::saves::close(world);
    let chosen = (shown, None, Some(save.file));
    if let Err(e) = world.run_system_cached_with(play_saved, chosen) {
        warn!("choosing a saved game: {e}");
    }
}

fn play_saved(
    In(chosen): In<Played>,
    mut commands: Commands,
    (data, asked, nickname): (Res<Data>, Res<Side>, Res<crate::Nickname>),
    lobby: Option<ResMut<Lobby>>,
    staged: Option<ResMut<Staged>>,
) {
    let name = nickname.0.as_str();
    let lobby = (*asked, lobby);
    play(
        &mut commands,
        &data,
        lobby,
        staged,
        chosen,
        (RuleValues::new(), name),
    );
}

/// Asks the host of a game between machines for `choice`, where the
/// lobby is one's. Whether it was, and so the lobby waits to hear what
/// the host made of it rather than making it itself.
fn share(staged: Option<ResMut<Staged>>, choice: host::Choice) -> bool {
    let Some(mut staged) = staged else {
        return false;
    };
    staged.choose(choice);
    true
}

fn choose_side(
    activate: On<Activate>,
    choices: Query<&SideChoice>,
    lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    if let Ok(SideChoice(person)) = choices.get(activate.entity) {
        seat(lobby, staged, *person);
    }
}

/// Moves the person to side `person`, or to watch with none.
fn seat(mut lobby: ResMut<Lobby>, staged: Option<ResMut<Staged>>, person: Option<u32>) {
    lobby.open = Open::Nothing;
    if !share(staged, host::Choice::Side(person)) {
        let from = std::mem::replace(&mut lobby.person, person);
        lobby.slots.seat(from, person);
    }
}

/// Takes a slot dropped on another slot or a team's header, as
/// [`Lobby::dropped`] has it.
fn drop_slot(
    mut drop: On<PointerDragDrop>,
    rows: Query<&SlotRow>,
    teams: Query<&TeamRow>,
    parents: Query<&ChildOf>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    drop.propagate(false);
    let up = |e: &Entity| parents.get(*e).ok().map(ChildOf::parent);
    let dragged = std::iter::successors(Some(drop.dropped), up).find_map(|e| rows.get(e).ok());
    let Some(&SlotRow { id: from, movable }) = dragged else {
        return;
    };
    let to = match (rows.get(drop.entity), teams.get(drop.entity)) {
        (Ok(row), _) if row.movable => row.id,
        (_, Ok(team)) if !team.members.contains(&from) => match team.free {
            Some(free) => free,
            None => return,
        },
        _ => return,
    };
    let hosting = staged.as_ref().is_none_or(|s| s.hosting());
    if !movable {
        return;
    }
    match lobby.dropped(from, to, hosting) {
        Some(Moved::Seat(side)) => seat(lobby, staged, Some(side)),
        Some(Moved::Shift(from, to)) if !share(staged, host::Choice::Shift(from, to)) => {
            lobby.open = Open::Nothing;
            lobby.slots.exchange(from, to);
        }
        Some(Moved::Shift(..)) | None => {}
    }
}

/// Opens the list pressed, or closes it.
fn open_list(activate: On<Activate>, openers: Query<&Opener>, mut lobby: ResMut<Lobby>) {
    if let Ok(Opener(list)) = openers.get(activate.entity) {
        lobby.open = match lobby.open == *list {
            true => Open::Nothing,
            false => *list,
        };
    }
}

fn choose_nation(
    activate: On<Activate>,
    choices: Query<&NationChoice>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    if let Ok(NationChoice(player, nation)) = choices.get(activate.entity) {
        lobby.open = Open::Nothing;
        if share(staged, host::Choice::Nation(*player, nation.clone())) {
            return;
        }
        match nation {
            Some(n) => lobby.slots.nations.insert(*player, n.clone()),
            None => lobby.slots.nations.remove(player),
        };
        // Factions lead only their own nation's sides.
        lobby.slots.factions.remove(player);
    }
}

fn choose_faction(
    activate: On<Activate>,
    choices: Query<&FactionChoice>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    if let Ok(FactionChoice(player, faction)) = choices.get(activate.entity) {
        lobby.open = Open::Nothing;
        if share(staged, host::Choice::Faction(*player, faction.clone())) {
            return;
        }
        match faction {
            Some(g) => lobby.slots.factions.insert(*player, g.clone()),
            None => lobby.slots.factions.remove(player),
        };
    }
}

fn choose_handicap(
    activate: On<Activate>,
    choices: Query<&HandicapChoice>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    if let Ok(HandicapChoice(player, handicap)) = choices.get(activate.entity) {
        lobby.open = Open::Nothing;
        let choice = host::Choice::Handicap(*player, Some(handicap.clone()));
        if share(staged, choice) {
            return;
        }
        lobby.slots.handicaps.insert(*player, handicap.clone());
    }
}

fn choose_computer(
    activate: On<Activate>,
    choices: Query<&ComputerChoice>,
    sais: Res<Sais>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
) {
    let Ok(ComputerChoice(player, holder)) = choices.get(activate.entity) else {
        return;
    };
    let player = *player;
    lobby.open = Open::Nothing;
    let Holder::Computer(sai) = holder else {
        if !share(staged, host::Choice::Open(player)) {
            lobby.slots.empty(player);
        }
        return;
    };
    // The side plays as the profile's first nation and faction, or as
    // ones at random with none.
    let profile = sai.as_ref().and_then(|s| sais.find(s));
    let nation = profile.and_then(|s| s.nations.first().cloned());
    let faction = profile.and_then(|s| s.factions.first().cloned());
    if let Some(mut staged) = staged {
        use host::Choice;
        let choices = [
            Choice::Computer(player, sai.clone()),
            Choice::Nation(player, nation),
            Choice::Faction(player, faction),
        ];
        for choice in choices {
            staged.choose(choice);
        }
        return;
    }
    let set = |map: &mut BTreeMap<u32, Id>, id: Option<Id>| match id {
        Some(id) => _ = map.insert(player, id),
        None => _ = map.remove(&player),
    };
    let slots = &mut lobby.slots;
    slots.computer(player, sai.clone());
    set(&mut slots.nations, nation);
    set(&mut slots.factions, faction);
}

fn choose_preset(
    activate: On<Activate>,
    choices: Query<&PresetChoice>,
    mut lobby: ResMut<Lobby>,
    staged: Option<ResMut<Staged>>,
    mut launches: ResMut<Launches>,
) {
    if let Ok(PresetChoice(preset)) = choices.get(activate.entity) {
        lobby.open = Open::Nothing;
        let sides = lobby.brief.as_ref().map(|b| shared_sides(b, preset));
        let choice = host::Choice::Preset {
            preset: preset.clone(),
            sides: sides.unwrap_or_default(),
        };
        if staged.as_ref().is_none_or(|s| s.hosting()) {
            let was = std::mem::replace(&mut lobby.preset, preset.clone());
            launches.chose_teams(&lobby);
            lobby.preset = was;
        }
        if share(staged, choice) {
            return;
        }
        let had = lobby.computer_players();
        lobby.preset = preset.clone();
        lobby.keep_person_playing();
        lobby.hand_out(had);
    }
}

fn launch(
    _: On<Activate>,
    lobby: Option<Res<Lobby>>,
    seed: Res<Seed>,
    mut launches: ResMut<Launches>,
    mut commands: Commands,
    mut next: ResMut<NextState<Screen>>,
) {
    let Some(lobby) = lobby else {
        return;
    };
    let Some((setup, title, description)) = lobby.setup(seed.get()) else {
        return;
    };
    launches.launched(&lobby, false);
    commands.insert_resource(Pending {
        title,
        description,
        pictures: None,
        person: lobby.person,
        from_menu: true,
        mission: false,
        back: Some(Screen::Lobby),
        joined: None,
        setup,
    });
    next.set(Screen::Loading);
}

/// A side's gem in its colour, as the lobby marks it.
pub(crate) fn side_mark(gem: &crate::ui::Gem, rgb: [f32; 3]) -> impl Bundle {
    let node = Node {
        width: px(crate::ui::GEM),
        height: px(crate::ui::GEM),
        align_self: AlignSelf::Center,
        ..default()
    };
    crate::ui::side_mark(gem, rgb, node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::state::app::StatesPlugin;
    use map::Relation;

    /// A lobby with only its Exit button, which `answer` is pressed on
    /// once its question is up.
    fn exit_answering(answer: &str) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, confirm::ConfirmPlugin))
            .insert_state(Screen::Lobby)
            .add_sub_state::<MenuPage>()
            .insert_resource(confirm::Words::default())
            .insert_resource(Leaving::of(&data::Strings::default()))
            .init_resource::<TeamLabels>()
            .init_resource::<ButtonInput<KeyCode>>();
        app.world_mut()
            .spawn(crate::ui::button("Exit", crate::ui::Font::Large))
            .observe(ask_exit);
        app.update();
        press(&mut app, "Exit");
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        assert!(texts.iter(world).any(|t| t.0 == "Exit Staging?"));
        assert_eq!(
            *app.world().resource::<State<Screen>>().get(),
            Screen::Lobby
        );
        press(&mut app, answer);
        app.update();
        app
    }

    fn press(app: &mut App, words: &str) {
        let world = app.world_mut();
        let mut labels = world.query::<(&Text, &ChildOf)>();
        let found = labels.iter(world).find(|(text, _)| text.0 == words);
        let entity = found.expect("no such button").1.parent();
        world.trigger(Activate { entity });
        app.update();
    }

    #[test]
    fn exit_asks_first_and_ok_leaves() {
        let app = exit_answering("Ok");
        assert_eq!(
            *app.world().resource::<State<Screen>>().get(),
            Screen::MainMenu
        );
        assert_eq!(
            *app.world().resource::<State<MenuPage>>().get(),
            MenuPage::NewGame
        );
    }

    #[test]
    fn exit_cancelled_stays() {
        let app = exit_answering("Cancel");
        assert_eq!(
            *app.world().resource::<State<Screen>>().get(),
            Screen::Lobby
        );
    }

    fn player(id: u32, independent: bool, playable: bool) -> Player {
        Player {
            id,
            name: format!("kingdom_{id}"),
            color: "blue".into(),
            rgb: [0.0, 0.0, 1.0],
            team: None,
            independent,
            playable,
            required: false,
            ai_profile: None,
            default_defeat: true,
            outcome: Default::default(),
            won_by_cities: false,
            resigned: false,
            nation: None,
            faction: None,
            relations: vec![Relation::Neutral; 4],
            team_relations: Vec::new(),
            stockpile: 0.0,
            default_stockpile: false,
            stockpile_bonus: 0.0,
            technologies: Vec::new(),
            handicap: None,
            barred: Vec::new(),
        }
    }

    fn players() -> Vec<Player> {
        vec![
            player(10, false, false),
            player(11, true, false),
            player(12, false, true),
            player(13, false, true),
        ]
    }

    #[test]
    fn computers_play_every_side_but_the_persons() {
        use Control::*;
        let lineup = Lineup::new(&players(), Some(12));
        assert_eq!(lineup.0, vec![(10, Computer), (12, Person), (13, Computer)]);
        assert_eq!(lineup.person(), Some(12));
        let watching = Lineup::new(&players(), None);
        assert_eq!(
            watching.0,
            vec![(10, Computer), (12, Computer), (13, Computer)]
        );
        assert_eq!(watching.person(), None);
    }

    #[test]
    fn sides_start_with_the_chosen_handicap_else_the_maps() {
        let handicap = |id: &str, property: Option<&str>| Handicap {
            id: Id::from(id),
            glyph: None,
            name: None,
            description: String::new(),
            property: property.map(Id::from),
            extra: Default::default(),
        };
        let handicaps = Handicaps::new(vec![
            handicap("easy", Some("penalty")),
            handicap("medium", None),
            handicap("hard", Some("bonus")),
        ]);
        let (easy, hard) = (Id::from("easy"), Id::from("hard"));
        let shown = |chosen, map| handicaps.of(chosen, map).map(|h| h.id.as_str());
        assert_eq!(shown(None, None), Some("medium"));
        assert_eq!(shown(None, Some(&easy)), Some("easy"));
        assert_eq!(shown(Some(&hard), Some(&easy)), Some("hard"));

        let mut players = players();
        players[1].handicap = Some(hard.clone());
        players[3].handicap = Some(easy.clone());
        let chosen = BTreeMap::from([(10, hard.clone()), (12, easy.clone())]);
        // The lobby offers the person's side none.
        let chosen = computer_handicaps(&players, Some(12), &chosen);
        assert_eq!(chosen, BTreeMap::from([(10, hard.clone())]));
        let given: HashMap<u32, Id> = (host::side_handicaps(&players, &chosen, &handicaps.all)
            .into_iter())
        .filter_map(|(p, h)| Some((p, h.property?)))
        .collect();
        // The independent player gets none, even from the map.
        let bonus_and_penalty = [(10, Id::from("bonus")), (13, Id::from("penalty"))];
        assert_eq!(given, HashMap::from(bonus_and_penalty));
    }

    fn sai(id: &str, nation: &str, faction: &str, public: bool) -> Sai {
        Sai {
            id: Id::from(id),
            name: format!("{faction} AI"),
            nations: vec![Id::from(nation)],
            factions: vec![Id::from(faction)],
            public,
            easiest: false,
        }
    }

    #[test]
    fn the_lobby_offers_the_public_profiles() {
        let sais = Sais(vec![
            sai("chuikov_sai", "nation_rus", "chuikov", true),
            sai("rus_sai", "nation_rus", "zhukov", false),
        ]);
        let offered: Vec<&str> = sais.offered().map(|s| s.id.as_str()).collect();
        assert_eq!(offered, ["chuikov_sai"]);
    }

    #[test]
    fn a_dropped_slot_moves_the_person_or_the_hosts_own_computer_player() {
        // The person on 12, this machine's computer player on 10, another
        // machine's on 11, and 13 open.
        let lobby = Lobby {
            theirs: BTreeMap::from([(11, "Bob".into())]),
            slots: host::Slots {
                open: [13].into(),
                ..Default::default()
            },
            ..field_lobby()
        };
        // The person onto an open side or their machine's computer player.
        assert_eq!(lobby.dropped(12, 13, false), Some(Moved::Seat(13)));
        assert_eq!(lobby.dropped(12, 10, false), Some(Moved::Seat(10)));
        assert_eq!(lobby.dropped(12, 11, true), None);
        // Only the host moves its computer players, onto an open side or
        // the person's, never another machine's.
        assert_eq!(lobby.dropped(10, 13, true), Some(Moved::Shift(10, 13)));
        assert_eq!(lobby.dropped(10, 12, true), Some(Moved::Seat(10)));
        assert_eq!(lobby.dropped(10, 13, false), None);
        assert_eq!(lobby.dropped(10, 11, true), None);
        assert_eq!(lobby.dropped(11, 13, true), None);
        assert_eq!(lobby.dropped(12, 12, true), None);
    }

    #[test]
    fn team_chat_reaches_the_speakers_team_or_those_watching() {
        // 10 and 12 on the map's first team, 13 on its second, 11 on none.
        let mut players = players();
        players[0].team = Some(0);
        players[2].team = Some(0);
        players[3].team = Some(1);
        let mut lobby = field_lobby();
        if let Ok(brief) = &mut lobby.brief {
            brief.players = players;
        }
        assert!(lobby.hears_team(Some(10), Some(12)));
        assert!(!lobby.hears_team(Some(12), Some(13)));
        assert!(lobby.hears_team(None, None));
        assert!(!lobby.hears_team(None, Some(12)) && !lobby.hears_team(Some(12), None));
        // On no team, not even themselves.
        assert!(!lobby.hears_team(Some(11), Some(11)));
        // Each on their own in a free for all, on a map with no teams.
        if let Ok(brief) = &mut lobby.brief {
            brief.players.iter_mut().for_each(|p| p.team = None);
        }
        lobby.preset = Preset::free_for_all(2);
        assert!(!lobby.hears_team(Some(10), Some(12)));
    }

    /// A lobby for a map called Field with [`players`], the person on 12.
    pub(super) fn field_lobby() -> Lobby {
        Lobby {
            map: "field".into(),
            random: None,
            saved: None,
            brief: Ok(Brief {
                name: "Field".into(),
                description: String::new(),
                size: None,
                players: players(),
                teams: Vec::new(),
                rules: Default::default(),
                local: None,
                named: Vec::new(),
                titles: Default::default(),
                described: Default::default(),
            }),
            preset: Preset::Custom,
            person: Some(12),
            others: Vec::new(),
            theirs: BTreeMap::new(),
            slots: host::Slots::default(),
            rules: Default::default(),
            open: Open::Nothing,
        }
    }

    #[test]
    fn a_new_choice_places_everyone_by_where_they_stood_and_computers_keep_theirs() {
        let mut was = field_lobby();
        was.slots.computer(13, Some(Id::from("rommel_sai")));
        was.slots.owners.insert(13, 3);
        was.slots.nations = [(10, Id::from("usa")), (13, Id::from("germany"))].into();
        let mut fixed = player(22, false, true);
        fixed.nation = Some("japan".into());
        let mut now = field_lobby();
        if let Ok(brief) = &mut now.brief {
            let players = [player(20, false, true), player(21, false, true), fixed];
            brief.players = players
                .into_iter()
                .chain([player(23, false, false)])
                .collect();
        }
        let person = again::Holder {
            held: was.person,
            listed: None,
        };
        let (seats, slots) = now.placed_from(&was, &[person], &BTreeMap::new());
        // The person was first of the sides a person may take, and the
        // computer player second; the computer plays the side no person
        // may take, before and after.
        assert_eq!(seats, [Some(20)]);
        assert_eq!(slots.computers, [(21, Id::from("rommel_sai"))].into());
        assert_eq!(slots.owners, [(21, 3)].into());
        assert_eq!(slots.nations, [(21, Id::from("germany"))].into());
        // Nobody lands on the last side a person may take.
        assert_eq!(slots.open, [22].into());
    }

    #[test]
    fn computer_players_go_by_their_profiles_numbered_where_another_has_it() {
        let sais = Sais(vec![sai("zhukov_sai", "nation_rus", "Zhukov", true)]);
        let mut lobby = field_lobby();
        lobby.person = None;
        lobby.slots.computer(12, Some(Id::from("zhukov_sai")));
        lobby.slots.computer(13, Some(Id::from("zhukov_sai")));
        let names = BTreeMap::from([(12, "Zhukov AI".into()), (13, "Zhukov AI (1)".into())]);
        assert_eq!(lobby.computer_names(&sais, &[]), names);
        // Nor does one go by a person's name.
        let names = BTreeMap::from([(12, "Zhukov AI (1)".into()), (13, "Zhukov AI (2)".into())]);
        assert_eq!(lobby.computer_names(&sais, &["Zhukov AI"]), names);
        lobby.slots.computer(13, None);
        let names = BTreeMap::from([(12, "Zhukov AI".into()), (13, "Random".into())]);
        assert_eq!(lobby.computer_names(&sais, &[]), names);
    }

    #[test]
    fn a_computer_player_a_save_lists_by_name_takes_its_side_before_anyone_else_is_placed() {
        let mut was = field_lobby();
        was.slots.computer(13, Some(Id::from("zhukov_sai")));
        let mut now = field_lobby();
        if let Ok(brief) = &mut now.brief {
            brief.players = vec![player(20, false, true), player(21, false, true)];
        }
        let person = again::Holder {
            held: was.person,
            listed: None,
        };
        let listed = BTreeMap::from([(13, Some(20))]);
        let (seats, slots) = now.placed_from(&was, &[person], &listed);
        // The person stood first, but the computer player's saved side is
        // its own.
        assert_eq!(seats, [Some(21)]);
        assert_eq!(slots.computers, [(20, Id::from("zhukov_sai"))].into());
    }

    #[test]
    fn launch_lists_every_side_the_computer_plays_with_its_chosen_profile() {
        let lobby = Lobby {
            slots: host::Slots {
                computers: BTreeMap::from([
                    (10, Id::from("konev_sai")),
                    (12, Id::from("chuikov_sai")),
                ]),
                open: [11, 13].into(),
                ..Default::default()
            },
            ..field_lobby()
        };
        let (setup, _, _) = lobby.setup(1).unwrap();
        // The person's side has none, nor the one left open, nor the
        // independent one, open or not.
        let konev = Some(Id::from("konev_sai"));
        assert_eq!(setup.computers, BTreeMap::from([(10, konev)]));
        assert_eq!(setup.open, [13].into());
    }

    #[test]
    fn a_single_player_lobby_hands_every_open_side_to_a_computer_player() {
        let mut lobby = Lobby {
            slots: host::Slots {
                computers: [(13, Id::from("konev_sai"))].into(),
                open: [10].into(),
                ..Default::default()
            },
            ..field_lobby()
        };
        let had = lobby.computer_players();
        assert_eq!(had, [Some(Id::from("konev_sai"))]);
        lobby.hand_out(had);
        // The one there was takes the first side, a new one the next.
        assert_eq!(lobby.slots.computers, [(10, Id::from("konev_sai"))].into());
        assert!(lobby.computer(13) && lobby.slots.open.is_empty());
        assert!(!lobby.computer(12));
    }

    #[test]
    fn seating_moves_the_person() {
        use Control::*;
        let mut lineup = Lineup::new(&players(), Some(12));
        lineup.seat(Some(13));
        assert_eq!(lineup.0, vec![(10, Computer), (12, Computer), (13, Person)]);
        // An independent player has no seat, so the person watches.
        lineup.seat(Some(11));
        assert_eq!(lineup.person(), None);
    }

    #[test]
    fn plays_the_first_playable_side_unless_asked() {
        assert_eq!(default_person(&players(), Side(None)), Some(12));
        assert_eq!(default_person(&players(), Side(Some(3))), Some(13));
        assert_eq!(default_person(&players(), Side(Some(4))), None);
        let unplayable = vec![player(10, false, false)];
        assert_eq!(default_person(&unplayable, Side(None)), None);
    }

    #[test]
    fn a_save_is_played_as_the_side_it_marks_else_the_one_named_for_the_person() {
        let Ok(mut brief) = field_lobby().brief else {
            unreachable!()
        };
        assert_eq!(saved_person(&brief, "Ann"), Some(12));
        brief.named = vec![("Bob".into(), Some(10)), ("Ann".into(), Some(13))];
        assert_eq!(saved_person(&brief, "Ann"), Some(13));
        assert_eq!(saved_person(&brief, "Cy"), Some(12));
        // Listed with no side, they watch.
        brief.named.push(("Di".into(), None));
        assert_eq!(saved_person(&brief, "Di"), None);
        brief.local = Some(10);
        assert_eq!(saved_person(&brief, "Ann"), Some(10));
    }

    #[test]
    fn with_no_lobby_computers_take_every_side_but_the_persons() {
        let sides = computer_sides(&players(), Some(12));
        assert_eq!(sides, [(10, None), (13, None)].into());
        // Watching, every side.
        assert_eq!(computer_sides(&players(), None).len(), 3);
    }
}
