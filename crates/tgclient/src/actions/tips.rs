//! What a button's tooltip says: what it does, costs and needs, or why
//! it can't be pressed.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use tgsim::{Lacking, Researchable};

use crate::company_editor::{Editor, Telling};
use crate::favourites::{self, Favourite, FavouriteButton};
use crate::keys::Bindings;
use crate::resource_bar::{Preview, Previewed};
use crate::ui::Marked;
use crate::{Local, Selection, Sim};

use super::aim::{Struck, attack_at};
use super::layout::builds;
use super::looks::{Looks, Quantity, look_of};
use super::press::bound;
use super::{Aim, Entry, Give, ORDERS, Page, Refusal, Shown, Slot};

/// What the tooltip says: the button's name, what it does, a table of
/// such as what it costs, and why it can't be pressed.
#[derive(Clone, PartialEq, Default, Debug)]
pub struct Tip {
    /// A line over the title for another key that works on it, marked.
    pub(crate) ahead: Option<Marked>,
    /// The button's name, with the key that presses it marked.
    pub title: Marked,
    pub help: Option<String>,
    /// What it needs, where that's said ahead of what it costs.
    pub(crate) needs: Option<String>,
    pub table: Vec<Row>,
    /// Lines under the table.
    pub notes: Vec<String>,
    pub why: Option<String>,
    /// Lines under all that, such as what a company's made up of, each
    /// group apart from what's above it.
    pub(crate) groups: Vec<Vec<favourites::Line>>,
}

impl Tip {
    /// Whether anything's said under its title.
    pub(crate) fn more(&self) -> bool {
        self.help.is_some()
            || self.needs.is_some()
            || !self.table.is_empty()
            || !self.notes.is_empty()
            || self.why.is_some()
            || !self.groups.is_empty()
    }
}

/// A row of the tooltip's table, such as Cost and what it is.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub label: String,
    pub amounts: Vec<Quantity>,
}

/// Previews on the resource bar what the order being aimed, or the
/// button under the cursor, would do to the economy, and forgets a
/// refusal once the cursor's left its button, whichever interface draws
/// the grid.
#[allow(clippy::too_many_arguments)]
pub fn hover(
    page: Res<Page>,
    selection: Res<Selection>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    shown: Res<Shown>,
    local: Res<Local>,
    editor: Res<Editor>,
    slots: Query<(&Slot, &Hovered)>,
    favourites: Query<(&FavouriteButton, &Hovered)>,
    mut refusal: ResMut<Refusal>,
    mut preview: ResMut<Preview>,
) {
    for (slot, hover) in &slots {
        if !hover.get() && refusal.0.is_some_and(|(s, _)| s == slot.0) {
            refusal.0 = None;
        }
    }
    let (selected, building) = (selection.organizations(), selection.building());
    // What was under the cursor goes with the selection.
    let previewed = match crate::selection::commanded(&sim.0, local.0, &selection) {
        // While a company's being designed, what it would cost is all
        // that's previewed ([recruiting#editor-preview]).
        //
        // [recruiting#editor-preview]: ../../../../docs/spec/recruiting.toml
        true if let Some(open) = &editor.0 => open.company(&sim.0).map(|company| {
            Previewed::Commission(tgsim::Target::Building(open.building), Box::new(company))
        }),
        true => {
            let recruiter = super::recruiter(&sim.0, &selection);
            let favourite = company_under(&favourites, &shown, &sim.0, building);
            favourite
                .map(|(_, b, company)| {
                    Previewed::Commission(tgsim::Target::Building(b), Box::new(company))
                })
                .or_else(|| {
                    previewed(
                        *page,
                        &sim.0,
                        &looks,
                        &shown,
                        selected,
                        (building, recruiter),
                        &slots,
                    )
                })
        }
        false => None,
    };
    if preview.0 != previewed {
        preview.0 = previewed;
    }
}

