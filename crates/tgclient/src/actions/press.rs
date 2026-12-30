//! Pressing a button, by the pointer, its hotkey or the driver, and the
//! order or page it gives.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use tgdata::{CommandId, Id};

use crate::company_editor::{self, Board, Editor, Open};
use crate::control_groups::ControlGroups;
use crate::favourites::{self, Favourites};
use crate::intent::{Asked, Intent};
use crate::messages::{About, Failed};
use crate::{Local, Orders, Screen, Selection, Sim};

use super::card_buttons::{AimedFor, CARD_BUTTON, CardOrder, card_order};
use super::layout::{allies, builds, told_refused, upgrades};
use super::looks::{Looks, Recruit, TeamCommand};
use super::menu::{Action, Actions};
use super::tips::fill;
use super::{
    AIR_ATTACK, AIR_RECON, Aim, BUILD_STRUCTURE, CANCEL_FLARE, CANCEL_LOOK, COMMISSION, CONSTRUCT,
    DEPLOY, DEPLOY_TO_LOCATION, ESCORT_OFF, ESCORT_ON, Entry, Give, Menu, ORDERS, PACK, Page,
    RALLY, RECALL, RESEARCH, Refusal, SALLY_FORTH, SELECT_ALLY, SELL, SLOTS, Shown, TEAM_CANCEL,
    TEAM_CHAT, TEAM_COMMANDS, TEAM_REPORT, Target, UPGRADE, WIDGET,
};

/// What the entries that are indexes are into, for the selection.
#[derive(Clone, Copy, Default)]
pub(crate) struct Lists<'a> {
    pub(crate) menu: &'a [Recruit],
    pub(crate) builds: &'a [Id],
    pub(crate) upgrades: &'a [Id],
    pub(crate) team: &'a [TeamCommand],
    pub(crate) researches: &'a [tgdata::Research],
}

/// What the game's hotkeys call what a button does: the [`Intent`]s that
/// press it, besides its own by its slot.
pub(crate) fn bound(entry: Entry, page: Page, lists: Lists) -> Vec<String> {
    let Lists {
        menu,
        builds,
        upgrades,
        team,
        researches,
    } = lists;
    let command = |ids: CommandId| format!("ActorCommand {ids}");
    match entry {
        Entry::Order(i) => vec![command(ORDERS[i].0.clone())],
        Entry::Cancel if matches!(page, Page::Menu(_)) => vec!["CancelRecruit".into()],
        Entry::Cancel => vec!["ActorCommandCancel".into()],
        Entry::Open(Menu::Deploy) => vec![command(DEPLOY)],
        Entry::Open(Menu::Location) => vec![command(DEPLOY_TO_LOCATION)],
        Entry::Open(Menu::Commission) => vec![command(COMMISSION)],
        Entry::Open(Menu::Research) => vec![command(RESEARCH)],
        Entry::Open(Menu::Build) => vec![command(CONSTRUCT)],
        Entry::Open(Menu::Structures) => vec![command(BUILD_STRUCTURE)],
        Entry::Recruit(i) => vec![format!("ActorDataSelectCommand {}", menu[i].id)],
        Entry::Research(i) => {
            let technology = researches.get(i).map(|r| r.technology.as_str());
            vec![format!(
                "PropertyDataSelectCommand {}",
                technology.unwrap_or("")
            )]
        }
        Entry::Pack => vec![command(PACK)],
        Entry::Sell => vec![command(SELL)],
        Entry::Rally => vec![command(RALLY)],
        Entry::AirAttack => vec![command(AIR_ATTACK)],
        Entry::AirRecon => vec![command(AIR_RECON)],
        // Either switch, whichever shows.
        Entry::Escort => vec![command(ESCORT_ON), command(ESCORT_OFF)],
        Entry::Sally(_) => vec![command(SALLY_FORTH), command(RECALL)],
        Entry::CommandAll => vec!["CommandAll".into()],
        Entry::Build(i) | Entry::Structure(i) => {
            let template = builds.get(i).map_or("", Id::as_str);
            vec![format!("ActorDataSelectCommand {template}")]
        }
        Entry::Upgrade(i) => {
            let template = upgrades.get(i).map_or("", Id::as_str);
            vec![format!("ActorDataUpgradeCommand {template}")]
        }
        Entry::CancelSite => vec![command(CANCEL_LOOK)],
        Entry::CancelFlare => vec![command(CANCEL_FLARE)],
        Entry::CustomCompany => vec![favourites::CUSTOM.into()],
        Entry::ResetFavourites => vec![favourites::RESET.into()],
        Entry::TeamCommands => vec![TEAM_COMMANDS.into()],
        Entry::AllAllies => vec![SELECT_ALLY.into()],
        // Keys reach only the first nine.
        Entry::Ally(n) => vec![format!("{SELECT_ALLY} {}", n + 1)],
        Entry::Team(i) => {
            let ids = team.get(i).map_or("", |t| t.ids.as_str());
            vec![format!("TeamCommand {ids}")]
        }
        Entry::TeamCancel => vec![TEAM_CANCEL.into()],
    }
}

/// Whether `action` is still what the selection's menus have in its place:
/// it was offered last frame, and the selection may have changed since.
fn stands(action: &Action, lists: Lists) -> bool {
    match action.entry {
        Entry::Recruit(i) if i >= lists.menu.len() => false,
        entry @ (Entry::Recruit(_)
        | Entry::Research(_)
        | Entry::Build(_)
        | Entry::Structure(_)
        | Entry::Upgrade(_)) => bound(entry, Page::Orders, lists) == action.carries,
        _ => true,
    }
}

