//! What the lobby lists, for either interface to draw: its team setup, and
//! its sides by team, with the controls for what can be done with each.

use bevy::ecs::observer::IntoEntityObserver;
use bevy::ecs::system::EntityCommands;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use data::{Id, Nation, Sai};
use map::Player;

use super::{
    ComputerChoice, FactionChoice, Flags, HandicapChoice, Handicaps, Holder, Lobby, LobbyScreen,
    NationChoice, Nations, Open, Opener, PresetChoice, Sais, SideChoice, SlotRow, TeamLabels,
    TeamRow, choose_computer, choose_faction, choose_handicap, choose_nation, choose_preset,
    choose_side, open_list,
};
use crate::Data;
use crate::components::{Control, ControlOf};
use crate::lan::Staged;
use crate::presets::Preset;
use crate::ui::{Chosen, Ink, Shown, slug};

/// What the lobby lists, as it was last described.
#[derive(Resource, Default)]
pub(super) struct Listed {
    pub teams: Option<Pick>,
    /// Why the map's sides can't be listed, where they can't.
    pub missing: Option<String>,
    pub rows: Vec<Row>,
}

/// A row of the list of sides.
pub(super) enum Row {
    Team(TeamHeader),
    Slot(Box<Slot>),
}

/// What's over a team's sides, or those watching.
pub(super) struct TeamHeader {
    pub heading: String,
    /// The control that joins it.
    pub join: Entity,
    /// Whether it can be joined now.
    pub joinable: bool,
    /// Whether it's over sides on no team, or those watching.
    pub kind: Heading,
    /// What it's called and takes dropped on it, but for those watching.
    pub team: Option<(String, TeamRow)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heading {
    Team,
    NoTeam,
    Observers,
}

/// A side, or someone with none.
#[derive(Default)]
pub(super) struct Slot {
    pub side: Option<Place>,
    /// Who's there.
    pub who: Pick,
    /// The nation and the faction played, unless nobody plays it.
    pub plays: Option<[Pick; 2]>,
    pub handicap: Option<Pick>,
    /// The person there, in a game between machines.
    pub guest: Option<host::Guest>,
    /// Whether it's the person whose machine runs the game.
    pub runs: bool,
    /// Whether it's the viewer's own.
    pub own: bool,
    /// Whether they and the viewer have an offer to trade sides between
    /// them.
    pub offered: bool,
    pub actions: Vec<(Act, Entity)>,
}

/// Which side a [`Slot`] is.
pub(super) struct Place {
    /// What its row is called.
    pub called: String,
    pub rgb: [f32; 3],
    pub row: SlotRow,
}

/// Something shown, and the list it's chosen from where it's the viewer's
/// to choose.
#[derive(Default)]
pub(super) struct Pick {
    pub shown: Shown,
    /// Whether the map settles it, for nobody to choose.
    pub settled: bool,
    pub list: Option<List>,
}

/// A list to choose from, and the control that opens it.
pub(super) struct List {
    /// What the opener is called, and its choices after it.
    pub id: String,
    pub opener: Entity,
    /// What's offered while it's open.
    pub choices: Option<Vec<Offer>>,
}

/// One of a [`List`]'s choices.
pub(super) struct Offer {
    pub key: String,
    pub control: Entity,
    pub shown: Shown,
}

impl Pick {
    fn fixed(shown: impl Into<Shown>) -> Pick {
        Pick {
            shown: shown.into(),
            ..default()
        }
    }

    /// One the map settles.
    fn settled(shown: Shown) -> Pick {
        Pick {
            settled: true,
            ..Pick::fixed(shown)
        }
    }
}

/// What a button in a [`Slot`]'s row does.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Act {
    Rename,
    Kick,
    Whisper,
    AcceptSwap,
    RejectSwap,
    CancelSwap,
    OfferSwap,
    Observe,
    MoveHere,
    SwapWithComputer,
}

