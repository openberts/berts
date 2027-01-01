//! The action buttons: a grid of the orders the selection can take, with
//! the game's icons in the places its data gives them, for either
//! interface to draw. Orders given at a place, such as Move, wait for a left click on the
//! map, or for some the minimap, with a button to cancel; right click or Escape does too.
//! A selected building that recruits, such as a Corps HQ, has Deploy,
//! opening a menu of what comes out of it, and Deploy to Location, of what
//! a transport carries to where it's sent, each while that menu offers
//! anything; [`crate::object_display`] shows what it's been asked for, and a button
//! sets the rally point what it recruits moves on to. One that researches
//! has Research while any of its technologies can be researched, opening a
//! menu of those it lists. A building that
//! packs, into a truck say, has Pack, dimmed while it can't. A player with
//! allies has Team Commands whatever is selected: a choice of ally, then
//! the requests that can be made of them. Each button
//! answers to the [`Intent`]s naming what it does or its slot's widget,
//! whatever sends them; its tooltip marks the letter of its key.

mod aim;
mod card_buttons;
mod layout;
mod looks;
mod menu;
mod press;
mod tips;
mod tribute;

pub(crate) use aim::{aim, right_click};
pub(crate) use card_buttons::{
    AimedFor, CARD_BUTTON, CardButton, card_asks, card_order, hold_card_button,
    let_go_card_buttons, offer_card_orders, show_card_buttons,
};
pub(crate) use layout::{air_bases, allied, allies, builder, builds};
pub(crate) use looks::{Looks, Quantity, setup};
pub(crate) use menu::{ActionMenu, Actions, draw_slots, offer};
use menu::{Described, describe};
pub(crate) use press::{act, widget};
pub(crate) use tips::Row;
pub(crate) use tips::favourite_whys;
pub(crate) use tips::{Said, Tip, fill, hover, required, tell};

use bevy::prelude::*;
use data::CommandId;
use sim::Lacking;

use crate::control_groups::ControlGroups;
use crate::favourites::{self, Favourite};
use crate::{Local, Selection, Sim};

pub const COLUMNS: usize = 4;
pub const ROWS: usize = 3;
pub const SLOTS: usize = COLUMNS * ROWS;
/// The original's widget for a grid button, repeated once per slot and
/// named by it in the hotkey files, e.g. `ActionButtonsButton_3`.
pub const WIDGET: &str = "ActionButtonsButton";
/// The orders an organization has, by command id, and what each does here;
/// `None` for those the sim can't carry out yet, which are shown dimmed.
/// The game leaves the rest of the commands off an organization's grid.
/// They're in the game's own order of commands, which decides who keeps a
/// slot two want.
const ORDERS: [(CommandId, Option<Give>); 18] = [
    (CommandId::Kill, Some(Give::Aim(Aim::Attack))),
    (CommandId::Bombard, Some(Give::Aim(Aim::Bombard))),
    (CommandId::Guard, Some(Give::Aim(Aim::Guard))),
    (CommandId::Repair, Some(Give::Aim(Aim::Repair))),
    (CONSTRUCT, Some(Give::Build)),
    (CommandId::Move, Some(Give::Aim(Aim::Move))),
    (CommandId::Stop, Some(Give::Stop)),
    (CommandId::Retreat, Some(Give::Aim(Aim::Run))),
    (CommandId::Rout, Some(Give::Rout)),
    (CommandId::Explore, Some(Give::Aim(Aim::Explore))),
    (CommandId::Disband, Some(Give::Disband)),
    (CommandId::Unpack, Some(Give::Aim(Aim::Unpack))),
    (CommandId::Attach, Some(Give::AttachHero)),
    (CommandId::Detach, Some(Give::DetachHero)),
    (CommandId::HqAttach, Some(Give::Attach)),
    (CommandId::HqDetach, Some(Give::Detach)),
    (CommandId::GroupBehaviorEnable, Some(Give::GroupBehavior)),
    (CommandId::GroupBehaviorDisable, Some(Give::GroupBehavior)),
];

/// Disband among [`ORDERS`], which a selected building offers too.
const DISBAND: usize = 10;

/// The first of [`ORDERS`] that comes after the air commands in the
/// game's order of commands.
const AIR_AFTER: usize = 12;