/// What a script calls the button holding `entry`, by what it does in the
/// data's own words: `action.` and its command, then for an entry of a
/// menu, the template or technology it's for. Both interfaces' grids go by
/// it, so a script works with either.
pub(crate) fn called(
    entry: Entry,
    lists: Lists,
    (allies, escorted): (&[String], bool),
) -> Option<String> {
    let Lists {
        menu,
        builds,
        upgrades,
        team,
        researches,
    } = lists;
    let command = |ids: &CommandId| ids.as_str().to_string();
    let parts: Vec<String> = match entry {
        Entry::Order(i) => vec![command(&ORDERS[i].0)],
        Entry::Cancel | Entry::TeamCancel => vec!["cancel".into()],
        // A script recruits the same way in both games.
        Entry::Open(Menu::Deploy | Menu::Commission) => vec![command(&DEPLOY)],
        Entry::Open(Menu::Location) => vec![command(&DEPLOY_TO_LOCATION)],
        Entry::Open(Menu::Research) => vec![command(&RESEARCH)],
        Entry::Open(Menu::Build) => vec![command(&CONSTRUCT)],
        Entry::Open(Menu::Structures) => vec![command(&BUILD_STRUCTURE)],
        Entry::Recruit(i) => {
            let recruit = menu.get(i)?;
            let opens = match recruit.menu {
                Menu::Location => DEPLOY_TO_LOCATION,
                _ => DEPLOY,
            };
            vec![command(&opens), recruit.id.clone()]
        }
        Entry::Research(i) => vec![
            command(&RESEARCH),
            researches.get(i)?.technology.to_string(),
        ],
        Entry::Pack => vec![command(&PACK)],
        Entry::Sell => vec![command(&SELL)],
        Entry::Rally => vec![command(&RALLY)],
        Entry::AirAttack => vec![command(&AIR_ATTACK)],
        Entry::AirRecon => vec![command(&AIR_RECON)],
        // The switch that shows, which turns it the other way.
        Entry::Escort => vec![command(if escorted { &ESCORT_OFF } else { &ESCORT_ON })],
        Entry::Sally(on) => vec![command(if on { &SALLY_FORTH } else { &RECALL })],
        Entry::CommandAll => vec!["command_all".into()],
        Entry::Build(i) => vec![command(&CONSTRUCT), builds.get(i)?.to_string()],
        Entry::Structure(i) => vec![command(&BUILD_STRUCTURE), builds.get(i)?.to_string()],
        Entry::Upgrade(i) => vec![command(&UPGRADE), upgrades.get(i)?.to_string()],
        Entry::CancelSite => vec![command(&CANCEL_LOOK)],
        Entry::CancelFlare => vec![command(&CANCEL_FLARE)],
        Entry::CustomCompany => vec!["custom_company".into()],
        Entry::ResetFavourites => vec!["reset_favorites".into()],
        Entry::TeamCommands => vec!["team".into()],
        Entry::AllAllies => vec!["ally".into(), "all".into()],
        Entry::Ally(n) => vec!["ally".into(), allies.get(n)?.clone()],
        Entry::Team(i) => vec!["team".into(), command(&team.get(i)?.ids)],
    };
    let parts: Vec<String> = parts.iter().map(|p| crate::ui::slug(p)).collect();
    Some(format!("action.{}", parts.join(".")))
}

/// What pressing a button reads and changes.
#[derive(SystemParam)]
pub struct Presser<'w, 's> {
    shown: Res<'w, Shown>,
    actions: Actions<'w, 's>,
    selection: ResMut<'w, Selection>,
    looks: Res<'w, Looks>,
    local: Res<'w, Local>,
    sim: Res<'w, Sim>,
    /// For where the regiments answering are heard from.
    loaded: Option<Res<'w, crate::Loaded>>,
    orders: ResMut<'w, Orders>,
    groups: ResMut<'w, ControlGroups>,
    page: ResMut<'w, Page>,
    aimed_for: ResMut<'w, AimedFor>,
    time: Res<'w, Time>,
    real: Res<'w, Time<Real>>,
    sounds: ResMut<'w, crate::sound::Sounds>,
    refusal: ResMut<'w, Refusal>,
    chat: ResMut<'w, crate::chat::Chat>,
    failed: MessageWriter<'w, Failed>,
    /// For the names of what's refused.
    log: Option<Res<'w, crate::messages::MessageLog>>,
    words: Res<'w, crate::confirm::Words>,
    confirming: Res<'w, crate::confirm::Confirming>,
    favourites: Option<Res<'w, favourites::Looks>>,
    kept: ResMut<'w, Favourites>,
    editor: ResMut<'w, Editor>,
    auto_placing: Res<'w, crate::placing::AutoPlacing>,
    drafting: Option<Res<'w, company_editor::Looks>>,
    commands: Commands<'w, 's>,
}

impl Presser<'_, '_> {
    /// Presses the button under the card of the organization with `id`:
    /// aims Run for it alone, or has it alone rout.
    fn press_card(&mut self, id: &str) {
        let Some(player) = self.local.0 else {
            return;
        };
        let sim = &self.sim.0;
        let Some(r) = (sim.organizations.iter()).position(|o| o.id.to_string() == id) else {
            return;
        };
        match card_order(sim, Some(player), r) {
            Some(CardOrder::Run) => {
                *self.page = Page::Aiming(Aim::Run);
                self.aimed_for.0 = Some(r);
            }
            Some(CardOrder::Rout) => {
                let rout = tgsim::Command::Rout { organization: r };
                if self.orders.give(sim, player, rout).is_ok() {
                    let ground = self.loaded.as_ref().map(|l| &l.map.ground);
                    crate::commanding::acknowledge(
                        sim,
                        ground,
                        &mut self.sounds,
                        &self.time,
                        player,
                        &[r],
                    );
                }
            }
            None => {}
        }
    }