impl Act {
    fn words(self) -> &'static str {
        match self {
            Act::Rename => "Name",
            Act::Kick => "Kick",
            Act::Whisper => "Whisper",
            Act::AcceptSwap => "Accept",
            Act::RejectSwap => "Reject",
            Act::CancelSwap => "Cancel",
            Act::OfferSwap | Act::MoveHere | Act::SwapWithComputer => "Swap",
            Act::Observe => "Observer",
        }
    }

    /// What the pointer over it is told.
    pub fn hint(self) -> Option<&'static str> {
        Some(match self {
            Act::Rename => "Change player name",
            Act::Kick => return None,
            Act::Whisper => "Whisper to player",
            Act::AcceptSwap => "Accept offer to swap slots",
            Act::RejectSwap => "Reject offer to swap slots",
            Act::CancelSwap => "Cancel offer to swap slots",
            Act::OfferSwap => "Offer to swap slots with player",
            Act::Observe => "Switch to observer",
            Act::MoveHere => "Switch to this slot",
            Act::SwapWithComputer => "Swap slots with AI player",
        })
    }
}

/// A control for something listed, which goes as the lobby's next
/// described.
#[derive(Component)]
pub(super) struct ForListed;

/// Adds controls to the lobby.
struct Describing<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    screen: Entity,
}

impl Describing<'_, '_, '_> {
    fn control(&mut self, id: impl Into<String>, words: impl Into<String>) -> EntityCommands<'_> {
        self.commands.spawn((
            Control::new(id, words),
            ForListed,
            ControlOf(self.screen),
            Visibility::default(),
        ))
    }

    /// A control that `on` answers.
    fn button<M>(
        &mut self,
        id: impl Into<String>,
        words: &str,
        which: impl Bundle,
        on: impl IntoEntityObserver<M>,
    ) -> Entity {
        self.control(id, words).insert(which).observe(on).id()
    }

    /// A button in a slot's row.
    fn act<M>(
        &mut self,
        slot: &mut Slot,
        act: Act,
        id: impl Into<String>,
        which: impl Bundle,
        on: impl IntoEntityObserver<M>,
    ) {
        let button = self.button(id, act.words(), (act, which), on);
        slot.actions.push((act, button));
    }

    /// What opens the list `opens`, showing `shown`, and while `open` the
    /// `choices` in it, each by its key, that `choose` answers.
    fn list<C: Bundle, M>(
        &mut self,
        id: String,
        (opens, open): (Open, bool),
        shown: Shown,
        choices: impl Iterator<Item = (String, C, Shown)>,
        choose: impl IntoEntityObserver<M> + Copy,
    ) -> Pick {
        let opener = self.button(id.clone(), said(&shown), Opener(opens), open_list);
        let choices = open.then(|| {
            choices
                .map(|(key, choice, shown)| {
                    let id = format!("{id}.{key}");
                    let control = self.button(id, said(&shown), choice, choose);
                    Offer {
                        key,
                        control,
                        shown,
                    }
                })
                .collect()
        });
        Pick {
            shown,
            list: Some(List {
                id,
                opener,
                choices,
            }),
            ..default()
        }
    }
}

/// What `shown` says: its words, or what's told of its picture.
fn said(shown: &Shown) -> &str {
    match shown.words.is_empty() {
        true => shown.hint.as_deref().unwrap_or_default(),
        false => &shown.words,
    }
}