/// The commands whose buttons open a recruiter's two menus.
const DEPLOY: CommandId = CommandId::Recruit;
const DEPLOY_TO_LOCATION: CommandId = CommandId::RecruitLocation;
/// The command whose button opens a settlement's Recruit menu.
const COMMISSION: CommandId = CommandId::Commission;
/// The command whose button opens a regiment's Build menu.
const CONSTRUCT: CommandId = CommandId::Construct;
/// The command whose button opens a building's research menu.
const RESEARCH: CommandId = CommandId::Research;
/// The command that packs a building up, such as into a truck.
const PACK: CommandId = CommandId::Pack;
/// The command that sells a building.
const SELL: CommandId = CommandId::Sell;
/// The command that sends out an airfield's air attack.
pub const AIR_ATTACK: CommandId = CommandId::AirAttack;
/// The command that sends out an airfield's air recon.
pub const AIR_RECON: CommandId = CommandId::AirRecon;
/// The commands that switch an airfield's escort on and off.
const ESCORT_ON: CommandId = CommandId::EscortOn;
const ESCORT_OFF: CommandId = CommandId::EscortOff;
/// The commands that let a settlement's militia out through whole walls,
/// and keep them in again.
const SALLY_FORTH: CommandId = CommandId::SallyForth;
const RECALL: CommandId = CommandId::Recall;
/// The command whose button opens a settlement's menu of structures.
const BUILD_STRUCTURE: CommandId = CommandId::BuildStructure;
/// The command whose buttons upgrade a building, one for each it can become.
const UPGRADE: CommandId = CommandId::Upgrade;
/// The command that takes away the selected flare.
const CANCEL_FLARE: CommandId = CommandId::CancelFlare;
/// The command that sets where what a building commissions moves on to.
pub const RALLY: CommandId = CommandId::SetRallyPoint;

/// Where the game puts an HQ's button that selects the organizations attached
/// to it, the image it shows, and its strings' keys.
const COMMAND_ALL: usize = 4;
const COMMAND_ALL_ICON: &str = "UI/Game/ActionButtons/IconCommandAll.png";
const COMMAND_ALL_NAME: &str = "action_buttons_CommandAll_name";
const COMMAND_ALL_HELP: &str = "action_buttons_CommandAll_tooltip";

/// The layouts' names for the button that opens the team commands, the
/// requests made of allies, the ally page's buttons for all allies and
/// for one, and the way back from either page.
const TEAM_COMMANDS: &str = "GoToTeamCommands";
const ALL_ALLIES: &str = "SelectTeamKingdomAlly";
const SELECT_ALLY: &str = "SelectTeamKingdom";
const TEAM_CANCEL: &str = "CancelTeamCommands";
/// How many allies the ally page has buttons for, after the one for all.
const MOST_ALLIES: usize = 10;
/// The team commands offered only for one ally, never for all of them.
const ONE_ALLY: [CommandId; 4] = [
    CommandId::TeamGiveResources,
    CommandId::TeamGiveActor,
    CommandId::TeamRequestResources,
    CommandId::TeamRequestActor,
];
/// The team command that opens the chat bar, offered for one ally only
/// when a person plays it.
const TEAM_CHAT: CommandId = CommandId::TeamChat;
/// The team command that sends the side's economy to allies.
const TEAM_REPORT: CommandId = CommandId::TeamReport;

/// Where the commission menu's way back goes.
const MENU_CANCEL: usize = 11;
/// The command whose look the cancel button borrows, as the game gives
/// none of its own for backing out of an order or a menu.
const CANCEL_LOOK: CommandId = CommandId::ConstructionCancel;
/// What an order does once its button is pressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Give {
    /// Waits for a place on the map.
    Aim(Aim),
    Stop,
    Rout,
    Attach,
    Detach,
    /// Asks first.
    Disband,
    /// Needs a hero chosen first.
    AttachHero,
    DetachHero,
    /// Opens the Build menu.
    Build,
    /// Flips the Group Behavior switch.
    GroupBehavior,
}

impl Give {
    /// The order to rout, attach, detach or disband `organization`, or
    /// detach its hero; none for what waits on a place or a choice first.
    fn command(self, organization: usize) -> Option<sim::Command> {
        match self {
            Give::Rout => Some(sim::Command::Rout { organization }),
            Give::Attach => Some(sim::Command::Attach { organization }),
            Give::Detach => Some(sim::Command::Detach { organization }),
            Give::Disband => Some(sim::Command::Disband { organization }),
            Give::DetachHero => Some(sim::Command::DetachHero { organization }),
            Give::Aim(_) | Give::Stop | Give::AttachHero | Give::Build | Give::GroupBehavior => {
                None
            }
        }
    }
}