    /// Presses the button in `slot`: gives its order, aims it, opens or
    /// works the commission menu, or cancels.
    fn press(&mut self, slot: usize) {
        let entry = self.actions.at(slot).map(|a| a.entry);
        let (Some(entry), Some(player)) = (entry, self.local.0) else {
            return;
        };
        let sim = &self.sim.0;
        match entry {
            Entry::Order(i) => match ORDERS[i].1 {
                Some(Give::Aim(aim)) => {
                    *self.page = Page::Aiming(aim);
                    self.aimed_for.0 = None;
                }
                Some(Give::Stop) => {
                    let selected = self.selection.organizations();
                    let ground = self.loaded.as_ref().map(|l| &l.map.ground);
                    crate::commanding::acknowledge(
                        sim,
                        ground,
                        &mut self.sounds,
                        &self.time,
                        player,
                        selected,
                    );
                    self.groups.gather(&mut self.orders, player, selected);
                    for &organization in selected {
                        let stop = tgsim::Command::Stop { organization };
                        let _ = self.orders.give(sim, player, stop);
                    }
                    *self.page = Page::Orders;
                }
                Some(give @ (Give::Rout | Give::Attach | Give::Detach | Give::DetachHero)) => {
                    let mut given = false;
                    let mut refused = Vec::new();
                    self.groups
                        .gather(&mut self.orders, player, self.selection.organizations());
                    for &organization in self.selection.organizations() {
                        if let Some(command) = give.command(organization) {
                            let why = told_refused(sim, player, give, organization);
                            refused.extend(why.map(|why| (organization, why)));
                            given |= self.orders.give(sim, player, command).is_ok();
                        }
                    }
                    // An order refused outright gets no reply.
                    if given {
                        let selected = self.selection.organizations();
                        let ground = self.loaded.as_ref().map(|l| &l.map.ground);
                        crate::commanding::acknowledge(
                            sim,
                            ground,
                            &mut self.sounds,
                            &self.time,
                            player,
                            selected,
                        );
                    }
                    for (r, why) in refused {
                        match give {
                            Give::DetachHero => self.refuse_detach_hero(r, why),
                            _ => self.refuse_attach(r),
                        }
                    }
                }
                // A side with no heroes is refused without a word.
                Some(Give::AttachHero) if sim.heroes(player).is_empty() => {}
                // Heroes are chosen from their own menu, so a press here
                // alone only says one is wanted.
                Some(Give::AttachHero) => {
                    let about = self
                        .selection
                        .organizations()
                        .first()
                        .map(|&r| About::Organization(r));
                    let text = self.looks.choose_hero.clone();
                    self.failed.write(Failed {
                        text,
                        about,
                        at: None,
                    });
                }
                Some(Give::Disband) => {
                    let disband = match *self.selection.ordered(sim) {
                        [organization] => Some(tgsim::Command::Disband { organization }),
                        _ => None,
                    };
                    if let Some(disband) = disband {
                        self.ask(slot, player, disband);
                    }
                }
                Some(Give::Build) => *self.page = Page::Menu(Menu::Build),
                Some(Give::GroupBehavior) => self.groups.toggle(self.selection.organizations()),
                None => {}
            },
            Entry::Build(i) => *self.page = Page::Placing(i),
            Entry::Structure(i) => self.press_structure(player, i),
            Entry::Upgrade(i) if self.ready(slot) => self.press_upgrade(player, i),
            Entry::Upgrade(_) => {}
            Entry::CancelSite => {
                if let Some(building) = self.selection.building() {
                    let cancel = tgsim::Command::CancelConstruction { building };
                    if let Err(e) = self.orders.give(sim, player, cancel) {
                        debug!("can't cancel {}: {e:?}", sim.buildings[building].template);
                    }
                }
            }
            Entry::CancelFlare => {
                if let Some(flare) = self.selection.flare() {
                    let cancel = tgsim::Command::CancelFlare { flare };
                    if let Err(e) = self.orders.give(sim, player, cancel) {
                        debug!("can't cancel flare {flare}: {e:?}");
                    }
                }
            }
            Entry::CustomCompany => self.draw_up(None),
            Entry::ResetFavourites => self.reset_favourites(),
            Entry::Cancel | Entry::TeamCancel => *self.page = Page::Orders,
            Entry::TeamCommands => *self.page = Page::Allies,
            Entry::AllAllies => *self.page = Page::Team(Target::All),
            Entry::Ally(n) => {
                if let Some(&side) = allies(sim, Some(player)).get(n) {
                    *self.page = Page::Team(Target::Side(side));
                }
            }
            Entry::Team(i) => {
                let Some(target) = self.page.team() else {
                    return;
                };
                let ids = self.looks.team.get(i).map(|t| &t.ids);
                let flares = |ids| tgsim::TEAM_FLARES.iter().any(|(c, _)| c == ids);
                let aimed = self.looks.gives_building(i) || self.looks.requests_building(i);
                if ids.is_some_and(flares) || aimed {
                    *self.page = Page::Flaring(i, target);
                    return;
                }
                let way = match ids {
                    Some(CommandId::TeamGiveResources) => Some(crate::transfer::Way::Give),
                    Some(CommandId::TeamRequestResources) => Some(crate::transfer::Way::Request),
                    _ => None,
                };
                // The menu stays up while the amount is asked.
                if let (Some(way), Target::Side(ally)) = (way, target) {
                    let words = &self.looks.transfer;
                    let sides = (player, ally);
                    crate::transfer::open(&mut self.commands, words, &self.words, sides, way);
                    return;
                }
                if ids == Some(&TEAM_REPORT) {
                    let to = match target {
                        Target::All => None,
                        Target::Side(side) => Some(side),
                    };
                    let report = tgsim::Command::Report { to };
                    if let Err(e) = self.orders.give(sim, player, report) {
                        debug!("can't report to {to:?}: {e:?}");
                    }
                    *self.page = Page::Orders;
                    return;
                }
                // Chat is all the sim lets be asked; the rest stay up.
                if self.looks.team.get(i).is_some_and(|t| t.ids == TEAM_CHAT) {
                    let filter = match target {
                        Target::All => crate::chat::Filter::Allies,
                        Target::Side(side) => crate::chat::Filter::To(side),
                    };
                    self.chat.ask(filter);
                    *self.page = Page::Orders;
                }
            }
            Entry::Open(menu) => *self.page = Page::Menu(menu),
            Entry::Rally => *self.page = Page::Rally,
            Entry::AirAttack => *self.page = Page::AirAttack,
            Entry::AirRecon => *self.page = Page::AirRecon,
            Entry::Escort => {
                // Each base with an escort group takes what the button
                // shows: the switch of the building, or of the first such
                // carrier.
                let bases = super::air_bases(sim, &self.selection);
                let escorts = |&base: &tgsim::Target| {
                    sim.airfield(base)
                        .is_some_and(|a| a.group(tgdata::AirJob::Escort).is_some())
                };
                let bases: Vec<_> = bases.into_iter().filter(escorts).collect();
                if let Some(&first) = bases.first() {
                    let on = !sim.airbase(first).escort;
                    for base in bases {
                        let escort = tgsim::Command::Escort { base, on };
                        if let Err(e) = self.orders.give(sim, player, escort) {
                            debug!("can't set {base:?}'s escort: {e:?}");
                        }
                    }
                }
            }
            Entry::Sally(on) => {
                if let Some(building) = self.selection.building() {
                    let sally = tgsim::Command::Sally { building, on };
                    if let Err(e) = self.orders.give(sim, player, sally) {
                        debug!("can't set how {building}'s militia come out: {e:?}");
                    }
                }
            }
            Entry::CommandAll => {
                let building = self.selection.building();
                // One thing alone: an HQ, or a regiment attached to one.
                let one = match self.selection.organizations() {
                    &[r] => sim.organizations[r].hq,
                    _ => None,
                };
                if let Some(hq) = shown_hq(sim, self.selection.organizations(), building).or(one) {
                    // As the game does, even where that leaves nothing
                    // selected.
                    *self.selection = Selection::of(sim.attached(hq).collect());
                }
            }
            Entry::Sell => {
                if let Some(b) = self.selection.building() {
                    self.ask(slot, player, sell_command(b));
                }
            }
            Entry::Pack => {
                if let Some(b) = self.selection.building()
                    && let Err(e) =
                        (self.orders).give(sim, player, tgsim::Command::Pack { building: b })
                {
                    debug!("can't pack {}: {e:?}", sim.buildings[b].template);
                }
            }
            Entry::Recruit(i) => {
                let recruiter = super::recruiter(sim, &self.selection);
                if let Some(tgsim::Target::Unit(u)) = recruiter {
                    self.press_unit_recruit(slot, player, u, i);
                    return;
                }
                let Some(b) = self.selection.building() else {
                    return;
                };
                let Some(recruit) = self.looks.menu(sim, recruiter).get(i) else {
                    return;
                };
                if let Some(organization) = &recruit.organization {
                    // The menu judges a press by its own look and the
                    // stockpile, before the building has its say.
                    if !self.ready(slot) {
                        return;
                    }
                    if sim.cost(b, organization) > sim.stockpile(player) {
                        self.refusal.0 = Some((slot, tgsim::Refused::Unaffordable));
                        let at = tgsim::Target::Building(b);
                        self.refuse_recruit(at, i, tgsim::Refused::Unaffordable);
                        return;
                    }
                    let template = tgdata::Id::from(recruit.id.as_str());
                    let settlement = sim.settlement_of(b);
                    let command = match settlement {
                        Some(settlement) => tgsim::Command::Recruit {
                            settlement,
                            template: template.clone(),
                            design: None,
                            hero: None,
                        },
                        None => tgsim::Command::Commission {
                            building: b,
                            template: template.clone(),
                        },
                    };
                    // What's flown in is aimed first, and ordered where
                    // it's aimed. A settlement's companies come out of it.
                    let flown =
                        settlement.is_none() && sim.rules().airlifts.contains_key(&template);
                    if flown {
                        *self.page = Page::Delivering(i);
                        return;
                    }
                    if let Err(e) = self.orders.give(sim, player, command) {
                        debug!("can't commission {template}: {e:?}");
                        // As the game does, it says nothing for what's not
                        // offered.
                        if e != tgsim::Refused::Lacking {
                            self.refuse_recruit(tgsim::Target::Building(b), i, e);
                        }
                    }
                    *self.page = Page::Orders;
                }
            }
            Entry::Research(i) => {
                let Some(b) = self.selection.building() else {
                    return;
                };
                let Some(item) = sim.research_list(b).get(i) else {
                    return;
                };
                // Judged by the menu first, as a recruit is.
                if !self.ready(slot) {
                    return;
                }
                if sim.research_cost(item) > sim.stockpile(player) {
                    self.refuse_research(b, i, tgsim::Refused::Unaffordable);
                    return;
                }
                let command = tgsim::Command::Research {
                    building: b,
                    technology: item.technology.clone(),
                };
                let given = self.orders.give(sim, player, command);
                if let Err(e) = given {
                    debug!("can't research {}: {e:?}", item.technology);
                    self.refuse_research(b, i, e);
                }
                *self.page = Page::Orders;
            }
        }
    }
}