/// Describes the team setup and the sides afresh.
#[allow(clippy::too_many_arguments)]
pub(super) fn describe(
    mut commands: Commands,
    lobby: Res<Lobby>,
    screen: Single<Entity, With<LobbyScreen>>,
    old: Query<Entity, With<ForListed>>,
    mut listed: ResMut<Listed>,
    (data, labels): (Res<Data>, Res<TeamLabels>),
    (nations, flags): (Res<Nations>, Res<Flags>),
    (handicaps, sais): (Res<Handicaps>, Res<Sais>),
    (staged, nickname): (Option<Res<Staged>>, Res<crate::Nickname>),
) {
    for control in &old {
        commands.entity(control).despawn();
    }
    let mut on = Describing {
        commands: &mut commands,
        screen: *screen,
    };
    let most = data.0.team_setups_listed();
    let teams = Some(team_setups(&mut on, &lobby, &labels.0, most));
    let hosting = staged.as_ref().is_some_and(|s| s.hosting());
    let brief = match &lobby.brief {
        Ok(brief) => brief,
        Err(e) => {
            // Without the map its sides can't be listed, but who's in the
            // game can, and how much of the map is on its way.
            let guests = staged.iter().flat_map(|s| &s.entry.staging().guests);
            let rows = guests.map(|guest| {
                let mut slot = person(guest);
                kick(&mut on, &mut slot, guest, hosting);
                Row::Slot(Box::new(slot))
            });
            *listed = Listed {
                teams,
                missing: Some(e.clone()),
                rows: rows.collect(),
            };
            return;
        }
    };
    let view = View {
        lobby: &lobby,
        nations: &nations.0,
        flags: &flags,
        handicaps: &handicaps,
        sais: &sais,
        sides: brief.sides().collect(),
        staging: staged.as_ref().map(|s| (s.entry.staging(), s.entry.me())),
        hosting,
        nickname: &nickname.0,
    };
    let mut rows = Vec::new();
    for (heading, members) in lobby.teams() {
        rows.push(Row::Team(team_header(&mut on, &view, heading, &members)));
        for i in members.iter().filter_map(|&id| view.number(id)) {
            rows.push(Row::Slot(Box::new(side(&mut on, &view, i))));
        }
    }
    observers(&mut on, &view, &mut rows);
    *listed = Listed {
        teams,
        missing: None,
        rows,
    };
}

/// The team setup, and those worked out for the map to choose from, the
/// chosen one among them.
fn team_setups(
    on: &mut Describing,
    lobby: &Lobby,
    labels: &crate::presets::Labels,
    most: usize,
) -> Pick {
    let mut offered = match &lobby.brief {
        Ok(brief) => Preset::offered(&brief.players, brief.teams.len(), most),
        Err(_) => Vec::new(),
    };
    if lobby.brief.is_ok() && !offered.contains(&lobby.preset) {
        offered.push(lobby.preset.clone());
    }
    let choices = offered.into_iter().map(|preset| {
        let label = preset.label(labels);
        let chosen = Chosen(preset == lobby.preset);
        (
            slug(&label),
            (PresetChoice(preset), chosen),
            Shown::from(label),
        )
    });
    let open = lobby.open == Open::Presets && lobby.brief.is_ok();
    on.list(
        "lobby.preset".into(),
        (Open::Presets, open),
        lobby.preset.label(labels).into(),
        choices,
        choose_preset,
    )
}

/// What the rows are described from.
struct View<'a> {
    lobby: &'a Lobby,
    nations: &'a [Nation],
    flags: &'a Flags,
    handicaps: &'a Handicaps,
    sais: &'a Sais,
    sides: Vec<&'a Player>,
    /// The game being staged over the network, and the viewer's client in it.
    staging: Option<(&'a host::Staging, u32)>,
    hosting: bool,
    /// What the person playing alone goes by.
    nickname: &'a str,
}

impl View<'_> {
    /// Where side `id` comes among the brief's sides.
    fn number(&self, id: u32) -> Option<usize> {
        self.sides.iter().position(|p| p.id == id)
    }

    /// Whether a person may move to side `id`.
    fn movable(&self, id: u32) -> bool {
        match self.staging {
            Some((s, _)) => s.sides.contains(&id),
            None => self.number(id).is_some_and(|i| self.sides[i].playable),
        }
    }
}

/// The control that joins a team by moving the person to `to`, or none
/// where they can't.
fn join(on: &mut Describing, id: String, to: Option<SideChoice>) -> (Entity, bool) {
    let mut button = on.control(id, "Join Team");
    let joinable = to.is_some();
    match to {
        Some(to) => _ = button.insert(to).observe(choose_side),
        None => _ = button.insert(InteractionDisabled),
    }
    (button.id(), joinable)
}