/// What the button under the cursor would do to the economy, or else the
/// order being aimed.
pub(crate) fn previewed(
    page: Page,
    sim: &tgsim::World,
    looks: &Looks,
    shown: &Shown,
    selected: &[usize],
    (building, recruiter): (Option<usize>, Option<tgsim::Target>),
    slots: &Query<(&Slot, &Hovered)>,
) -> Option<Previewed> {
    let unpacking = match selected {
        &[r] => Some(r).filter(|&r| {
            sim.organizations
                .get(r)
                .is_some_and(|r| r.unpacks.is_some())
        }),
        _ => None,
    };
    let hovered = (slots.iter())
        .filter(|(_, hover)| hover.get())
        .find_map(|(slot, _)| shown.entries[slot.0]);
    match hovered {
        Some(Entry::Recruit(i)) => (looks.menu(sim, recruiter).get(i)).and_then(|r| {
            Some(Previewed::Commission(
                recruiter?,
                Box::new(r.organization.clone()?),
            ))
        }),
        Some(Entry::Research(i)) => {
            let list = building.map_or(&[][..], |b| sim.research_list(b));
            list.get(i).cloned().map(Previewed::Research)
        }
        Some(Entry::Order(i)) if ORDERS[i].1 == Some(Give::Aim(Aim::Unpack)) => {
            unpacking.map(Previewed::Unpack)
        }
        Some(Entry::Build(i)) => builds(sim, selected).get(i).cloned().map(Previewed::Build),
        _ => match page {
            Page::Placing(i) => builds(sim, selected).get(i).cloned().map(Previewed::Build),
            Page::Aiming(Aim::Unpack) => unpacking.map(Previewed::Unpack),
            Page::Delivering(_) => (looks.delivered(sim, recruiter, page))
                .and_then(|r| Some(Previewed::Commission(recruiter?, Box::new(r.clone())))),
            _ => None,
        },
    }
}

/// The favourite under the cursor, by its slot, with the building at the
/// centre of its settlement and the company it makes.
fn company_under(
    buttons: &Query<(&FavouriteButton, &Hovered)>,
    shown: &Shown,
    sim: &tgsim::World,
    building: Option<usize>,
) -> Option<(usize, usize, tgmap::Organization)> {
    let slot = favourites::hovered(buttons)?;
    let favourite = shown.favourite(slot)?;
    // The bar may be from before the selection changed.
    let settlement = favourites::settlement(sim, building)?;
    let company = sim.design(settlement, &favourite.design)?;
    Some((slot, building?, company))
}

/// The tooltip of the `favourite` whose key is `key` and which makes
/// `company` at the building at `building` ([recruiting#design-tooltip]).
///
/// [recruiting#design-tooltip]: ../../../../docs/spec/recruiting.toml
fn favourite_tip(
    favourite: &Favourite,
    key: Option<&crate::keys::KeyName>,
    sim: &tgsim::World,
    looks: &Looks,
    building: usize,
    company: &tgmap::Organization,
) -> Tip {
    let title = favourite.title.as_str();
    Tip {
        title: key.map_or_else(|| Marked::plain(title), |key| key.lead(title)),
        table: match favourite.offered() {
            true => looks.economy(sim, building, company),
            false => Vec::new(),
        },
        why: required(&favourite.lacks, looks),
        groups: vec![favourite.lines.clone()],
        ..default()
    }
}

/// What the company editor says of the design in hand, whatever isn't
/// offered of it.
fn draft_tip(telling: &Telling, sim: &tgsim::World, looks: &Looks) -> Option<Tip> {
    let open = telling.editor.0.as_ref()?;
    let (at, player) = ((open.building, open.settlement), open.player);
    let designs = telling.designs.as_ref()?;
    let design = open.design.clone();
    let mut drawn = favourites::favourite(sim, designs, &looks.names, design, at, player)?;
    drawn.lacks = Lacking::default();
    drawn.lines.iter_mut().for_each(|line| line.offered = true);
    let company = open.company(sim)?;
    Some(favourite_tip(
        &drawn,
        None,
        sim,
        looks,
        open.building,
        &company,
    ))
}