impl Presser<'_, '_> {
    /// Asks before putting the selected settlement's type's favourites back
    /// to its defaults, whatever the option to ask says
    /// ([recruiting#reset-favorites]).
    ///
    /// [recruiting#reset-favorites]: ../../../../docs/spec/recruiting.toml
    fn reset_favourites(&mut self) {
        let sim = &self.sim.0;
        let settlement = favourites::settlement(sim, self.selection.building());
        let (Some(settlement), Some(looks)) = (settlement, &self.favourites) else {
            return;
        };
        let kind = sim.settlements[settlement].template.clone();
        let ok = move |_: On<Activate>,
                       looks: Res<favourites::Looks>,
                       mut kept: ResMut<Favourites>| kept.reset(&looks, &kind);
        let question = looks.reset.clone();
        crate::confirm::confirm(&mut self.commands, &self.words, Screen::Match, question, ok);
    }

    /// Recruits the favourite in the bar's `slot` and closes the menu,
    /// whatever comes of it, but for one that isn't offered or a settlement
    /// under siege, where nothing happens. While the company editor's open
    /// it's loaded into that instead, or what's there is kept in its slot
    /// if that's being waited for ([recruiting#favourite-click]).
    ///
    /// [recruiting#favourite-click]: ../../../../docs/spec/recruiting.toml
    fn press_favourite(&mut self, slot: usize) {
        if let Some(open) = &self.editor.0 {
            if open.saving.is_none() {
                self.draw_up(self.design_in(slot));
                return;
            }
            self.keep_design(slot);
            if let Some(open) = &mut self.editor.0 {
                open.saving = None;
            }
            return;
        }
        let sim = &self.sim.0;
        let building = self.selection.building();
        let (Some(favourite), Some(b), Some(settlement)) = (
            (self.shown.favourite(slot)).filter(|f| f.offered()),
            building,
            favourites::settlement(sim, building),
        ) else {
            return;
        };
        if sim.buildings[b].besieged.is_some() {
            return;
        }
        let (design, title) = (favourite.design.clone(), favourite.title.clone());
        self.recruit((b, settlement), &design, &title);
    }