/// A team's `heading` over its `members`, with the button to join it.
fn team_header(on: &mut Describing, view: &View, heading: String, members: &[u32]) -> TeamHeader {
    let lobby = view.lobby;
    // Joining a team takes its first side nobody holds.
    let joined = lobby.person.is_some_and(|p| members.contains(&p));
    let free = members.iter().find(|&&p| lobby.empty(p) && view.movable(p));
    let free = free.copied();
    let called = slug(&heading);
    let kind = match heading.as_str() {
        super::NO_TEAM | super::FREE_FOR_ALL => Heading::NoTeam,
        _ => Heading::Team,
    };
    let to = free.filter(|_| !joined).map(|side| SideChoice(Some(side)));
    let (join, joinable) = join(on, format!("lobby.join.{called}"), to);
    let row = TeamRow {
        members: members.to_vec(),
        free,
    };
    TeamHeader {
        heading,
        join,
        joinable,
        kind,
        team: Some((format!("lobby.team.{called}"), row)),
    }
}

/// The `i`th side: who plays it, what they play, and what the viewer may do
/// with it.
fn side(on: &mut Describing, view: &View, i: usize) -> Slot {
    let (lobby, staging) = (view.lobby, view.staging);
    let player = view.sides[i];
    let id = player.id;
    let side = format!("lobby.side{}", i + 1);
    let holder = staging.and_then(|(s, _)| s.guests.iter().find(|g| g.side == Some(id)));
    let computer = holder.is_none() && lobby.computer(id);
    let empty = lobby.empty(id);
    let profile = lobby.profile(view.sais, id);
    // Anyone may put a computer player on an open side, and changes their
    // own; others' are shown with whose machine they belong to.
    let who = match (holder, lobby.theirs.get(&id)) {
        (Some(guest), _) => Pick::fixed(guest.name.clone()),
        (None, _) if !computer && !empty => Pick::fixed(view.nickname),
        (None, Some(owner)) => {
            let name = profile.map_or("Random", |s| s.name.as_str());
            Pick::fixed(format!("{name} ({owner})"))
        }
        (None, None) => computers(on, lobby, (player, &side), view.sais),
    };
    let mut slot = Slot {
        side: Some(Place {
            called: side.clone(),
            rgb: player.rgb,
            row: SlotRow {
                id,
                movable: view.movable(id),
            },
        }),
        who,
        // Nobody plays a side left open, so nothing is chosen for it, but
        // one the map requires or settles anything of says what it has.
        plays: (!empty || player.required || player.nation.is_some() || player.faction.is_some())
            .then(|| nation_and_faction(on, view, (player, &side), profile)),
        guest: holder.cloned(),
        runs: match staging {
            Some(_) => holder.is_some_and(|g| g.host),
            None => lobby.person == Some(id),
        },
        own: lobby.person == Some(id),
        ..default()
    };
    if let Some(guest) = holder {
        kick(on, &mut slot, guest, view.hosting);
        if let Some((staging, me)) = staging {
            if guest.client == me {
                rename(on, &mut slot, format!("{side}.name"));
            } else {
                whisper(on, &mut slot, guest, format!("{side}.whisper"));
                offers(on, &mut slot, staging, me, guest, &side);
            }
        }
    } else if computer && lobby.saved.is_none() {
        // A saved game's sides keep what they had.
        slot.handicap = handicap(on, view, player, &side);
    }
    // Whoever runs the host puts out other machines' computer players.
    if view.hosting && lobby.theirs.contains_key(&id) {
        let kick = move |_: On<Activate>, mut staged: ResMut<Staged>| {
            staged.choose(host::Choice::Open(id));
        };
        on.act(&mut slot, Act::Kick, format!("{side}.kick"), (), kick);
    }
    // The person stops playing to watch, where watching is allowed.
    if lobby.person == Some(id) && staging.is_none_or(|(s, _)| s.observers) {
        let id = format!("{side}.observer");
        on.act(&mut slot, Act::Observe, id, SideChoice(None), choose_side);
    }
    // The person can move to a side no other person takes, trading places
    // with their own computer player.
    if (lobby.mine(id) || empty) && view.movable(id) {
        let act = match empty {
            true => Act::MoveHere,
            false => Act::SwapWithComputer,
        };
        let to = SideChoice(Some(id));
        on.act(&mut slot, act, format!("{side}.seat"), to, choose_side);
    }
    slot
}