/// The line for the key that keeps the company editor's design in the
/// favourite's `slot`, while that's open.
fn save_line(telling: &Telling, bindings: &Bindings, slot: usize) -> Option<Marked> {
    telling.editor.0.as_ref()?;
    let key = bindings.key(&favourites::saves_in(slot))?;
    let (before, after) = telling.designs.as_ref()?.save.split_once("%s")?;
    Some(Marked {
        before: format!("{before}("),
        key: key.name().to_string(),
        after: format!("){after}"),
    })
}

/// What the tooltip says something `lacks`, if it can be named.
pub(crate) fn required(lacks: &Lacking, looks: &Looks) -> Option<String> {
    let names: Vec<String> = (lacks.properties.iter())
        .chain(&lacks.structures)
        .map(|id| looks.names.get(id).map_or(id.to_string(), Clone::clone))
        .collect();
    (!names.is_empty()).then(|| format!("{}: {}", looks.requires, names.join(", ")))
}

/// Why `favourite` can't be recruited now, if that's for what it needs.
pub(super) fn favourite_why(favourite: &Favourite, looks: &Looks) -> Option<String> {
    (!favourite.offered())
        .then(|| required(&favourite.lacks, looks).unwrap_or("Not available".into()))
}

/// Why each of the favourites bar's buttons that can't do anything now
/// can't.
pub(crate) fn favourite_whys(world: &World) -> Vec<Option<String>> {
    let (Some(shown), Some(looks)) = (world.get_resource::<Shown>(), world.get_resource::<Looks>())
    else {
        return Vec::new();
    };
    let editing = (world.get_resource::<Editor>()).is_some_and(|editor| editor.0.is_some());
    (shown.favourites.iter().flatten())
        .map(|f| match f {
            // Any can be loaded into the company editor.
            _ if editing => None,
            Some(f) => favourite_why(f, looks),
            None => Some("Empty".into()),
        })
        .collect()
}

/// What the tooltip says, whichever interface shows it.
#[derive(Resource, Default)]
pub struct Said(pub Option<Tip>);

/// Has the tooltip say what the grid's button under the cursor is, or else
/// what the order being aimed wants.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn tell(
    page: Res<Page>,
    selection: Res<Selection>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    shown: Res<Shown>,
    (slots, favourites): (
        Query<(&Slot, &Hovered)>,
        Query<(&FavouriteButton, &Hovered)>,
    ),
    local: Res<Local>,
    focus: Res<crate::Focus>,
    refusal: Res<Refusal>,
    bindings: Res<Bindings>,
    (leaders, log): (
        Res<crate::Leaders>,
        Option<Res<crate::messages::MessageLog>>,
    ),
    tooltips: Res<crate::ui::Tooltips>,
    mut telling: Telling,
    mut said: ResMut<Said>,
) {
    // The ally page's buttons are named for the sides they're for.
    let map = log.as_ref().map(|l| l.map_strings()).unwrap_or_default();
    let ally_names: Vec<String> = (super::allies(&sim.0, local.0).into_iter())
        .filter_map(|side| sim.0.sides.player(side))
        .map(|p| leaders.owner(p, &sim.0.sides, &map))
        .collect();
    let building = selection.building();
    // Others' things have only the team commands, as if nothing of the
    // player's were selected.
    let (selected, building) = match crate::selection::commanded(&sim.0, local.0, &selection) {
        true => (selection.organizations(), building),
        false => (&[][..], None),
    };
    let tip = match shown.commanded {
        true => {
            let theirs = selected.is_empty() && building.is_none();
            let under = (slots.iter()).find_map(|(slot, hover)| {
                let entry = shown.entries[slot.0].filter(|_| hover.get())?;
                // A grid from before the selection changed may still hold
                // the player's own entries, which need what was selected.
                let team = matches!(
                    entry,
                    Entry::TeamCommands
                        | Entry::AllAllies
                        | Entry::Ally(_)
                        | Entry::Team(_)
                        | Entry::TeamCancel
                );
                (team || !theirs).then_some((slot.0, entry))
            });
            let hovered = under.map(|(slot, entry)| {
                let tip = Grounds {
                    page: *page,
                    sim: &sim.0,
                    looks: &looks,
                    shown: &shown,
                    selected,
                    building,
                    recruiter: super::recruiter(&sim.0, &selection).filter(|_| !theirs),
                    refusal: &refusal,
                    bindings: &bindings,
                    ally_names: &ally_names,
                    log: log.as_deref(),
                };
                tip.of(slot, entry)
            });
            let hovered = hovered.or_else(|| {
                let slot = shown
                    .favourites
                    .as_ref()
                    .and(favourites::hovered(&favourites))?;
                let ahead = save_line(&telling, &bindings, slot);
                let Some((_, b, company)) = company_under(&favourites, &shown, &sim.0, building)
                else {
                    return ahead.is_some().then(|| Tip { ahead, ..default() });
                };
                let key = bindings.key(&favourites::asks(slot));
                let favourite = shown.favourite(slot)?;
                let tip = favourite_tip(favourite, key, &sim.0, &looks, b, &company);
                Some(Tip { ahead, ..tip })
            });
            let hovered = hovered.or_else(|| telling.under(&sim.0, &looks));
            // What an order being aimed wants is said whatever the option,
            // as is everything while a company's being designed.
            let hovered = hovered.filter(|_| tooltips.0 || telling.editor.0.is_some());
            prompted(hovered, *page, &looks, &sim.0, selected, local.0, *focus)
        }
        false => None,
    };
    if said.0 != tip {
        said.0 = tip;
    }
    let drafted = draft_tip(&telling, &sim.0, &looks);
    if telling.drafted.0 != drafted {
        telling.drafted.0 = drafted;
    }
}

