//! The company designs a player keeps for each type of settlement, and the
//! bar that recruits them while the Recruit menu's open, for either
//! interface to draw ([recruiting#favourite-slots]). The bar is up while
//! [`Shown::favourites`](crate::actions::Shown) has any.
//!
//! [recruiting#favourite-slots]: ../../../docs/spec/recruiting.toml

use std::collections::{BTreeMap, HashMap};

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use serde::{Deserialize, Serialize};
use tgdata::Id;
use tgsim::{Design, Lacking};

use crate::actions::Shown;
use crate::components::{Control, ControlOf, Dimmed};
use crate::intent::{Asks, LeftOnly};
use crate::ui::Shade;
use crate::{Drawn, Loaded};

/// The layouts' widget for the bar, which its keys are bound to.
pub(crate) const WIDGET: &str = "FavoritesDisplay";
/// What a favourite's button and key ask for, before its slot.
const RECRUIT: &str = "RecruitFavorite";
/// What the key that keeps the company editor's design in a slot asks for,
/// before the slot.
const SAVE: &str = "SaveToFavorite";
/// What a right click on a favourite asks for, before its slot.
const EDIT: &str = "EditFavorite";
/// The button that puts the defaults back.
pub(crate) const RESET: &str = "ResetFavorites";
/// The button that opens the company editor.
pub(crate) const CUSTOM: &str = "CustomCompany";

/// A design as it's kept: its template, and the unit in each slot of its
/// layout that's told apart from the template's, by the slot's index, an
/// emptied one's having no name.
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Saved {
    pub template: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub units: BTreeMap<String, String>,
}

/// The favourites kept for a settlement type, by their slot's index.
pub type Slots = BTreeMap<String, Saved>;

/// The player's favourites for each settlement type they've changed them
/// for, by its template; the rest have the [defaults](Looks)
/// ([recruiting#favourites-kept]).
///
/// [recruiting#favourites-kept]: ../../../docs/spec/recruiting.toml
#[derive(Resource, Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(transparent)]
pub struct Favourites(pub BTreeMap<String, Slots>);

impl Favourites {
    /// Takes over from `was` what `now` has for each settlement type it
    /// changed, whole, so a slot emptied since doesn't linger; whether that
    /// changed any.
    pub(crate) fn note(&mut self, was: &Favourites, now: &Favourites) -> bool {
        let mut changed = false;
        for (settlement, slots) in &now.0 {
            if was.0.get(settlement) != Some(slots) && self.0.get(settlement) != Some(slots) {
                self.0.insert(settlement.clone(), slots.clone());
                changed = true;
            }
        }
        changed
    }

    /// Puts `settlement`'s back to its defaults.
    pub(crate) fn reset(&mut self, looks: &Looks, settlement: &Id) {
        let slots = looks.default(settlement);
        self.0.insert(settlement.to_string(), slots);
    }

    /// Keeps `design` in `settlement`'s `slot`, in place of what's there.
    /// One with no template yet leaves the slot empty.
    pub(crate) fn store(&mut self, looks: &Looks, settlement: &Id, slot: usize, design: &Design) {
        let kept =
            (self.0.entry(settlement.to_string())).or_insert_with(|| looks.default(settlement));
        match Saved::of(design) {
            Some(saved) => kept.insert(slot.to_string(), saved),
            None => kept.remove(&slot.to_string()),
        };
    }
}

impl Saved {
    /// `design` as it's kept; none for one with no template.
    fn of(design: &Design) -> Option<Saved> {
        let units = design.units.iter().enumerate().map(|(slot, unit)| {
            let unit = unit.as_ref().map(Id::to_string);
            (slot.to_string(), unit.unwrap_or_default())
        });
        Some(Saved {
            template: design.template.as_ref()?.to_string(),
            units: units.collect(),
        })
    }

    /// The design this keeps, a slot it says nothing of having the
    /// template's own unit; none where the template has no such slot.
    fn design(&self, sim: &tgsim::World) -> Option<Design> {
        let template = Id::from(self.template.as_str());
        let mut units = sim.rules().blueprints.get(&template)?.units().to_vec();
        for (slot, unit) in &self.units {
            let unit = (!unit.is_empty()).then(|| Id::from(unit.as_str()));
            *units.get_mut(slot.parse::<usize>().ok()?)? = unit;
        }
        Some(Design {
            template: Some(template),
            units,
        })
    }
}