    /// The design in the bar's `slot`, if it has one.
    fn design_in(&self, slot: usize) -> Option<tgsim::Design> {
        self.shown.favourite(slot).map(|f| f.design.clone())
    }

    /// Orders the company `design` makes, called `title`, at a settlement
    /// given by its centre and itself, and closes the menu, even if it's
    /// refused.
    fn recruit(&mut self, (b, settlement): (usize, usize), design: &tgsim::Design, title: &str) {
        let sim = &self.sim.0;
        let (Some(player), Some(order)) = (self.local.0, sim.recruit_order(settlement, design))
        else {
            return;
        };
        if let Err(refused) = self.orders.give(sim, player, order) {
            debug!("can't recruit {title}: {refused:?}");
            if let Some(company) = sim.design(settlement, design) {
                let over = sim.over_limit(player, &company);
                // The limit is what's said where the cost is short as well.
                let refused = match (refused, &over) {
                    (tgsim::Refused::Unaffordable, Some(_)) => tgsim::Refused::OverLimit,
                    (refused, _) => refused,
                };
                let limit = || over.map(|over| limit_name(sim, &over));
                let cost = || sim.cost(b, &company);
                let words = &self.looks.recruit;
                let text = words.refused(refused, title, cost, String::new, limit);
                if let Some(text) = text {
                    self.failed.write(Failed {
                        text,
                        about: Some(About::Building(b)),
                        at: None,
                    });
                }
            }
        }
        *self.page = Page::Orders;
    }

    /// Opens the company editor on `design`, or a blank one, or puts that in
    /// place of what it has.
    fn draw_up(&mut self, design: Option<tgsim::Design>) {
        let sim = &self.sim.0;
        let Some(looks) = &self.drafting else {
            return;
        };
        let board = Board {
            sim,
            looks,
            names: &self.looks.names,
        };
        if let Some(open) = &mut self.editor.0 {
            open.load(&board, design);
            return;
        }
        let building = self.selection.building();
        let settlement = favourites::settlement(sim, building);
        if let (Some(b), Some(settlement), Some(player)) = (building, settlement, self.local.0) {
            self.editor.0 = Open::new(&board, (b, settlement), player, design);
        }
    }

    /// Keeps the company editor's design in the bar's `slot`
    /// ([recruiting#save-to-favorites]).
    ///
    /// [recruiting#save-to-favorites]: ../../../../docs/spec/recruiting.toml
    fn keep_design(&mut self, slot: usize) {
        if let (Some(open), Some(looks)) = (&self.editor.0, &self.favourites) {
            let kind = &self.sim.0.settlements[open.settlement].template;
            self.kept.store(looks, kind, slot, &open.design);
        }
    }

    /// Does what's `asked` of the company editor, or by a right click on a
    /// favourite, which stores what's open or opens what's stored.
    fn edit(&mut self, asked: &Asked, favourites: usize) {
        for slot in 0..favourites {
            let edits = asked.wants(&favourites::edits(slot));
            if self.editor.0.is_none() {
                if edits {
                    self.draw_up(self.design_in(slot));
                    return;
                }
            } else if edits || asked.wants(&favourites::saves_in(slot)) {
                self.keep_design(slot);
            }
        }
        let (Some(looks), Some(_)) = (&self.drafting, &self.editor.0) else {
            return;
        };
        let board = Board {
            sim: &self.sim.0,
            looks,
            names: &self.looks.names,
        };
        // Only what's asked of it counts as changing it.
        let editor = self.editor.bypass_change_detection();
        let Some(open) = &mut editor.0 else {
            return;
        };
        let was = open.clone();
        for intent in asked.all() {
            open.asked(&board, intent);
        }
        if asked.wants(company_editor::SAVE) {
            open.saving = Some(self.real.elapsed_secs());
        }
        let open = open.clone();
        if open != was {
            self.editor.set_changed();
        }
        if asked.wants(company_editor::CLOSE) {
            *self.page = Page::Orders;
        } else if asked.wants(company_editor::RECRUIT) && open.ready {
            let at = (open.building, open.settlement);
            let title = (self.favourites.as_ref()).and_then(|looks| {
                let (sim, names) = (&self.sim.0, &self.looks.names);
                let design = open.design.clone();
                favourites::favourite(sim, looks, names, design, at, open.player)
            });
            let title = title.map(|f| f.title).unwrap_or_default();
            self.recruit(at, &open.design, &title);
        }
    }