/// Why each of the grid's buttons that can't do anything now can't, as
/// its tooltip says.
pub(crate) fn whys(world: &mut World) -> [Option<String>; super::SLOTS] {
    use bevy::ecs::system::RunSystemOnce;
    world.run_system_once(dimmed).unwrap_or_default()
}

/// [`whys`], as a system.
#[allow(clippy::too_many_arguments)]
fn dimmed(
    page: Res<Page>,
    selection: Res<Selection>,
    sim: Res<Sim>,
    looks: Res<Looks>,
    shown: Res<Shown>,
    local: Res<Local>,
    refusal: Res<Refusal>,
    bindings: Res<Bindings>,
    log: Option<Res<crate::messages::MessageLog>>,
) -> [Option<String>; super::SLOTS] {
    if !shown.commanded {
        return Default::default();
    }
    let (selected, building) = match crate::selection::commanded(&sim.0, local.0, &selection) {
        true => (selection.organizations(), selection.building()),
        false => (&[][..], None),
    };
    let theirs = selected.is_empty() && building.is_none();
    let recruiter = super::recruiter(&sim.0, &selection).filter(|_| !theirs);
    let on = (*page, selected, building, recruiter);
    whys_of(
        on,
        &sim.0,
        &looks,
        &shown,
        &refusal,
        &bindings,
        log.as_deref(),
    )
}

/// Why each of `shown`'s buttons that can't do anything now can't, with the
/// grid on a page for what's selected, and the recruiter its menus are of.
pub(super) fn whys_of(
    (page, selected, building, recruiter): (Page, &[usize], Option<usize>, Option<tgsim::Target>),
    sim: &tgsim::World,
    looks: &Looks,
    shown: &Shown,
    refusal: &Refusal,
    bindings: &Bindings,
    log: Option<&crate::messages::MessageLog>,
) -> [Option<String>; super::SLOTS] {
    let mut whys: [Option<String>; super::SLOTS] = Default::default();
    let grounds = Grounds {
        page,
        sim,
        looks,
        shown,
        selected,
        building,
        recruiter,
        refusal,
        bindings,
        ally_names: &[],
        log,
    };
    for (slot, why) in whys.iter_mut().enumerate() {
        let dim = shown.faces[slot].as_ref().is_some_and(|f| !f.ready);
        if let Some(entry) = shown.entries[slot].filter(|_| dim) {
            let tip = grounds.of(slot, entry);
            // A greyed technology's says only what it wants, as its title.
            let wants = || {
                let Marked { before, key, after } = tip.title.clone();
                before + &key + &after
            };
            *why = Some(tip.why.clone().unwrap_or_else(wants));
        }
    }
    whys
}