/// What the game's data says of favourites, loaded with the match.
#[derive(Resource, Default)]
pub struct Looks {
    /// The templates each settlement type's start as.
    defaults: HashMap<Id, Vec<Id>>,
    /// How many there are, and in how many rows.
    slots: usize,
    pub(crate) rows: usize,
    /// The kind of slot each of a button's small pictures is of, in order
    /// across then down, and how many rows they're in.
    kinds: Vec<Id>,
    pub(crate) role_rows: usize,
    /// The picture for each part a unit plays, by its property, and for no
    /// unit.
    glyphs: HashMap<Id, String>,
    /// What each of those parts is called.
    pub(crate) role_names: HashMap<Id, String>,
    empty: Option<String>,
    /// Each unit's icon.
    icons: HashMap<Id, String>,
    /// A design's title, given its front unit's name, and how many of a
    /// unit there are.
    title: String,
    number: String,
    /// What's asked before a reset.
    pub(crate) reset: String,
    /// What's said of the key that keeps a design, given the key.
    pub(crate) save: String,
}

impl Looks {
    /// The defaults for `settlement`, as they're kept. A design names only
    /// what differs from its template, so these name no units.
    fn default(&self, settlement: &Id) -> Slots {
        let templates = self.defaults.get(settlement).map_or(&[][..], Vec::as_slice);
        (templates.iter().take(self.slots).enumerate())
            .map(|(i, t)| {
                let saved = Saved {
                    template: t.to_string(),
                    ..default()
                };
                (i.to_string(), saved)
            })
            .collect()
    }

    /// How many buttons there are to a row.
    pub(crate) fn columns(&self) -> usize {
        self.slots.div_ceil(self.rows.max(1))
    }

    /// How many buttons there are.
    pub(crate) fn slots(&self) -> usize {
        self.slots
    }

    /// The icon of `unit`.
    pub(crate) fn icon(&self, unit: &Id) -> Option<&String> {
        self.icons.get(unit)
    }

    /// How many small pictures each button has.
    pub(crate) fn roles(&self) -> usize {
        self.kinds.len()
    }

    /// Where the `n`th small picture goes: its column and row, and how many
    /// of each there are.
    pub(crate) fn corner(&self, n: usize) -> ([usize; 2], [usize; 2]) {
        let rows = self.role_rows.max(1);
        let columns = self.roles().div_ceil(rows).max(1);
        ([n % columns, n / columns], [columns, rows])
    }
}

/// A design on the bar.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Favourite {
    pub(crate) design: Design,
    /// What scripts call its button.
    pub(crate) called: String,
    pub(crate) title: String,
    pub(crate) icon: Option<String>,
    /// The small pictures, in the order they're drawn.
    pub(crate) roles: Vec<Option<String>>,
    /// What the player lacks for it, and what's in each filled slot.
    pub(crate) lacks: Lacking,
    pub(crate) lines: Vec<Line>,
}

/// A line of a tooltip, such as for what fills a slot, its number in a
/// column of its own.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Line {
    pub(crate) name: String,
    /// How many there are, where that's several, as the game writes it, or
    /// what else is said of what's named.
    pub(crate) number: Option<String>,
    pub(crate) offered: bool,
}

impl Line {
    /// A line of what's there to be had.
    pub(crate) fn new(name: String, number: Option<String>) -> Line {
        Line {
            name,
            number,
            offered: true,
        }
    }
}

impl Favourite {
    /// Whether it can be recruited but for its cost, a limit or a siege
    /// ([recruiting#favourite-disabled]).
    ///
    /// [recruiting#favourite-disabled]: ../../../docs/spec/recruiting.toml
    pub(crate) fn offered(&self) -> bool {
        self.lines.iter().all(|l| l.offered) && self.lacks.is_empty()
    }
}