    /// Whether the button in `slot` shows as pressable.
    fn ready(&self, slot: usize) -> bool {
        self.actions.at(slot).is_some_and(|a| a.face.ready)
    }

    /// Asks the player whether they're sure, unless the options have it
    /// not ask, then gives `command` if it can still be given. What can't be
    /// given now is refused at once. Asking takes down any box already up
    /// ([message-boxes](../../../../docs/spec/message-boxes.toml#one-at-a-time)).
    fn ask(&mut self, slot: usize, player: u32, command: tgsim::Command) {
        if let Err(e) = self.sim.0.check(player, &command) {
            self.refusal.0 = Some((slot, e));
            return;
        }
        if !self.confirming.0 {
            if let Err(e) = self.orders.give(&self.sim.0, player, command.clone()) {
                debug!("can't {command:?}: {e:?}");
            }
            return;
        }
        let ok = move |_: On<Activate>, mut orders: ResMut<Orders>, sim: Res<Sim>| {
            if let Err(e) = orders.give(&sim.0, player, command.clone()) {
                debug!("can't {command:?}: {e:?}");
            }
        };
        let sure = self.words.sure.clone();
        crate::confirm::confirm(&mut self.commands, &self.words, Screen::Match, sure, ok);
    }

    /// Tells the player the selected building at `building` won't recruit
    /// the `i`th item of its menu, where the game says why.
    /// Has the `i`th entry of the menu of the lone unit at `u`, such as a
    /// battleship's, aimed for delivery, once the menu has judged the
    /// press as it does a building's
    /// ([commands#deploy-to-location-entry-press]).
    ///
    /// [commands#deploy-to-location-entry-press]: ../../../../docs/spec/commands.toml
    fn press_unit_recruit(&mut self, slot: usize, player: u32, u: usize, i: usize) {
        let sim = &self.sim.0;
        let at = tgsim::Target::Unit(u);
        let Some(recruit) = self.looks.menu(sim, Some(at)).get(i) else {
            return;
        };
        let Some(organization) = &recruit.organization else {
            return;
        };
        if !self.ready(slot) {
            return;
        }
        if sim.cost_at(at, organization) > sim.stockpile(player) {
            self.refusal.0 = Some((slot, tgsim::Refused::Unaffordable));
            self.refuse_recruit(at, i, tgsim::Refused::Unaffordable);
            return;
        }
        let template = tgdata::Id::from(recruit.id.as_str());
        if sim.rules().sealifts.contains_key(&template) {
            *self.page = Page::Delivering(i);
        }
    }

    fn refuse_recruit(&mut self, recruiter: tgsim::Target, i: usize, refused: tgsim::Refused) {
        let log = self.log.as_deref();
        let Some(text) = recruit_refused(&self.sim.0, &self.looks, log, recruiter, i, refused)
        else {
            return;
        };
        let about = match recruiter {
            tgsim::Target::Building(b) => About::Building(b),
            tgsim::Target::Unit(u) => About::Organization(self.sim.0.units[u].organization),
        };
        self.failed.write(Failed {
            text,
            about: Some(about),
            at: None,
        });
    }

    /// What the log calls the organization at `r`.
    fn organization_name(&self, r: usize) -> String {
        let sim = &self.sim.0;
        match self.log.as_deref() {
            Some(log) => log.look.organization(sim, r),
            None => sim.organizations[r].template.to_string(),
        }
    }

    /// Tells the player why the company at `r` won't let go of its hero.
    fn refuse_detach_hero(&mut self, r: usize, refused: tgsim::Refused) {
        let name = self.organization_name(r);
        if let Some(text) = self.looks.hero.refused(refused, &name) {
            self.failed.write(Failed {
                text,
                about: Some(About::Organization(r)),
                at: None,
            });
        }
    }

    /// Tells the player their side can't afford to attach the organization
    /// at `r`, pointing at the HQ it would go to.
    fn refuse_attach(&mut self, r: usize) {
        let sim = &self.sim.0;
        let name = self.organization_name(r);
        let cost = sim.attach_cost(r).ceil().to_string();
        let text = fill(&self.looks.recruit.attach_affording, &[&name, &cost]);
        let hq = sim.attaches_to(r);
        let building = (0..sim.buildings.len())
            .find(|&b| hq.is_some() && !sim.buildings[b].gone() && sim.hq_of(b) == hq);
        let packed = (0..sim.organizations.len()).find(|&o| hq.is_some() && sim.packed_hq(o) == hq);
        let about = building
            .map(About::Building)
            .or(packed.map(About::Organization));
        self.failed.write(Failed {
            text,
            about,
            at: None,
        });
    }

    /// Has the selected settlement build the `i`th of its structures where
    /// the game places it, or waits for a place, as the player's chosen
    /// ([settlements#structure-place-choice]).
    ///
    /// [settlements#structure-place-choice]: ../../../../docs/spec/settlements.toml
    fn press_structure(&mut self, player: u32, i: usize) {
        let sim = &self.sim.0;
        let Some(b) = self.selection.building() else {
            return;
        };
        let Some(settlement) = sim.settlement_of(b) else {
            return;
        };
        let Some(template) = builds(sim, &[], Some(b)).into_iter().nth(i) else {
            return;
        };
        let cost = sim.site_cost(&template);
        if cost > sim.stockpile(player) {
            let name = (self.looks.buildable(&template))
                .map_or(template.as_str(), |b| b.look.name.as_str());
            let cost = cost.ceil().to_string();
            self.failed.write(Failed {
                text: fill(&self.looks.construct_affording, &[name, &cost]),
                about: Some(About::Building(b)),
                at: None,
            });
            return;
        }
        if !self.auto_placing.0 {
            *self.page = Page::PlacingStructure(i);
            return;
        }
        let build = tgsim::Command::BuildStructure {
            settlement,
            template,
            at: None,
        };
        if let Err(e) = self.orders.give(sim, player, build) {
            debug!("can't build a structure: {e:?}");
        }
        *self.page = Page::Orders;
    }