/// The way buildings the player unpacks face, for the order and its
/// preview alike.
pub const UNPACK_FACING: [f32; 2] = map::UNPACKED_FACING;

/// An order given at a place.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Aim {
    Move,
    Attack,
    /// Given on a thing or a place.
    Bombard,
    Run,
    Guard,
    Unpack,
    /// Given on a thing, not a place.
    Repair,
    Explore,
}

impl Aim {
    pub const ALL: [Aim; 8] = [
        Aim::Move,
        Aim::Attack,
        Aim::Bombard,
        Aim::Run,
        Aim::Guard,
        Aim::Unpack,
        Aim::Repair,
        Aim::Explore,
    ];
}

/// What the selection's Deploy and Deploy to Location menus are of: the
/// selected building, or else the selected lone unit that recruits, such
/// as a battleship, that was added to the selection last
/// ([commands#deploy-to-location-several-selected]).
///
/// [commands#deploy-to-location-several-selected]: ../../../../docs/spec/commands.toml
pub(crate) fn recruiter(sim: &sim::World, selection: &crate::Selection) -> Option<sim::Target> {
    match selection.building() {
        Some(b) => Some(sim::Target::Building(b)),
        None => (selection.organizations().iter().rev())
            .find_map(|&r| sim.recruiting_unit(r))
            .map(sim::Target::Unit),
    }
}

/// What the grid is showing.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Orders,
    /// Waiting for a click on the map to give an order there.
    Aiming(Aim),
    /// Waiting for a click on the map to set the selected building's
    /// rally point there.
    Rally,
    /// Waiting for a click on the map, or a thing on it, to send the
    /// selected airfield's or carriers' air attack there.
    AirAttack,
    /// Waiting for a click on the map to send the selected airfield's or
    /// carriers' air recon there.
    AirRecon,
    /// Waiting for a click on the map to have the selected building
    /// deliver there the entry at this index into its menu.
    Delivering(usize),
    /// Waiting for a click on the map, or a drag to turn it, to have the
    /// selection put up there the entry at this index into its Build
    /// menu.
    Placing(usize),
    /// Waiting for a click on the map to have the selected settlement put
    /// up there the structure at this index into those it builds.
    PlacingStructure(usize),
    /// One of the selected building's menus of what it recruits or
    /// researches.
    Menu(Menu),
    /// The choice of whom the team commands are for, whatever is
    /// selected.
    Allies,
    /// The team commands for them.
    Team(Target),
    /// Waiting for a click on the map, or a thing on it, to place the
    /// flare of the team command at this index into the team commands,
    /// for them, or to give them the building clicked.
    Flaring(usize, Target),
}

impl Page {
    /// Whom the team commands showing are for, on their page or aiming
    /// one.
    pub fn team(self) -> Option<Target> {
        match self {
            Page::Team(target) | Page::Flaring(_, target) => Some(target),
            _ => None,
        }
    }

    /// Whether it's waiting for a click on the map.
    pub fn aiming(self) -> bool {
        matches!(
            self,
            Page::Aiming(_)
                | Page::Rally
                | Page::AirAttack
                | Page::AirRecon
                | Page::Delivering(_)
                | Page::Placing(_)
                | Page::PlacingStructure(_)
                | Page::Flaring(..)
        )
    }

    /// Whether what it's aiming can be given on the minimap, at the place
    /// clicked; a click there moves the view for the rest
    /// ([commands#minimap-click]).
    ///
    /// [commands#minimap-click]: ../../../../docs/spec/commands.toml
    pub(crate) fn aims_on_minimap(self) -> bool {
        match self {
            Page::Aiming(aim) => match aim {
                Aim::Attack | Aim::Guard | Aim::Move | Aim::Run | Aim::Explore => true,
                Aim::Bombard | Aim::Repair | Aim::Unpack => false,
            },
            Page::Rally | Page::AirRecon => true,
            _ => false,
        }
    }
}

/// Whom the team commands are for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    /// All the player's allies.
    All,
    /// One ally, by player id.
    Side(u32),
}