/// The settlement whose designs the Recruit menu of the building at
/// `building` offers, for one that recruits companies.
pub(crate) fn settlement(sim: &tgsim::World, building: Option<usize>) -> Option<usize> {
    sim.settlement_of(building?)
        .filter(|&s| !sim.company_list(s).is_empty())
}

/// What's in each of the bar's slots for the settlement whose centre is the
/// building at `building`, as it stands for `player`, with `names` for the
/// units.
pub(crate) fn bar(
    sim: &tgsim::World,
    looks: &Looks,
    names: &HashMap<Id, String>,
    kept: &Favourites,
    building: usize,
    player: u32,
) -> Option<Vec<Option<Favourite>>> {
    let settlement = settlement(sim, Some(building))?;
    let kind = &sim.settlements[settlement].template;
    let defaults;
    let saved = match kept.0.get(&kind.to_string()) {
        Some(saved) => saved,
        None => {
            defaults = looks.default(kind);
            &defaults
        }
    };
    let mut seen: HashMap<Id, usize> = HashMap::new();
    let slots = (0..looks.slots).map(|i| {
        let saved = saved.get(&i.to_string())?;
        let design = saved.design(sim)?;
        let mut favourite = favourite(sim, looks, names, design, (building, settlement), player)?;
        // Those of one template are told apart by their order.
        let nth = seen.entry(Id::from(saved.template.as_str())).or_default();
        *nth += 1;
        if *nth > 1 {
            favourite.called += &format!("-{nth}");
        }
        Some(favourite)
    });
    Some(slots.collect())
}

/// `design` as the bar shows it; none for one with no template, or that
/// can't be made.
pub(crate) fn favourite(
    sim: &tgsim::World,
    looks: &Looks,
    names: &HashMap<Id, String>,
    design: Design,
    (building, settlement): (usize, usize),
    player: u32,
) -> Option<Favourite> {
    let template = design.template.as_ref()?;
    let blueprint = sim.rules().blueprints.get(template)?;
    let organization = sim.design(settlement, &design)?;
    let lacks = sim.lacks(player, building, &organization);
    let units = &design.units;
    let name = |unit: &Id| names.get(unit).map_or(unit.to_string(), Clone::clone);
    let glyph = |unit: &Id| {
        let properties = &sim.rules().kinds.get(unit)?.properties;
        (properties.iter()).find_map(|p| looks.glyphs.get(p).cloned())
    };
    let numbers = blueprint.numbers();
    let lines = (units.iter().zip(&numbers))
        .filter_map(|(unit, &number)| {
            let unit = unit.as_ref()?;
            Some(Line {
                name: name(unit),
                number: (number > 1).then(|| looks.number.replace("%d", &number.to_string())),
                offered: sim.unit_offered(player, building, unit).1,
            })
        })
        .collect();
    let front = blueprint.front().and_then(|s| units.get(s)?.as_ref());
    let title = front.map_or(template.to_string(), |u| {
        crate::actions::fill(&looks.title, &[&name(u)])
    });
    Some(Favourite {
        called: format!("action.recruit.{}", crate::ui::slug(template.as_str())),
        title,
        icon: front.and_then(|u| looks.icons.get(u).cloned()),
        roles: roles(looks, blueprint.kinds(), units, glyph),
        lacks,
        lines,
        design,
    })
}

/// The small pictures of a design with `units` in slots of these `kinds`:
/// each kind's in the order of its slots, all of them the one slot's where
/// it has only one ([recruiting#favourite-icon]).
///
/// [recruiting#favourite-icon]: ../../../docs/spec/recruiting.toml
fn roles(
    looks: &Looks,
    kinds: &[Id],
    units: &[Option<Id>],
    glyph: impl Fn(&Id) -> Option<String>,
) -> Vec<Option<String>> {
    (looks.kinds.iter().enumerate())
        .map(|(n, kind)| {
            let nth = looks.kinds[..n].iter().filter(|k| *k == kind).count();
            let ours: Vec<_> = (kinds.iter().zip(units))
                .filter(|(k, _)| *k == kind)
                .map(|(_, unit)| unit)
                .collect();
            let unit = match ours[..] {
                [only] => only.as_ref(),
                _ => ours.get(nth).and_then(|u| u.as_ref()),
            };
            unit.and_then(&glyph).or_else(|| looks.empty.clone())
        })
        .collect()
}