/// The nation and faction `player` plays on slot `side`.
fn nation_and_faction(
    on: &mut Describing,
    view: &View,
    (player, side): (&Player, &str),
    profile: Option<&Sai>,
) -> [Pick; 2] {
    let (lobby, all) = (view.lobby, view.nations);
    let id = player.id;
    let nation = (player.nation.as_deref()).or(lobby.slots.nations.get(&id).map(Id::as_str));
    // The game shows a side's nation by its flag alone, naming it only in
    // the list to choose from.
    let flag = Shown {
        icon: view.flags.of(nation),
        words: String::new(),
        hint: Some(nation.map_or("Random".into(), |n| name_of(all, n))),
        ink: None,
    };
    // Only the machine a computer player belongs to marks what its profile
    // doesn't list.
    let owned = profile.filter(|_| lobby.mine(id));
    // Only what's the viewer's to choose opens a list.
    let ours = view.staging.is_none() || lobby.person == Some(id) || lobby.mine(id);
    let ours = ours && !lobby.empty(id);
    let plays = match (&player.nation, ours) {
        (Some(_), _) => Pick::settled(flag),
        (None, false) => Pick::fixed(flag),
        (None, true) => nations(on, lobby, (id, side, owned), flag, all),
    };
    // A random nation's faction is random too.
    let nation = nation.and_then(|n| all.iter().find(|a| a.id.as_str() == n));
    let fixed = player.faction.as_deref().map(Id::from);
    let fixed = fixed.or_else(|| {
        let chosen = lobby.slots.factions.get(&id).cloned();
        (!ours).then_some(chosen).flatten()
    });
    let led = match (fixed, nation) {
        // None to choose between, or to name.
        (None, Some(nation)) if !nation.factions.iter().any(|f| f.public) => {
            Pick::settled(Shown::default())
        }
        (None, Some(nation)) if ours => factions(on, lobby, (id, side, owned), &nation.factions),
        (fixed, nation) => {
            let faction =
                fixed.and_then(|f| nation.and_then(|n| n.factions.iter().find(|g| g.id == f)));
            Pick {
                settled: player.faction.is_some(),
                ..Pick::fixed(Shown {
                    words: faction.map_or("Random".into(), |g| g.short_name.clone()),
                    ink: Some(Ink::Muted),
                    ..default()
                })
            }
        }
    };
    [plays, led]
}

/// Those watching, under a header of their own whose Join Team takes the
/// viewer off their side.
fn observers(on: &mut Describing, view: &View, rows: &mut Vec<Row>) {
    let lobby = view.lobby;
    let to = lobby.person.map(|_| SideChoice(None));
    let (join, joinable) = join(on, "lobby.join.observers".into(), to);
    rows.push(Row::Team(TeamHeader {
        heading: "Observers".into(),
        join,
        joinable,
        kind: Heading::Observers,
        team: None,
    }));
    let Some((staging, me)) = view.staging else {
        // Played alone, the one person.
        if lobby.person.is_none() {
            rows.push(Row::Slot(Box::new(Slot {
                who: Pick::fixed(view.nickname),
                own: true,
                ..default()
            })));
        }
        return;
    };
    for guest in staging.guests.iter().filter(|g| g.side.is_none()) {
        let mut slot = person(guest);
        kick(on, &mut slot, guest, view.hosting);
        slot.own = guest.client == me;
        if slot.own {
            rename(on, &mut slot, "lobby.observers.name".into());
        } else {
            let id = format!("lobby.observers.{}.whisper", slug(&guest.name));
            whisper(on, &mut slot, guest, id);
        }
        rows.push(Row::Slot(Box::new(slot)));
    }
}

/// The slot of a person with no side.
fn person(guest: &host::Guest) -> Slot {
    Slot {
        who: Pick::fixed(guest.name.clone()),
        runs: guest.host,
        guest: Some(guest.clone()),
        ..default()
    }
}

/// The host's button that puts `guest` out of the game.
fn kick(on: &mut Describing, slot: &mut Slot, guest: &host::Guest, hosting: bool) {
    if !hosting || guest.host {
        return;
    }
    let client = guest.client;
    let kick = move |_: On<Activate>, mut staged: ResMut<Staged>| {
        staged.choose(host::Choice::Kick(client));
    };
    let id = format!("lobby.kick.{}", slug(&guest.name));
    on.act(slot, Act::Kick, id, (), kick);
}