/// What a grid button's tooltip is worked out from.
struct Grounds<'a> {
    page: Page,
    sim: &'a tgsim::World,
    looks: &'a Looks,
    shown: &'a Shown,
    selected: &'a [usize],
    building: Option<usize>,
    /// What the selection's recruit menus are of.
    recruiter: Option<tgsim::Target>,
    refusal: &'a Refusal,
    bindings: &'a Bindings,
    ally_names: &'a [String],
    /// For the names of what's refused.
    log: Option<&'a crate::messages::MessageLog>,
}

impl Grounds<'_> {
    /// The tooltip of the button in `slot`, holding `entry`.
    fn of(&self, slot: usize, entry: Entry) -> Tip {
        let Grounds {
            page,
            sim,
            looks,
            shown,
            building,
            recruiter,
            ..
        } = *self;
        let Shown {
            lacks, researches, ..
        } = shown;
        let menu = looks.menu(sim, recruiter);
        let topics = looks.topics(sim, building);
        let list = building.map_or(&[][..], |b| sim.research_list(b));
        let list = &list[..list.len().min(topics.len())];
        let builds = builds(sim, self.selected);
        // Why it can't be pressed, when that's down to the player.
        let mut why = None;
        let mut table = Vec::new();
        let mut notes = Vec::new();
        // A greyed technology's tooltip says only what it wants.
        let mut only = None;
        let look = look_of(
            entry,
            sim,
            looks,
            self.selected,
            building,
            recruiter,
            &builds,
        );
        let name = match entry {
            Entry::Ally(n) => self.ally_names.get(n).map_or("", String::as_str),
            _ => look.name.as_str(),
        };
        let ready = shown.faces[slot].as_ref().is_some_and(|f| f.ready);
        match entry {
            Entry::Research(i) => {
                let topic = &topics[i];
                table.extend(topic.economy.iter().cloned());
                notes.extend(topic.notes.iter().cloned());
                if let Researchable::Lacking(missing) = &researches[i] {
                    let names: Vec<String> = (missing.iter())
                        .map(|id| looks.names.get(id).map_or(id.to_string(), Clone::clone))
                        .collect();
                    let with = [topic.look.name.as_str(), &names.join(", ")];
                    only = Some(fill(&looks.research_requires, &with));
                }
            }
            Entry::Build(i) => {
                if let Some(b) = builds.get(i).and_then(|t| looks.buildable(t)) {
                    table.extend(b.economy.iter().cloned());
                    notes.extend(b.notes.iter().cloned());
                }
            }
            Entry::Recruit(i) => {
                let mut economy = menu[i].economy.clone();
                // What it costs here, shown rounded up as it's charged.
                if let (true, Some(at), Some(cost)) =
                    (menu[i].costed, recruiter, economy.first_mut())
                {
                    let times = sim.multiplier_at(at);
                    for q in &mut cost.amounts {
                        q.amount = (q.amount * times).ceil();
                    }
                }
                table.extend(economy);
                why = required(&lacks[i], looks);
            }
            _ => {}
        }
        let refused = (self.refusal.0).filter(|(s, _)| *s == slot).map(|(_, r)| r);
        // In the game's words where it has them, as the log says it.
        let said = match (entry, refused, recruiter) {
            (Entry::Recruit(i), Some(r), Some(at)) => {
                super::press::recruit_refused(sim, looks, self.log, at, i, r)
            }
            _ => None,
        };
        let why = match (ready, why, refused) {
            (_, _, Some(_)) if said.is_some() => said,
            (_, _, Some(refused)) => Some(refused_why(refused).to_string()),
            (true, _, _) => None,
            (false, Some(why), _) => Some(why),
            (false, None, _) => Some(look.disabled.clone().unwrap_or("Not yet".into())),
        };
        let names = bound(entry, slot, page, (menu, &builds, &looks.team), list);
        let key = names.iter().find_map(|action| self.bindings.key(action));
        let help = match (entry, building) {
            (Entry::Sell, Some(b)) => {
                (look.help.as_deref()).map(|help| fill(help, &[&sim.sale_value(b).to_string()]))
            }
            _ => look.help.clone(),
        };
        match only {
            Some(only) => Tip {
                title: Marked::plain(only.as_str()),
                ..default()
            },
            None => Tip {
                title: match key {
                    Some(key) => key.mark(name),
                    None => Marked::plain(name),
                },
                help,
                table,
                notes,
                why,
                ..default()
            },
        }
    }
}