/// Reads what the game's data says of favourites.
pub(crate) fn setup(mut commands: Commands, loaded: Res<Loaded>, drawn: Res<Drawn>) {
    commands.insert_resource(read(&loaded.game, |unit| {
        drawn.0.icon(unit).map(String::from)
    }));
}

/// What `game` says of them, given its units' icons.
fn read(game: &tgdata::GameData, icon: impl Fn(&str) -> Option<String>) -> Looks {
    let strings = game.strings();
    let said = crate::ui::said(&strings);
    let widgets = game.game_widgets();
    let button = (widgets.iter().find(|w| w.name == WIDGET)).and_then(|w| w.find("FavoriteButton"));
    let panel = button.and_then(|b| b.find("RolePanel"));
    let most = button.and_then(|b| b.fields.number("max_roles"));
    let kinds = panel.and_then(|p| p.fields.value("role_property"));
    let heroes = game.heroes().into_iter().map(|h| h.id);
    let units = (game.settlement_units().into_values().flatten()).chain(heroes);
    Looks {
        defaults: game.default_favourites(),
        // None where nothing would show them.
        slots: button.map_or(0, |_| game.favourite_slots()),
        rows: game.favourite_rows(),
        kinds: (kinds.unwrap_or_default().split(','))
            .map(|k| Id::from(k.trim()))
            .filter(|k| !k.as_str().is_empty())
            .take(most.unwrap_or(usize::MAX))
            .collect(),
        role_rows: (button.and_then(|b| b.fields.number("lines"))).unwrap_or(1),
        glyphs: game.role_glyphs(),
        role_names: game.role_names(),
        empty: button.and_then(|b| b.fields.image("empty_role_texture")),
        icons: units
            .filter_map(|u| Some((u.clone(), icon(u.as_str())?)))
            .collect(),
        title: said("ui_tooltip_organization_title|s", "%s Company"),
        number: said("ui_tooltip_elements_number|d", "x%d"),
        reset: said("ui_game_confirm_reset_favorites", "Reset Favorites?"),
        save: said("hotkey_save_to_slot|s", "%s Save to Favorite"),
    }
}

/// The bar itself, on screen only while it's up.
#[derive(Component)]
#[require(Visibility::Hidden)]
pub(crate) struct Bar;

/// One of the pictures of the button in this slot: its unit's icon, or the
/// small one of this number.
#[derive(Component)]
#[require(ImageNode, Visibility::Hidden, Pickable::IGNORE)]
pub(crate) struct Picture {
    pub(crate) slot: usize,
    pub(crate) role: Option<usize>,
}

/// A picture as it's drawn: its path, the colour that fills its patches, if
/// one does, and whether it's greyed.
type Coloured = (String, Option<[u8; 3]>, bool);

/// The buttons' pictures drawn so far this match.
#[derive(Resource, Default)]
pub(crate) struct Drawings(HashMap<Coloured, Option<Handle<Image>>>);

impl Drawings {
    /// The picture at `path`, its patches filled with `colour` where it's
    /// given one, and greyed as the original greys a command if it's to be.
    pub(crate) fn get(
        &mut self,
        (game, formats): (&tgdata::GameData, bevy::image::CompressedImageFormats),
        images: &mut Assets<Image>,
        path: &str,
        colour: Option<[u8; 3]>,
        grey: bool,
    ) -> Option<Handle<Image>> {
        let drawn = self.0.entry((path.to_string(), colour, grey));
        let drawn = drawn.or_insert_with(|| {
            let mut image = crate::ui::read_image(game, path, formats)?;
            if let Some(colour) = colour {
                image = filled(&image, colour)?;
            }
            if grey {
                image = crate::hud::original::grey(&image)?;
            }
            Some(images.add(image))
        });
        drawn.clone()
    }
}