    /// Upgrades the selected building into the `i`th of what it offers, or
    /// tells the player what that takes
    /// ([buildings#upgrade-order]).
    ///
    /// [buildings#upgrade-order]: ../../../../docs/spec/buildings.toml
    fn press_upgrade(&mut self, player: u32, i: usize) {
        let sim = &self.sim.0;
        let Some(building) = self.selection.building() else {
            return;
        };
        let Some(template) = sim.upgrades_offered(building).0.get(i).cloned() else {
            return;
        };
        let cost = sim.site_cost(&template);
        if cost > sim.stockpile(player) {
            let name = (self.looks.names.get(&template)).map_or(template.as_str(), String::as_str);
            let cost = cost.ceil().to_string();
            self.failed.write(Failed {
                text: fill(&self.looks.upgrade_affording, &[name, &cost]),
                about: Some(About::Building(building)),
                at: None,
            });
            return;
        }
        let upgrade = tgsim::Command::Upgrade { building, template };
        if let Err(e) = self.orders.give(sim, player, upgrade) {
            debug!("can't upgrade {}: {e:?}", sim.buildings[building].template);
        }
    }

    /// Tells the player the selected building at `building` won't research
    /// the `i`th item it lists, and why.
    fn refuse_research(&mut self, building: usize, i: usize, refused: tgsim::Refused) {
        let sim = &self.sim.0;
        let Some(item) = sim.research_list(building).get(i) else {
            return;
        };
        let looks = &self.looks;
        let name = (looks.topics(sim, Some(building)).get(i))
            .map_or(item.technology.as_str(), |t| t.look.name.as_str());
        let text = match refused {
            tgsim::Refused::Unaffordable => {
                let cost = sim.research_cost(item).ceil().to_string();
                fill(&looks.research_affording, &[name, &cost])
            }
            _ => fill(&looks.research_refused, &[name]),
        };
        let about = About::Building(building);
        self.failed.write(Failed {
            text,
            about: Some(about),
            at: None,
        });
    }
}

/// The original's widget for the button in `slot`, which either
/// interface's button there asks for.
pub fn widget(slot: usize) -> String {
    format!("{WIDGET}_{slot}")
}

/// Presses the button an intent asks for, by what it does or by its
/// widget, if it's showing.
pub fn act(mut intents: MessageReader<Intent>, mut presser: Presser) {
    let asked = Asked::read(&mut intents);
    if asked.is_empty() {
        return;
    }
    let cards = (asked.all()).filter_map(|i| i.0.strip_prefix(CARD_BUTTON)?.strip_prefix(' '));
    for id in cards {
        presser.press_card(id);
    }
    let wanted = |name: &str| asked.wants(name);
    let favourites = presser.shown.favourites.as_ref().map_or(0, Vec::len);
    presser.edit(&asked, favourites);
    if let Some(slot) = (0..favourites).find(|&s| wanted(&favourites::asks(s))) {
        presser.press_favourite(slot);
        return;
    }
    let sim = &presser.sim.0;
    let menu = (presser.looks).menu(sim, super::recruiter(sim, &presser.selection));
    let list = (presser.selection.building()).map_or(&[][..], |b| sim.research_list(b));
    let builds = builds(
        sim,
        presser.selection.organizations(),
        presser.selection.building(),
    );
    let lists = Lists {
        menu,
        builds: &builds,
        upgrades: upgrades(sim, presser.selection.building()),
        team: &presser.looks.team,
        researches: list,
    };
    let slot = (0..SLOTS).find(|&slot| {
        let action = (presser.actions.at(slot)).filter(|a| stands(a, lists));
        action.is_some_and(|a| a.carries.iter().any(|name| wanted(name)) || wanted(&widget(slot)))
    });
    if let Some(slot) = slot {
        presser.press(slot);
    }
}

/// What the game says of the `i`th recruit of `recruiter`'s menu refused
/// for `refused`, where it says anything; `log` names the HQ it would
/// attach to.
pub(super) fn recruit_refused(
    sim: &tgsim::World,
    looks: &Looks,
    log: Option<&crate::messages::MessageLog>,
    recruiter: tgsim::Target,
    i: usize,
    refused: tgsim::Refused,
) -> Option<String> {
    let recruit = looks.menu(sim, Some(recruiter)).get(i)?;
    let cost = || {
        recruit
            .organization
            .as_ref()
            .map_or(0.0, |r| sim.cost_at(recruiter, r))
    };
    let hq = || {
        // Only a building can be an HQ.
        let tgsim::Target::Building(building) = recruiter else {
            return String::new();
        };
        let id = sim.hq_of(building);
        let hq = (sim.hqs().into_iter()).find(|h| Some(h.id) == id);
        match (log, hq) {
            (Some(log), Some(hq)) => log.look.hq(sim, &hq),
            (Some(log), None) => log.look.building(sim, building),
            (None, _) => sim.buildings[building].template.to_string(),
        }
    };
    let limit = || {
        let organization = recruit.organization.as_ref()?;
        let over = sim.over_limit(sim.owner(recruiter), organization)?;
        Some(limit_name(sim, &over))
    };
    (looks.recruit).refused(refused, &recruit.look.name, cost, hq, limit)
}

/// What the limit `over` is called.
fn limit_name(sim: &tgsim::World, over: &Id) -> String {
    let kinds = &sim.rules().economy.resources;
    let named = kinds.iter().find(|k| k.id == *over);
    named.map_or_else(|| over.to_string(), |k| k.name.clone())
}

/// The HQ the selection begins with, by its id, which shows Command All:
/// the selected building, or the first selected organization, packed.
pub(crate) fn first_hq(
    sim: &tgsim::World,
    selected: &[usize],
    building: Option<usize>,
) -> Option<u32> {
    match (selected, building) {
        ([], Some(b)) => sim.hq_of(b),
        ([r, ..], _) => sim.packed_hq(*r),
        _ => None,
    }
}