/// The button in the viewer's own `slot` that asks what they'll go by.
fn rename(on: &mut Describing, slot: &mut Slot, id: String) {
    on.act(slot, Act::Rename, id, (), crate::naming::ask_change);
}

/// The button that has the next line typed go to `guest` alone.
fn whisper(on: &mut Describing, slot: &mut Slot, guest: &host::Guest, id: String) {
    let to = crate::staging::WhisperTo(guest.client);
    on.act(slot, Act::Whisper, id, to, crate::staging::whisper_to);
}

/// The mark and buttons for offers to trade sides between the person at
/// `me` and `guest`, on `guest`'s `slot`, called `side`. Only someone on a
/// side may offer.
fn offers(
    on: &mut Describing,
    slot: &mut Slot,
    staging: &host::Staging,
    me: u32,
    guest: &host::Guest,
    side: &str,
) {
    let them = guest.client;
    slot.offered = staging.offered(me, them);
    if staging.guest(me).is_none_or(|g| g.side.is_none()) {
        return;
    }
    let mut buttons = Vec::new();
    if staging.offers.contains(&(them, me)) {
        let answer = |yes| host::Choice::Answer(them, yes);
        buttons.push((Act::AcceptSwap, "accept", answer(true)));
        buttons.push((Act::RejectSwap, "reject", answer(false)));
    }
    let offer = |up| host::Choice::Offer(them, up);
    buttons.push(match staging.offers.contains(&(me, them)) {
        true => (Act::CancelSwap, "cancel", offer(false)),
        false => (Act::OfferSwap, "offer", offer(true)),
    });
    for (act, name, choice) in buttons {
        let choose = move |_: On<Activate>, mut staged: ResMut<Staged>| {
            staged.choose(choice.clone());
        };
        on.act(slot, act, format!("{side}.{name}"), (), choose);
    }
}

/// What a choice of a nation, a faction or a handicap is called after its
/// list: its id in the data, or `random` for none.
fn key(id: Option<&Id>) -> String {
    id.map_or("random".into(), |id| slug(id.as_str()))
}

/// What a nation is called, by id.
fn name_of(nations: &[Nation], id: &str) -> String {
    let nation = nations.iter().find(|n| n.id.as_str() == id);
    nation.map_or_else(|| id.to_string(), |n| n.name.clone())
}

/// A side's nation, `label` saying which.
fn nations(
    on: &mut Describing,
    lobby: &Lobby,
    (player, side, profile): (u32, &str, Option<&Sai>),
    label: Shown,
    nations: &[Nation],
) -> Pick {
    let listed = profile.map(|s| s.nations.as_slice());
    let choices = nations.iter().map(|n| (Some(n.id.clone()), n.name.clone()));
    let choices = std::iter::once((None, "Random".to_string())).chain(choices);
    let all: Vec<Id> = nations.iter().map(|n| n.id.clone()).collect();
    let chosen = lobby.slots.nations.get(&player);
    let choices = choices.map(|(n, name)| {
        let shown = unlisted(listed, &all, n.as_ref(), name);
        let chosen = Chosen(chosen == n.as_ref());
        (key(n.as_ref()), (NationChoice(player, n), chosen), shown)
    });
    let list = Open::Nations(player);
    on.list(
        format!("{side}.nation"),
        (list, lobby.open == list),
        label,
        choices,
        choose_nation,
    )
}

/// A nation or faction in its list, `name` in red where its side's
/// computer player's profile `listed` others but not it, and "Random" (a
/// `choice` of none) where it doesn't list every one of `all`; still to be
/// chosen.
fn unlisted(listed: Option<&[Id]>, all: &[Id], choice: Option<&Id>, name: String) -> Shown {
    let has = |id: &Id| listed.is_none_or(|l| l.is_empty() || l.contains(id));
    let red = match choice {
        Some(id) => !has(id),
        None => !all.iter().all(has),
    };
    Shown {
        words: name,
        ink: red.then_some(Ink::Warn),
        ..default()
    }
}

/// What a side left open reads as, saying so where the map requires it.
fn open_label(player: &Player) -> String {
    match player.required {
        true => "Open (Required)".into(),
        false => "Open".into(),
    }
}