/// The colour that fills the patches of `player`'s units' icons.
pub(crate) fn patches(sim: &tgsim::World, player: Option<u32>) -> Option<[u8; 3]> {
    let player = player.and_then(|p| sim.sides.player(p))?;
    Some(player.rgb.map(|c| (c * 255.0).round() as u8))
}

/// Where a picture's alpha is low, `colour` in its place, the whole solid.
fn filled(image: &Image, colour: [u8; 3]) -> Option<Image> {
    let mut out = crate::ui::rgba8(image)?;
    for pixel in out.data.as_mut()?.as_chunks_mut::<4>().0 {
        let alpha = f32::from(pixel[3]) / 255.0;
        for (channel, colour) in pixel.iter_mut().zip(colour) {
            let mixed = f32::from(*channel) * alpha + f32::from(colour) * (1.0 - alpha);
            *channel = mixed.round() as u8;
        }
        pixel[3] = 255;
    }
    Some(out)
}

/// Puts the bar up or away, and each button's pictures on it. One with a
/// [`Shade`] is dimmed by that where it isn't offered, and one without is
/// greyed as the original greys a command.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(crate) fn show(
    shown: Res<Shown>,
    looks: Option<Res<Looks>>,
    loaded: Res<Loaded>,
    (sim, local): (Res<crate::Sim>, Res<crate::Local>),
    formats: Res<bevy::image::CompressedImageFormatSupport>,
    mut images: ResMut<Assets<Image>>,
    mut drawings: ResMut<Drawings>,
    mut bars: Query<&mut Visibility, (With<Bar>, Without<Picture>)>,
    mut pictures: Query<(
        &Picture,
        &mut ImageNode,
        &mut Visibility,
        Option<&mut Shade>,
    )>,
) {
    for mut bar in &mut bars {
        bar.set_if_neq(crate::ui::visible(shown.favourites.is_some()));
    }
    let (Some(looks), true) = (looks, shown.favourites.is_some()) else {
        return;
    };
    let colour = patches(&sim.0, local.0);
    for (picture, mut image, mut visibility, shade) in &mut pictures {
        let favourite = shown.favourite(picture.slot);
        let path = match (picture.role, favourite) {
            (None, favourite) => favourite.and_then(|f| f.icon.as_ref()),
            (Some(n), Some(favourite)) => favourite.roles.get(n).and_then(Option::as_ref),
            (Some(_), None) => looks.empty.as_ref(),
        };
        let offered = favourite.is_none_or(Favourite::offered);
        let handle = path.and_then(|path| {
            let colour = colour.filter(|_| picture.role.is_none());
            let grey = !offered && shade.is_none();
            let from = (&*loaded.game, formats.0);
            drawings.get(from, &mut images, path, colour, grey)
        });
        visibility.set_if_neq(crate::ui::visible(handle.is_some()));
        if let Some(handle) = handle
            && image.image != handle
        {
            image.image = handle;
        }
        if let Some(mut shade) = shade {
            shade.set_if_neq(match offered {
                true => Shade::Full,
                false => Shade::Dimmed,
            });
        }
    }
}

/// The bar's button for the favourite in this slot, of either interface.
#[derive(Component)]
pub(crate) struct FavouriteButton(pub(crate) usize);

/// What pressing the button in `slot` asks for.
pub(crate) fn asks(slot: usize) -> String {
    format!("{RECRUIT} {slot}")
}

/// What keeping the company editor's design in `slot` is asked by.
pub(crate) fn saves_in(slot: usize) -> String {
    format!("{SAVE} {slot}")
}

/// What a right click on the button in `slot` asks for.
pub(crate) fn edits(slot: usize) -> String {
    format!("{EDIT} {slot}")
}

/// Whether `action`, a key's, keeps the company editor's design.
pub(crate) fn saves(action: &str) -> bool {
    action.split(' ').next() == Some(SAVE)
}

/// Whether `action`, a key's, recruits a favourite.
pub(crate) fn recruits(action: &str) -> bool {
    action.split(' ').next() == Some(RECRUIT)
}

/// The bar, whose controls are its slots.
#[derive(Component)]
pub(crate) struct FavouriteControls;

/// The control for the favourite in this slot, whatever that is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct FavouriteSlot(usize);