/// The tooltip of the button under the cursor, or with none, what the
/// order being aimed wants.
fn prompted(
    hovered: Option<Tip>,
    page: Page,
    looks: &Looks,
    sim: &tgsim::World,
    selected: &[usize],
    local: Option<u32>,
    focus: crate::Focus,
) -> Option<Tip> {
    let prompt = |title: &str| {
        Some(Tip {
            title: Marked::plain(title),
            ..default()
        })
    };
    match (hovered, page) {
        (Some(tip), _) => Some(tip),
        (None, Page::Aiming(Aim::Unpack)) => prompt("Left click where to unpack"),
        (None, Page::Aiming(Aim::Attack)) => {
            prompt(match local.map(|p| attack_at(sim, p, focus)) {
                Some(Struck::Friend(_)) => "Can't attack a friend",
                Some(Struck::Neutral(_)) => "Can't attack a neutral",
                _ => "Left click an enemy or where to attack",
            })
        }
        (None, Page::Aiming(Aim::Bombard)) => prompt("Left click what or where to bombard"),
        (None, Page::Aiming(Aim::Guard)) => prompt("Left click what or where to guard"),
        (None, Page::Aiming(Aim::Repair)) => prompt("Left click what to repair"),
        (None, Page::Aiming(Aim::Explore)) => prompt("Left click where to explore"),
        (None, Page::Aiming(_)) => prompt("Left click where to go"),
        (None, Page::Rally) => prompt("Left click where new regiments go"),
        (None, Page::AirAttack) => prompt("Left click on a target to air attack"),
        (None, Page::AirRecon) => prompt("Left click where to scout"),
        (None, Page::Delivering(_)) => prompt("Left click where to deploy"),
        (None, Page::Flaring(i, _)) if looks.gives_building(i) => prompt("Left click what to give"),
        (None, Page::Flaring(i, _)) if looks.requests_building(i) => {
            prompt("Left click what to ask for")
        }
        (None, Page::Flaring(..)) => prompt("Left click what or where to flare"),
        (None, Page::Placing(i)) => {
            let built = builds(sim, selected).into_iter().nth(i);
            prompt(
                match built.is_some_and(|t| sim.rules().axis_locked.contains(&t)) {
                    true => "Left click where to build",
                    false => "Left click where to build, or drag to turn it",
                },
            )
        }
        (None, _) => None,
    }
}

/// `text` with each `%s` filled in turn from `with`.
pub(crate) fn fill(text: &str, with: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = text;
    for w in with {
        let Some((before, after)) = rest.split_once("%s") else {
            break;
        };
        out.push_str(before);
        out.push_str(w);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Why an order was refused, for the tooltip, where the game's data has no
/// words for it: what's asked about first, such as selling, and can't be done.
fn refused_why(refused: tgsim::Refused) -> &'static str {
    match refused {
        tgsim::Refused::NotYours => "Not yours",
        tgsim::Refused::Routing => "Routing",
        tgsim::Refused::Exhausted => "Exhausted",
        _ => "Can't now",
    }
}