/// Which of a building's menus something is in: Deploy for what comes out
/// of it, Deploy to Location for what names a transport, Research, and
/// Structures for what a settlement puts up; or a regiment's Build menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Deploy,
    Location,
    /// A settlement's, of designs for whole companies
    /// ([recruiting#settlement-recruits]).
    ///
    /// [recruiting#settlement-recruits]: ../../../../docs/spec/recruiting.toml
    Commission,
    Research,
    Structures,
    Build,
}

/// How a recruiter's menu shows one of its entries.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Offer {
    Offered,
    /// Shown, but not pressable.
    Greyed,
    /// Left out, its slot kept empty.
    Hidden,
}

impl From<&Lacking> for Offer {
    fn from(lacking: &Lacking) -> Offer {
        if lacking.hidden {
            Offer::Hidden
        } else if lacking.is_empty() {
            Offer::Offered
        } else {
            Offer::Greyed
        }
    }
}

/// What a button is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Entry {
    /// Index into [`ORDERS`].
    Order(usize),
    Cancel,
    Open(Menu),
    /// Index into everything the selected building recruits.
    Recruit(usize),
    /// Index into what the selected building researches.
    Research(usize),
    /// Packs the selected building up.
    Pack,
    /// Sells the selected building, once the player's sure.
    Sell,
    /// Waits for a place to set the selected building's rally point.
    Rally,
    /// Waits for a target for the selected airfield's or carriers' air
    /// attack.
    AirAttack,
    /// Waits for a place for the selected airfield's or carriers' air recon.
    AirRecon,
    /// Switches the selected airfield's or carriers' escort on or off.
    Escort,
    /// Has the selected settlement's militia sally forth, or if `false`
    /// stay within its walls.
    Sally(bool),
    /// Selects the organizations attached to the selected HQ.
    CommandAll,
    /// Index into what the selection can build.
    Build(usize),
    /// Index into the structures the selected settlement builds.
    Structure(usize),
    /// Index into what the selected building can be upgraded into.
    Upgrade(usize),
    /// Calls off the selected building site, or the building's upgrade.
    CancelSite,
    /// Takes away the player's selected flare.
    CancelFlare,
    /// Opens the company editor.
    CustomCompany,
    /// Puts the settlement type's favourite designs back as they were
    /// given, once the player's sure.
    ResetFavourites,
    /// Opens the ally page.
    TeamCommands,
    /// Opens the team commands for all allies.
    AllAllies,
    /// Opens them for one ally, by index into [`allies`].
    Ally(usize),
    /// Index into the team commands.
    Team(usize),
    /// Goes back from the ally page or the team commands.
    TeamCancel,
}

/// A grid button, of either interface, at this slot.
#[derive(Component)]
pub struct Slot(pub usize);

/// What there is to show besides the menu's [`Action`]s.
#[derive(Resource, Default, PartialEq)]
pub struct Shown {
    /// Whether the selection is the player's to command, so has a grid.
    pub(crate) commanded: bool,
    /// What's in each slot of the favourites bar, while it's up.
    pub(crate) favourites: Option<Vec<Option<Favourite>>>,
}

impl Shown {
    /// The design in the favourites bar's `slot`.
    pub(crate) fn favourite(&self, slot: usize) -> Option<&Favourite> {
        self.favourites.as_ref()?.get(slot)?.as_ref()
    }

    /// Fills the favourites bar, where `page` has one.
    fn favour(&mut self, page: Page, building: Option<usize>, from: &Designs, looks: &Looks) {
        let (Page::Menu(Menu::Commission), Some(building), Some(player), Some(favourites)) =
            (page, building, from.local.0, &from.looks)
        else {
            return;
        };
        let (sim, kept) = (&from.sim.0, &from.kept);
        self.favourites = favourites::bar(sim, favourites, &looks.names, kept, building, player);
    }
}

/// What the favourites bar is filled from.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Designs<'w> {
    sim: Res<'w, Sim>,
    local: Res<'w, Local>,
    looks: Option<Res<'w, favourites::Looks>>,
    kept: Res<'w, favourites::Favourites>,
}

/// The slot whose press was just refused and why, said while the cursor
/// stays on it.
#[derive(Resource, Default)]
pub struct Refusal(Option<(usize, sim::Refused)>);

pub fn aiming(page: Res<Page>) -> bool {
    page.aiming()
}