/// Describes the controls of as many `slots`, on `component`.
pub(crate) fn describe(commands: &mut Commands, component: Entity, slots: usize) {
    for slot in 0..slots {
        let control = (Control::new(empty(slot), ""), ControlOf(component));
        commands.spawn((control, FavouriteSlot(slot), Asks::new(asks(slot))));
    }
}

/// What scripts call `slot` while there's nothing in it.
fn empty(slot: usize) -> String {
    format!("favorite.{}", slot + 1)
}

/// Keeps each control as what's in its slot, and saying why using it would
/// do nothing.
pub(crate) fn offer(
    mut commands: Commands,
    shown: Res<Shown>,
    looks: Res<crate::actions::Looks>,
    editor: Res<crate::company_editor::Editor>,
    mut controls: Query<(Entity, &FavouriteSlot, &mut Control, Option<&Dimmed>)>,
) {
    if shown.favourites.is_none() {
        return;
    }
    let mut whys = crate::actions::favourite_whys(&shown, &looks, editor.0.is_some());
    for (entity, &FavouriteSlot(slot), mut control, dimmed) in &mut controls {
        control.set_if_neq(match shown.favourite(slot) {
            Some(f) => Control::new(&f.called, &f.title),
            None => Control::new(empty(slot), ""),
        });
        let why = whys.get_mut(slot).and_then(Option::take);
        Dimmed::keep(&mut commands.entity(entity), dimmed, why);
    }
}

/// Has `button`, being spawned, draw the control for the favourite in
/// `slot`, and use it when pressed with the left mouse button.
pub(crate) fn draws(button: &mut EntityCommands, slot: usize) {
    let pressed = (bevy::ui_widgets::Button, LeftOnly, FavouriteButton(slot));
    crate::drawn::draws_the(button.insert(pressed), FavouriteSlot(slot));
}

/// Has the bar's buttons sound when pressed only while a press can do
/// something.
pub(crate) fn sound(
    shown: Res<Shown>,
    buttons: Query<(Entity, &FavouriteButton, Has<crate::ui::Click>)>,
    mut commands: Commands,
) {
    for (entity, button, clicks) in &buttons {
        let offered = shown.favourite(button.0).is_some_and(Favourite::offered);
        match (offered, clicks) {
            (true, false) => {
                _ = (commands.entity(entity)).try_insert(crate::ui::Click::COMMAND);
            }
            (false, true) => {
                _ = commands.entity(entity).try_remove::<crate::ui::Click>();
            }
            _ => {}
        }
    }
}

/// The slot of the bar's button under the cursor.
pub(crate) fn hovered(buttons: &Query<(&FavouriteButton, &Hovered)>) -> Option<usize> {
    (buttons.iter())
        .find(|(_, hovered)| hovered.get())
        .map(|(button, _)| button.0)
}