/// The HQ the selection is, by its id: the selected building, or the one
/// selected organization, packed.
pub(crate) fn shown_hq(
    sim: &tgsim::World,
    selected: &[usize],
    building: Option<usize>,
) -> Option<u32> {
    match (selected, building) {
        ([], Some(b)) => sim.hq_of(b),
        ([r], _) => sim.packed_hq(*r),
        _ => None,
    }
}

/// The order to sell the building at `building`.
pub(super) fn sell_command(building: usize) -> tgsim::Command {
    tgsim::Command::Sell { building }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recruit(id: &str, menu: Menu) -> Recruit {
        Recruit {
            id: id.into(),
            menu,
            look: super::super::looks::Look {
                name: String::new(),
                help: None,
                disabled: None,
                icon: None,
            },
            economy: Vec::new(),
            costed: false,
            organization: None,
        }
    }

    #[test]
    fn a_recruit_isnt_pressed_once_the_menu_has_another_in_its_place() {
        let hq = [
            recruit("infantry", Menu::Deploy),
            recruit("armor", Menu::Deploy),
        ];
        let action = Action {
            entry: Entry::Recruit(1),
            ..super::super::menu::tests::action(0, "ActorDataSelectCommand armor", true)
        };
        let stands = |menu: &[Recruit]| {
            let lists = Lists {
                menu,
                ..Default::default()
            };
            stands(&action, lists)
        };
        assert!(stands(&hq));
        // Another building selected since, with a menu of its own.
        assert!(!stands(&[
            recruit("truck", Menu::Deploy),
            recruit("engineer", Menu::Deploy)
        ]));
        assert!(!stands(&[]));
    }

    #[test]
    fn buttons_are_called_by_what_they_do_in_the_data_s_words() {
        let menu = [
            recruit("usa_truck_supply", Menu::Deploy),
            recruit("regiment_usa_airborne", Menu::Location),
        ];
        let builds = [Id::from("usa_bunker")];
        let allies = ["Kingdom 2".to_string()];
        let upgrades = [Id::from("human_fort")];
        let lists = Lists {
            menu: &menu,
            builds: &builds,
            upgrades: &upgrades,
            ..Default::default()
        };
        let called = |entry, escorted| called(entry, lists, (&allies, escorted));
        let attack = ORDERS
            .iter()
            .position(|(c, _)| *c == CommandId::Kill)
            .unwrap();
        assert_eq!(called(Entry::Order(attack), false).unwrap(), "action.kill");
        assert_eq!(
            called(Entry::Open(Menu::Deploy), false).unwrap(),
            "action.recruit"
        );
        assert_eq!(
            called(Entry::Recruit(0), false).unwrap(),
            "action.recruit.usa-truck-supply"
        );
        assert_eq!(
            called(Entry::Recruit(1), false).unwrap(),
            "action.recruit-location.regiment-usa-airborne"
        );
        assert_eq!(
            called(Entry::Build(0), false).unwrap(),
            "action.construct.usa-bunker"
        );
        assert_eq!(
            called(Entry::Rally, false).unwrap(),
            "action.set-rally-point"
        );
        // The switch that shows, which turns the escort the other way.
        assert_eq!(called(Entry::Escort, true).unwrap(), "action.escort-off");
        let sallies = |on| called(Entry::Sally(on), false).unwrap();
        assert_eq!(sallies(true), "action.sally-forth");
        assert_eq!(sallies(false), "action.recall");
        assert_eq!(
            called(Entry::Ally(0), false).unwrap(),
            "action.ally.kingdom-2"
        );
        assert_eq!(
            called(Entry::Upgrade(0), false).unwrap(),
            "action.upgrade.human-fort"
        );
        assert_eq!(
            bound(Entry::Upgrade(0), Page::Orders, lists),
            ["ActorDataUpgradeCommand human_fort"]
        );
        // What's gone from its menu has no button to call.
        assert_eq!(called(Entry::Recruit(2), false), None);
    }

    #[test]
    fn command_all_shows_for_an_hq_first_and_acts_on_one_alone() {
        let mut w = crate::orders::testing::with_hq(1);
        assert_eq!(first_hq(&w, &[], Some(0)), Some(50));
        assert_eq!(shown_hq(&w, &[], Some(0)), Some(50));
        // A regiment first isn't an HQ, attached or not.
        w.apply(1, tgsim::Command::Attach { organization: 0 })
            .unwrap();
        assert_eq!(first_hq(&w, &[0, 1], None), None);
        assert_eq!(shown_hq(&w, &[0, 1], None), None);
    }

    #[test]
    fn buttons_go_by_the_names_the_hotkeys_bind() {
        let attach = ORDERS.iter().position(|(i, _)| *i == CommandId::HqAttach);
        let attach = Entry::Order(attach.unwrap());
        let names = |entry, page| bound(entry, page, Lists::default());
        assert_eq!(names(attach, Page::Orders), ["ActorCommand hq_attach"]);
        assert_eq!(names(Entry::CommandAll, Page::Orders)[0], "CommandAll");
        assert_eq!(
            names(Entry::Rally, Page::Orders)[0],
            "ActorCommand set_rally_point"
        );
        assert_eq!(
            names(Entry::Cancel, Page::Menu(Menu::Location))[0],
            "CancelRecruit"
        );
        assert_eq!(
            names(Entry::Open(Menu::Commission), Page::Orders),
            ["ActorCommand commission"]
        );
        assert_eq!(
            names(Entry::Open(Menu::Location), Page::Orders)[0],
            "ActorCommand recruit_location"
        );
        assert_eq!(names(Entry::Cancel, Page::Rally)[0], "ActorCommandCancel");
        assert_eq!(
            names(Entry::Open(Menu::Research), Page::Orders)[0],
            "ActorCommand research"
        );
    }
}