/// Goes back to the orders on Escape, and when what the page is for is
/// no longer selected.
pub fn back_out(
    keys: Res<ButtonInput<KeyCode>>,
    selection: Res<Selection>,
    (sim, local): (Res<Sim>, Res<crate::Local>),
    mut page: ResMut<Page>,
    mut seen: bevy::ecs::system::Local<Seen>,
    displays: Res<crate::displays::Displays>,
) {
    let repicked = seen.picked != *selection;
    if repicked {
        seen.picked.clone_from(&selection);
    }
    let cleared = *selection == Selection::Nothing;
    // A settlement's empty place selects it as it opens the menu, which is
    // then that one's.
    let opened = page.is_changed();
    // A menu is the recruiter's, or the builder's, it was opened on: a
    // building, or a ship that deploys to a location.
    let chosen = selection.building();
    let recruiter = recruiter(&sim.0, &selection);
    let switched = std::mem::replace(&mut seen.recruiter, recruiter) != recruiter;
    let builder = builder(&sim.0, selection.organizations());
    let rebuilt = std::mem::replace(&mut seen.builder, builder) != builder;
    let theirs = !crate::selection::commanded(&sim.0, local.0, &selection);
    let gone = match *page {
        Page::Orders => false,
        // Requests of allies are open whoever's things are selected, while
        // there are allies to ask, until something else is selected.
        Page::Allies | Page::Team(_) | Page::Flaring(..) if !allied(&sim.0, local.0) => true,
        Page::Team(Target::Side(side)) | Page::Flaring(_, Target::Side(side))
            if !allies(&sim.0, local.0).contains(&side) =>
        {
            true
        }
        Page::Allies | Page::Team(_) | Page::Flaring(..) => repicked && !cleared,
        _ if theirs => true,
        Page::Placing(_) | Page::Menu(Menu::Build) => builder.is_none() || rebuilt,
        Page::Aiming(_) => selection.organizations().is_empty(),
        Page::Menu(Menu::Structures) => chosen.is_none() || (switched && !opened),
        Page::PlacingStructure(_) => chosen.is_none() || switched,
        Page::Menu(_) => recruiter.is_none() || switched,
        Page::Rally => chosen.is_none(),
        // An air attack or recon is aimed for a building or the carriers
        // selected.
        Page::AirAttack | Page::AirRecon => air_bases(&sim.0, &selection).is_empty(),
        Page::Delivering(_) => recruiter.is_none() || switched,
    };
    // Escape closes a display panel that's up, not the page under it.
    let escaped = keys.just_pressed(KeyCode::Escape) && crate::displays::off_match(Some(displays));
    // A team page that gave way to a selection comes back when that's
    // cleared.
    match *page {
        Page::Allies | Page::Team(_) if gone && !escaped => seen.left = Some(*page),
        Page::Flaring(_, target) if gone && !escaped => seen.left = Some(Page::Team(target)),
        Page::Orders if repicked && cleared => {
            if let Some(left) = seen.left.take().filter(|_| allied(&sim.0, local.0)) {
                page.set_if_neq(left);
                return;
            }
        }
        Page::Orders => {}
        _ => seen.left = None,
    }
    if escaped {
        seen.left = None;
    }
    if gone || escaped {
        page.set_if_neq(Page::Orders);
    }
}

/// What [`back_out`] saw last: the recruiter selected, the builder, and
/// the whole selection; and the team page that gave way to a selection
/// since.
#[derive(Default)]
pub struct Seen {
    recruiter: Option<sim::Target>,
    builder: Option<usize>,
    picked: Selection,
    left: Option<Page>,
}

/// What a grid button plays as it's pressed, where that isn't the
/// command panel's own: none where its layout names silence.
#[derive(Component, Clone, Copy)]
pub struct SlotClick(pub Option<crate::ui::Click>);

/// Has the grid's buttons, of either interface, sound when pressed only
/// while a press can do something.
pub fn sound_slots(
    actions: Actions,
    slots: Query<(Entity, &Slot, Option<&SlotClick>, Has<crate::ui::Click>)>,
    mut commands: Commands,
) {
    for (id, slot, own, clicks) in &slots {
        let ready = actions.at(slot.0).is_some_and(|a| a.face.ready);
        let click = own.map_or(Some(crate::ui::Click::COMMAND), |own| own.0);
        match (click.filter(|_| ready), clicks) {
            (Some(click), false) => _ = commands.entity(id).try_insert(click),
            (None, true) => _ = commands.entity(id).try_remove::<crate::ui::Click>(),
            _ => {}
        }
    }
}