/// `design` as it comes back once it's been kept.
#[cfg(test)]
pub(crate) fn kept_and_read(sim: &tgsim::World, design: &Design) -> Option<Design> {
    Saved::of(design)?.design(sim)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_players_colour_fills_an_icons_patches() {
        let size = UVec2::new(3, 1);
        let data = vec![200, 100, 0, 255, 200, 100, 0, 0, 200, 100, 0, 51];
        let format = tgrender::textures::rgba8_format(true);
        let icon = tgrender::textures::image_2d(size, 1, data, format);
        let filled = filled(&icon, [0, 0, 250]).unwrap();
        let expect = [200, 100, 0, 255, 0, 0, 250, 255, 40, 20, 200, 255];
        assert_eq!(filled.data.unwrap(), expect);
    }

    fn saved(template: &str) -> Saved {
        Saved {
            template: template.into(),
            units: [("1".to_string(), "cleric".to_string())].into(),
        }
    }

    fn slots(templates: &[&str]) -> Slots {
        let kept = templates.iter().enumerate();
        kept.map(|(i, t)| (i.to_string(), saved(t))).collect()
    }

    fn of(settlements: &[(&str, Slots)]) -> Favourites {
        let kept = settlements.iter();
        Favourites(kept.map(|(s, f)| (s.to_string(), f.clone())).collect())
    }

    #[test]
    fn a_settlement_types_favourites_are_kept_whole() {
        let was = of(&[("human", slots(&["a", "b"])), ("drauga", slots(&["c"]))]);
        let mut kept = was.clone();
        // One emptied goes, and the other type's stay.
        let now = of(&[("human", slots(&["a"]))]);
        assert!(kept.note(&was, &now));
        assert_eq!(kept.0["human"], slots(&["a"]));
        assert_eq!(kept.0["drauga"], slots(&["c"]));
        assert!(!kept.note(&now, &now));
    }

    #[test]
    fn a_slots_control_is_called_what_is_in_it_and_says_why_it_does_nothing() {
        use crate::components;
        let favourite = |offered| Favourite {
            design: Design::default(),
            called: "action.recruit.guard".into(),
            title: "Guard Company".into(),
            icon: None,
            roles: Vec::new(),
            lacks: Lacking::default(),
            lines: vec![Line {
                offered,
                ..Line::new("Guard".into(), None)
            }],
        };
        let shown = |favourites| Shown {
            commanded: true,
            favourites: Some(favourites),
        };
        let mut app = App::new();
        app.insert_resource(shown(vec![Some(favourite(true)), None]))
            .init_resource::<crate::actions::Looks>()
            .init_resource::<crate::company_editor::Editor>()
            .add_systems(Update, offer);
        let bar = app.world_mut().spawn(Node::default()).id();
        describe(&mut app.world_mut().commands(), bar, 2);
        app.world_mut().flush();
        let listed = |app: &mut App| {
            app.update();
            let listed = components::list(app.world_mut()).into_iter();
            listed
                .map(|c| (c.id, c.words, c.dimmed.is_some()))
                .collect::<Vec<_>>()
        };
        let is = |id: &str, words: &str, dimmed| (id.to_string(), words.to_string(), dimmed);
        let empty = is("favorite.2", "", true);
        let guard = |dimmed| is("action.recruit.guard", "Guard Company", dimmed);
        assert_eq!(listed(&mut app), [guard(false), empty.clone()]);
        app.insert_resource(shown(vec![Some(favourite(false)), None]));
        assert_eq!(listed(&mut app), [guard(true), empty]);
        // Any slot can be loaded or kept in while a company's designed.
        app.insert_resource(crate::company_editor::paging(&[]));
        assert_eq!(
            listed(&mut app),
            [guard(false), is("favorite.2", "", false)]
        );
    }

    #[test]
    fn favourites_read_back_as_written() {
        let kept = of(&[("human", slots(&["a", "b"])), ("drauga", Slots::new())]);
        let text = toml::to_string(&kept).unwrap();
        assert_eq!(toml::from_str::<Favourites>(&text).unwrap(), kept, "{text}");
    }

    #[test]
    fn a_reset_puts_back_only_that_settlement_types_defaults() {
        let looks = Looks {
            defaults: [("human".into(), vec!["x".into(), "y".into(), "z".into()])].into(),
            slots: 2,
            ..default()
        };
        let mut kept = of(&[("human", slots(&["a"])), ("drauga", slots(&["c"]))]);
        kept.reset(&looks, &"human".into());
        let templates: Vec<_> = kept.0["human"].values().map(|s| &s.template).collect();
        assert_eq!(templates, ["x", "y"]);
        assert_eq!(kept.0["drauga"], slots(&["c"]));
    }

    #[test]
    fn each_corner_shows_what_the_unit_in_its_slot_does() {
        let looks = Looks {
            kinds: ["flank", "flank", "support", "support"]
                .map(Id::from)
                .into(),
            role_rows: 2,
            empty: Some("empty".into()),
            ..default()
        };
        let units = |units: &[&str]| -> Vec<Option<Id>> {
            let units = units.iter().map(|u| (!u.is_empty()).then(|| Id::from(*u)));
            units.collect()
        };
        let shown = |kinds: &[&str], of: &[&str]| -> Vec<String> {
            let kinds: Vec<Id> = kinds.iter().map(|k| Id::from(*k)).collect();
            let roles = roles(&looks, &kinds, &units(of), |u| Some(format!("{u}.png")));
            roles.into_iter().flatten().collect()
        };
        // The only flank fills both its corners, and the front and captain
        // have none.
        assert_eq!(
            shown(
                &["front", "flank", "support", "support", "captain"],
                &["bow", "horse", "", "monk", "lord"]
            ),
            ["horse.png", "horse.png", "empty", "monk.png"]
        );
        assert_eq!(
            shown(&["front", "flank", "flank"], &["bow", "horse", ""]),
            ["horse.png", "empty", "empty", "empty"]
        );
        assert_eq!(looks.corner(1), ([1, 0], [2, 2]));
        assert_eq!(looks.corner(2), ([0, 1], [2, 2]));
    }

    /// Runs with the game in `K2_INSTALL`; without it, it passes having
    /// checked nothing.
    #[test]
    fn a_settlements_bar_shows_what_is_kept_that_it_can_have() {
        let Some(install) = std::env::var_os("K2_INSTALL") else {
            eprintln!("skipped: set K2_INSTALL");
            return;
        };
        let mut game = tgdata::GameData::open(std::path::Path::new(&install)).unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        for depot in ["k2", "common"] {
            game.add_depot(&data.join(depot)).unwrap();
        }
        let setup = tghost::Setup {
            map: game.find_map("(1v1)Battleground").unwrap(),
            ..default()
        };
        let started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
        let w = &started.world;
        let kind = Id::from("undead_settlement");
        let settlement = (w.settlements.iter())
            .position(|s| s.template == kind && s.owner != 0)
            .unwrap();
        let (owner, centre) = (
            w.settlements[settlement].owner,
            w.centre_of(settlement).unwrap(),
        );
        let looks = read(&game, |unit| Some(unit.to_string()));
        let bar = |kept: &Favourites| {
            bar(w, &looks, &HashMap::new(), kept, centre, owner).expect("a bar")
        };
        // The defaults, until there are some kept.
        let mut kept = Favourites::default();
        let shown = bar(&kept);
        assert_eq!(shown.len(), 20);
        assert_eq!(shown.iter().flatten().count(), looks.defaults[&kind].len());
        assert!(shown.iter().flatten().any(Favourite::offered));
        let design = |template: &str, units: &[(&str, &str)]| Saved {
            template: template.into(),
            units: (units.iter())
                .map(|(slot, unit)| (slot.to_string(), unit.to_string()))
                .collect(),
        };
        let slots = [
            design("company_ghoul", &[("1", "ghoul")]),
            design("company_ghoul", &[("2", "lich")]),
            // Not a flanker, not a unit, not a template and not a slot.
            design("company_zombie", &[("1", "lich")]),
            design("company_zombie", &[("1", "nosuch")]),
            design("nosuch", &[]),
            design("company_zombie", &[("9", "ghoul")]),
        ];
        let slots = slots.into_iter().enumerate();
        let slots = slots.map(|(i, s)| (i.to_string(), s)).collect();
        kept.0.insert(kind.to_string(), slots);
        let shown = bar(&kept);
        assert_eq!(shown.iter().flatten().count(), 2);
        let [Some(flanked), Some(supported)] = &shown[..2] else {
            panic!("{shown:?}");
        };
        assert!(flanked.offered());
        assert_eq!(flanked.icon.as_deref(), Some("ghoul"));
        assert_eq!(flanked.roles[0], flanked.roles[1]);
        assert_ne!(flanked.roles[0], looks.empty);
        assert_eq!(
            flanked.roles[2..],
            [looks.empty.clone(), looks.empty.clone()]
        );
        assert_eq!(flanked.called, "action.recruit.company-ghoul");
        // One with a unit it can't have yet is told apart, and says which.
        assert!(!supported.offered());
        assert_eq!(supported.called, "action.recruit.company-ghoul-2");
        let lines = supported.lines.iter();
        let lines: Vec<_> = lines
            .map(|l| (l.name.as_str(), l.number.as_deref(), l.offered))
            .collect();
        assert_eq!(
            lines[..2],
            [("ghoul", Some("x4"), true), ("lich", None, false)]
        );
    }
}