/// The profile of a side the computer plays.
fn computers(
    on: &mut Describing,
    lobby: &Lobby,
    (player, side): (&Player, &str),
    sais: &Sais,
) -> Pick {
    let id = player.id;
    let label = match lobby.profile(sais, id) {
        _ if lobby.empty(id) => open_label(player),
        Some(sai) => sai.name.clone(),
        None => "Random".into(),
    };
    let offered = (sais.offered()).map(|s| {
        let name = s.name.clone();
        (key(Some(&s.id)), Holder::Computer(Some(s.id.clone())), name)
    });
    let open = ("open".to_string(), Holder::Open, "Open".to_string());
    let random = (key(None), Holder::Computer(None), "Random".to_string());
    let choices = [open, random].into_iter().chain(offered);
    let choices =
        choices.map(|(key, holder, name)| (key, ComputerChoice(id, holder), Shown::from(name)));
    let list = Open::Computers(id);
    on.list(
        format!("{side}.computer"),
        (list, lobby.open == list),
        label.into(),
        choices,
        choose_computer,
    )
}

/// The handicap of a side the computer plays, if the data has any.
fn handicap(on: &mut Describing, view: &View, player: &Player, side: &str) -> Option<Pick> {
    let (lobby, handicaps) = (view.lobby, view.handicaps);
    let id = player.id;
    let had = handicaps.of(lobby.slots.handicaps.get(&id), player.handicap.as_ref())?;
    // Another machine's computer player's is shown but not chosen here.
    if !lobby.mine(id) {
        return Some(Pick::fixed(handicaps.shown(had)));
    }
    let choices = (handicaps.all.iter()).map(|h| {
        let choice = HandicapChoice(id, h.id.clone());
        (key(Some(&h.id)), choice, handicaps.shown(h))
    });
    let list = Open::Handicaps(id);
    Some(on.list(
        format!("{side}.handicap"),
        (list, lobby.open == list),
        handicaps.shown(had),
        choices,
        choose_handicap,
    ))
}

/// A side's faction, of those of its nation's `factions` the lobby offers.
fn factions(
    on: &mut Describing,
    lobby: &Lobby,
    (player, side, profile): (u32, &str, Option<&Sai>),
    factions: &[data::Faction],
) -> Pick {
    let listed = profile.map(|s| s.factions.as_slice());
    let chosen = lobby.slots.factions.get(&player);
    let chosen = chosen.and_then(|id| factions.iter().find(|g| g.id == *id));
    let label = chosen.map_or("Random".into(), |g| g.short_name.clone());
    let mut offered: Vec<_> = factions.iter().filter(|g| g.public).collect();
    offered.sort_by_cached_key(|g| g.short_name.to_lowercase());
    let all: Vec<Id> = offered.iter().map(|g| g.id.clone()).collect();
    let choices = offered
        .into_iter()
        .map(|g| (Some(g.id.clone()), g.short_name.clone()));
    let choices = std::iter::once((None, "Random".to_string())).chain(choices);
    let choices = choices.map(|(g, name)| {
        let shown = unlisted(listed, &all, g.as_ref(), name);
        (key(g.as_ref()), FactionChoice(player, g), shown)
    });
    let list = Open::Factions(player);
    on.list(
        format!("{side}.general"),
        (list, lobby.open == list),
        label.into(),
        choices,
        choose_faction,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profiles_lists_mark_in_red_what_it_does_not_list() {
        let (rus, usa) = (Id::from("nation_rus"), Id::from("nation_usa"));
        let all = [rus.clone(), usa.clone()];
        let red = |listed: Option<&[Id]>, choice: Option<&Id>| {
            unlisted(listed, &all, choice, String::new()).ink == Some(Ink::Warn)
        };
        let russian = [rus.clone()];
        assert!(!red(Some(&russian), Some(&rus)));
        assert!(red(Some(&russian), Some(&usa)));
        assert!(red(Some(&russian), None));
        // Listing every one, none, or with no profile, nothing is.
        assert!(!red(Some(&all), None));
        assert!(!red(Some(&[]), Some(&usa)));
        assert!(!red(None, None));
    }
}