/// A button the grid offers: what it holds, its name, why it can't be
/// pressed now, if it can't, and for a recruit, whether it's delivered to
/// a place.
pub(crate) struct Offered {
    pub(crate) entry: Entry,
    pub(crate) name: String,
    pub(crate) why: Option<String>,
    pub(crate) delivered: bool,
}

/// What the grid offers `selection` selected alone: each button on its
/// orders page and on each menu one of them opens. A menu that can't be
/// opened stands for what's in it.
pub(crate) fn offered_to(world: &mut World, selection: Selection) -> Vec<Offered> {
    use bevy::ecs::system::RunSystemOnce;
    world
        .run_system_once_with(offers, selection)
        .unwrap_or_default()
}

/// [`offered_to`], as a system.
#[allow(clippy::too_many_arguments)]
fn offers(
    In(selection): In<Selection>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    local: Res<Local>,
    (groups, orders): (Res<ControlGroups>, Res<crate::Orders>),
    bindings: Res<crate::keys::Bindings>,
    log: Option<Res<crate::messages::MessageLog>>,
    designs: Designs,
) -> Vec<Offered> {
    let people = crate::chat::people(&orders, local.0);
    let (selected, building) = (selection.organizations(), selection.building());
    let behavior = groups.behavior(selected);
    let recruiter = recruiter(&sim.0, &selection);
    let menu = looks.menu(&sim.0, recruiter);
    let from = menu::From {
        sim: &sim.0,
        looks: &looks,
        local: local.0,
        refusal: &Refusal::default(),
        bindings: &bindings,
        ally_names: &[],
        log: log.as_deref(),
    };
    let mut pages = vec![Page::Orders];
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&page) = pages.get(at) {
        at += 1;
        let holds = layout::contents(page, &sim.0, &looks, &selection, local.0, behavior, &people);
        let mut shown = Shown::default();
        shown.favour(page, building, &designs, &looks);
        for Described { id, action, .. } in describe(&holds, page, &selection, &from) {
            let why = action.why();
            let delivered = match action.entry {
                Entry::Recruit(i) => menu.get(i).is_some_and(|r| r.menu == Menu::Location),
                _ => false,
            };
            match action.opens() {
                Some(menu) if why.is_none() => pages.push(Page::Menu(menu)),
                opens => out.push(Offered {
                    entry: opens.map_or(action.entry, Entry::Open),
                    name: id,
                    why,
                    delivered,
                }),
            }
        }
        for (i, favourite) in shown.favourites.iter().flatten().enumerate() {
            out.extend(favourite.as_ref().map(|f| Offered {
                entry: Entry::Recruit(i),
                name: f.called.clone(),
                why: tips::favourite_why(f, &looks),
                delivered: false,
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A match of the player, 1, allied to 2, whose building is 0, with
    /// nothing selected and the grid on `page`.
    fn app(page: Page) -> App {
        let mut players: Vec<_> = [1, 2].map(crate::tests::player).into();
        for p in &mut players {
            p.relations = vec![map::Relation::Ally; 2];
        }
        let sides = sim::Sides {
            players,
            ..Default::default()
        };
        let pathing = map::Pathing::uniform(8, map::Domain::Land);
        let mut world = sim::World::from_organizations(sides, pathing, &[]);
        world.add_buildings(&[map::Building {
            id: 9,
            template: "hq".into(),
            owner: 2,
            position: [20.0, 20.0],
            facing: [0.0, -1.0],
            fighter: Default::default(),
            health: 1.0,
            zone: None,
            members: Vec::new(),
            obstacle: None,
            deploy: None,
            organization: None,
            awake: false,
            stockpile: 0.0,
            states: Vec::new(),
            uncommanded: false,
        }]);
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Selection>()
            .init_resource::<crate::displays::Displays>()
            .insert_resource(Sim(world))
            .insert_resource(Local(Some(1)))
            .insert_resource(page)
            .add_systems(Update, back_out);
        app.update();
        app
    }

    fn pick(app: &mut App, building: Option<usize>) {
        *app.world_mut().resource_mut::<Selection>() =
            building.map_or(Selection::Nothing, Selection::Building);
        app.update();
    }

    fn page(app: &App) -> Page {
        *app.world().resource::<Page>()
    }

    #[test]
    fn a_team_page_gives_way_to_a_selection_and_comes_back_when_it_s_cleared() {
        let team = Page::Team(Target::Side(2));
        let mut app = app(team);
        assert_eq!(page(&app), team);
        // A building of someone else's: the selection's commands.
        pick(&mut app, Some(0));
        assert_eq!(page(&app), Page::Orders);
        pick(&mut app, None);
        assert_eq!(page(&app), team);
        // Clearing what's already clear leaves the page as it is.
        pick(&mut app, None);
        assert_eq!(page(&app), team);
    }

    #[test]
    fn a_flare_being_aimed_gives_way_to_a_selection_and_its_team_page_comes_back() {
        let mut app = app(Page::Flaring(0, Target::All));
        pick(&mut app, Some(0));
        assert_eq!(page(&app), Page::Orders);
        pick(&mut app, None);
        assert_eq!(page(&app), Page::Team(Target::All));
    }

    #[test]
    fn a_team_page_gives_way_to_a_selected_flare() {
        let team = Page::Team(Target::All);
        let mut app = app(team);
        *app.world_mut().resource_mut::<Selection>() = Selection::Flare(7);
        app.update();
        assert_eq!(page(&app), Page::Orders);
    }

    #[test]
    fn a_ships_deploy_to_location_menu_and_aiming_stay_while_it_is_selected() {
        let mut rules = sim::Rules::default();
        (rules.recruit_lists).insert("soldier".into(), vec!["boat".into()]);
        let mut app = app(Page::Orders);
        let mut sim = crate::orders::testing::fresh_by(rules);
        // A lone unit, as a ship is.
        sim.organizations[0].template = "soldier".into();
        app.insert_resource(Sim(sim));
        *app.world_mut().resource_mut::<Selection>() = Selection::Organizations(vec![0]);
        app.update();
        for open in [Page::Menu(Menu::Location), Page::Delivering(0)] {
            app.insert_resource(open);
            app.update();
            assert_eq!(page(&app), open);
        }
        pick(&mut app, None);
        assert_eq!(page(&app), Page::Orders);
    }

    #[test]
    fn a_menu_of_structures_opened_as_its_settlement_is_selected_stays_until_another_is() {
        // `object-display#empty-place-click`, from the settlements' page
        let menu = Page::Menu(Menu::Structures);
        let mut app = app(Page::Orders);
        app.insert_resource(Sim(crate::object_display::tests::town()));
        app.update();
        *app.world_mut().resource_mut::<Page>() = menu;
        pick(&mut app, Some(0));
        assert_eq!(page(&app), menu);
        app.update();
        assert_eq!(page(&app), menu);
        pick(&mut app, Some(1));
        assert_eq!(page(&app), Page::Orders);
    }

    #[test]
    fn a_team_page_goes_with_the_ally_it_was_for() {
        let mut app = app(Page::Team(Target::Side(2)));
        let mut sim = app.world_mut().resource_mut::<Sim>();
        sim.0.sides.players[0].relations[1] = map::Relation::Enemy;
        app.update();
        assert_eq!(page(&app), Page::Orders);
    }

    #[test]
    fn a_ready_slot_plays_its_own_click_or_the_command_panels() {
        use crate::ui::Click;

        let mut world = World::new();
        let mut action = |slot, ready| world.spawn(menu::tests::action(slot, "", ready)).id();
        let [_, _, third] = [action(0, true), action(1, true), action(2, false)];
        let plain = world.spawn(Slot(0)).id();
        let silenced = world.spawn((Slot(1), SlotClick(None))).id();
        let waiting = world.spawn((Slot(2), SlotClick(Some(Click::PUSH)))).id();
        let settle = world.register_system(sound_slots);
        world.run_system(settle).unwrap();
        let clicks = |world: &World, slot| world.get::<Click>(slot).is_some();
        assert!(clicks(&world, plain));
        // Its layout names silence.
        assert!(!clicks(&world, silenced));
        assert!(!clicks(&world, waiting));
        // Once a press can do something, and until it can't.
        world.get_mut::<menu::Action>(third).unwrap().face.ready = true;
        world.run_system(settle).unwrap();
        assert!(clicks(&world, waiting));
        world.get_mut::<menu::Action>(third).unwrap().face.ready = false;
        world.run_system(settle).unwrap();
        assert!(!clicks(&world, waiting));
    }
}
