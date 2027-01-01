//! The original's interface: its in-match panels, drawn from its layouts
//! (see [`data::widgets`]), over a view of their 4:3 shape. They're
//! their pictures as they look at rest, the command grid's buttons, which
//! show what [`Actions`] holds and ask for
//! their widget by name when pressed, other buttons that ask for what
//! their keys do, such as pausing, the resource bars, the object display,
//! and the one pane every tooltip is said in. What they show is shared
//! with ours; only the drawing is their own.

use std::collections::HashMap;

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{Hdr, Viewport};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use data::widgets::{Bounds, InterfaceFlags, RESTING, Rect, SCREEN, ViewElement, Widget};
use render::textures;

use bevy::picking::hover::Hovered;
use bevy::ui_widgets::Button;
use bevy::window::PrimaryWindow;

mod abilities;
mod bars;
mod chat;
mod company_editor;
mod confirm;
mod connection;
mod experience;
mod favourites;
mod file_dialog;
mod game_menu;
mod groups;
pub(crate) mod laid;
pub(crate) mod lettering;
pub(crate) mod list_box;
pub(crate) mod map_dialog;
mod messages;
mod object;
mod objectives;
mod politics;
mod resign;
mod settlements;
mod shortage;
mod technologies;
mod times;
mod tips;
pub(crate) mod widgets;
mod windows;
pub(super) mod wrapping;

use lettering::LayoutScale;
pub(crate) use object::{Cards, fill_bars};

use super::controls::{HudControl, draws};
use super::{Hud, InMatch};
use crate::actions::{Actions, COLUMNS, ROWS, Slot};
use crate::displays::Panel;
use crate::idle::Idle;
use crate::intent::Asks;
use crate::ui::{Blocks, Chosen};
use crate::{Loaded, Local, Sim};

/// While a match is played with the original's interface.
pub(crate) const DRAWN: InMatch = InMatch(Hud::Original);

pub struct OriginalHudPlugin;

impl Plugin for OriginalHudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            OnEnter(DRAWN),
            (
                spawn,
                spawn_overlay,
                place_log.after(spawn),
                objectives::spawn.after(spawn),
                technologies::spawn.after(spawn),
                settlements::spawn.after(spawn),
                messages::spawn.after(spawn),
                chat::spawn.after(spawn),
                confirm::read,
                game_menu::read,
                resign::read,
                company_editor::read,
                // What either interface drew before is drawn again in ours.
                crate::confirm::redraw,
                crate::pause::redraw,
                crate::drawn::redraw::<crate::connection::Shown>,
                crate::saves::redraw,
                connection::read,
                grey_icons,
                crate::object_display::redraw,
            ),
        )
        .add_systems(
            OnExit(DRAWN),
            (
                leave,
                objectives::leave,
                technologies::leave,
                settlements::leave,
                confirm::leave,
                game_menu::leave,
                resign::leave,
                company_editor::leave,
                crate::confirm::redraw,
                crate::pause::redraw,
                crate::drawn::redraw::<crate::connection::Shown>,
                crate::saves::redraw,
                connection::leave,
                chat::leave,
            ),
        )
        .add_systems(OnExit(crate::Screen::Match), |mut commands: Commands| {
            commands.remove_resource::<Greyed>();
        })
        .add_systems(
            PostUpdate,
            (
                match_textures,
                (
                    (resign::draw.run_if(resource_exists::<resign::Look>)),
                    (confirm::draw.run_if(resource_exists::<confirm::Look>))
                        .before(crate::confirm::Draw),
                    (game_menu::draw.run_if(resource_exists::<game_menu::Look>))
                        .before(crate::pause::Draw),
                    (file_dialog::draw.run_if(resource_exists::<crate::saves::Dialog>))
                        .before(crate::saves::Draw),
                    fit_view,
                    messages::letter,
                    lettering::scale,
                    laid::lay,
                    lettering::share_face,
                )
                    .chain()
                    .before(bevy::camera::CameraUpdateSystems)
                    .before(bevy::ui::UiSystems::Prepare),
            )
                .run_if(in_state(DRAWN)),
        )
        .add_systems(
            Update,
            (
                (
                    object::lay_out.in_set(super::LayOut),
                    (object::fill_bars, object::economy),
                )
                    .chain(),
                (
                    (select_toggles, show_pressables).chain(),
                    (abilities::refresh, abilities::show).chain(),
                    abilities::open,
                    abilities::fill,
                    (groups::open, groups::show),
                    experience::refresh,
                    shortage::show,
                    (crate::favourites::show, favourites::show, favourites::flash),
                    (company_editor::frame, company_editor::fill)
                        .chain()
                        .before(tips::show)
                        .run_if(resource_exists::<company_editor::Look>),
                    crate::idle::show,
                    times::show,
                    politics::show,
                    settlements::draw
                        .before(object::economy)
                        .run_if(resource_exists::<settlements::Look>),
                    (show_grid, tips::show).chain(),
                    bars::slide,
                    objectives::draw
                        .after(crate::objectives::refresh)
                        .run_if(resource_exists::<objectives::Lines>),
                    technologies::draw
                        .after(crate::technologies::refresh)
                        .run_if(resource_exists::<technologies::Lines>)
                        .run_if(resource_exists::<crate::technologies::Listed>),
                    (
                        chat::show,
                        chat::list.run_if(resource_exists::<crate::Orders>),
                    )
                        .after(crate::chat::tell),
                    file_dialog::fill_preview
                        .run_if(resource_exists_and_changed::<crate::saves::Dialog>),
                    (
                        laid::show_buttons,
                        laid::push,
                        (laid::whole_rows, laid::show_bars).chain(),
                        laid::let_go,
                        widgets::slide,
                        widgets::light.after(chat::show),
                    ),
                )
                    .in_set(super::Draw),
            )
                .run_if(in_state(DRAWN)),
        )
        .add_systems(
            Update,
            connection::draw
                .after(crate::connection::LayOut)
                .before(crate::connection::Draw)
                .run_if(in_state(DRAWN))
                .run_if(resource_exists::<connection::Look>)
                .run_if(resource_exists::<crate::Orders>),
        );
    }
}

/// The message log's place in the layouts, and the floaters it goes beside
/// and under where they don't give it one.
const LOG: &str = "GameMessageLog";
const LOG_LEFT_OF: &str = "FactionAbilitiesFloater";
const LOG_UNDER: &str = groups::FLOATER;

/// Where on the layouts' screen the message log goes, and how wide it is.
#[derive(Resource)]
struct LogAt {
    at: Vec2,
    width: f32,
}

/// Puts the on-screen message log in the [`Frame`]'s top left corner, clear
/// of the floaters there, over the map's view rather than beside it.
fn place_log(
    mut commands: Commands,
    at: Option<Res<LogAt>>,
    frames: Query<Entity, With<Frame>>,
    mut logs: Query<(Entity, &mut Node), With<crate::messages::LogBox>>,
) {
    let (Ok(frame), Some(at)) = (frames.single(), at) else {
        return;
    };
    for (log, mut node) in &mut logs {
        node.left = Val::Percent(100.0 * at.at.x / SCREEN[0]);
        node.top = Val::Percent(100.0 * at.at.y / SCREEN[1]);
        node.width = Val::Percent(100.0 * at.width / SCREEN[0]);
        let gap = lettering::Measured {
            row_gap: Some(crate::messages::LINE_GAP),
            ..default()
        };
        // Its lines are drawn again, for `messages::letter` to letter.
        let look = messages::LogLetters::on_screen();
        commands.entity(log).insert((gap, look)).despawn_children();
        commands.entity(frame).add_child(log);
    }
}

/// Takes down what [`spawn`] put up, leaving the message log for the
/// interface put up next to place, and gives the map's view back the whole
/// window.
fn leave(
    mut commands: Commands,
    frames: Query<Entity, With<Frame>>,
    mut logs: Query<(Entity, &mut Node), With<crate::messages::LogBox>>,
    mut cameras: Query<&mut Camera, With<render::camera::RtsCamera>>,
) {
    for (log, mut node) in &mut logs {
        // Taken out before the frame goes, as it would go with it, and its
        // lines drawn again in the next interface's look.
        *node = crate::messages::log_node();
        (commands.entity(log))
            .try_remove::<(ChildOf, lettering::Measured, messages::LogLetters)>()
            .despawn_children();
    }
    for frame in &frames {
        commands.entity(frame).try_despawn();
    }
    for mut camera in &mut cameras {
        camera.viewport = None;
    }
    commands.remove_resource::<LogAt>();
    commands.remove_resource::<lettering::Letters>();
    commands.remove_resource::<object::Layout>();
    commands.remove_resource::<LayoutScale>();
}

/// Spawns the camera the interface is drawn by over the whole window, as
/// that drawn by the map's camera would be cut to its view by [`fit_view`].
pub fn spawn_overlay(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        // Its finishing pass runs over the map's picture too, which the
        // map's camera leaves as it is.
        Tonemapping::None,
        DebandDither::Disabled,
        // The interface is drawn whatever its layers, while the map's things
        // would all count as seen by it, and be animated wherever they are.
        RenderLayers::none(),
        Overlay,
        DespawnOnExit(DRAWN),
    ));
}

/// The camera [`spawn_overlay`] spawns.
#[derive(Component)]
pub struct Overlay;

/// Has the [`Overlay`] take the map camera's MSAA and HDR: drawing over what
/// that camera drew needs the same kind of texture, as with another the two
/// draw to different textures and the overlay's shows what's stale.
pub fn match_textures(
    mut commands: Commands,
    map: Query<(&Msaa, Has<Hdr>), With<render::camera::RtsCamera>>,
    mut overlays: Query<(Entity, &mut Msaa, Has<Hdr>), OverlayOnly>,
) {
    let Ok((&msaa, hdr)) = map.single() else {
        return;
    };
    for (overlay, mut samples, has_hdr) in &mut overlays {
        samples.set_if_neq(msaa);
        match (hdr, has_hdr) {
            (true, false) => _ = commands.entity(overlay).insert(Hdr),
            (false, true) => _ = commands.entity(overlay).remove::<Hdr>(),
            _ => {}
        }
    }
}

type OverlayOnly = (With<Overlay>, Without<render::camera::RtsCamera>);

/// The layouts' screen, which [`fit_view`] fits the map's view to.
#[derive(Component)]
pub struct Frame;

/// What [`fit_view`] fits to the layouts' screen: the [`Frame`], and
/// windows drawn on a [`Stage`](laid::Stage) of their own.
type Fitted = Or<(With<Frame>, With<laid::Stage>)>;

/// Fits the map's view, and the [`Frame`] and windows over it, to the largest
/// rectangle of the layouts' shape centred in what's drawn to, black
/// beside it: the panels' pictures only line up at that shape, and the map
/// shows within them and nowhere else.
pub fn fit_view(
    mut cameras: Query<&mut Camera, With<render::camera::RtsCamera>>,
    mut frames: Query<&mut Node, Fitted>,
    windows: Query<&Window, With<PrimaryWindow>>,
    shot: Option<Res<render::shot::Frame>>,
    ui: Res<UiScale>,
    mut layout: ResMut<LayoutScale>,
) {
    // The camera doesn't know what it draws to in a match's first frame,
    // which the loading screen is still up in: the window, or without one a
    // screenshot's image.
    let drawn_to = || match windows.single() {
        Ok(window) => (window.physical_size(), window.scale_factor()),
        Err(_) => (shot.as_ref().map_or(render::shot::SIZE, |f| f.0), 1.0),
    };
    for mut camera in &mut cameras {
        let known = (camera.physical_target_size()).zip(camera.target_scaling_factor());
        let (size, scale) = known.unwrap_or_else(drawn_to);
        let (at, size) = fit(size);
        layout.set_if_neq(LayoutScale::of(size.y as f32 / scale / ui.0, size.y as f32));
        let now = (camera.viewport.as_ref()).map(|v| (v.physical_position, v.physical_size));
        if now != Some((at, size)) {
            camera.viewport = Some(Viewport {
                physical_position: at,
                physical_size: size,
                ..default()
            });
        }
        for mut node in &mut frames {
            let mut placed = node.clone();
            crate::ui_scale::place_on_map(
                &mut placed,
                at.as_vec2() / scale,
                size.as_vec2() / scale,
                &ui,
            );
            node.set_if_neq(placed);
        }
    }
}

/// How many of the interface's pixels a pixel of the layouts' screen is,
/// drawn as [`fit_view`] fits it within a window `size` across, in logical
/// pixels.
pub fn layout_scale(size: Vec2) -> f32 {
    size.y.min(size.x * SCREEN[1] / SCREEN[0]) / SCREEN[1]
}

/// The corner and size of the largest rectangle of the layouts' shape
/// centred in `size`.
pub(crate) fn fit(size: UVec2) -> (UVec2, UVec2) {
    let shape = SCREEN[0] / SCREEN[1];
    let width = ((size.y as f32 * shape).round() as u32).min(size.x);
    let height = ((width as f32 / shape).round() as u32).min(size.y);
    let fitted = UVec2::new(width, height);
    ((size - fitted) / 2, fitted)
}

/// The panel the parts of the screen's lower edge are placed within.
const CONTROL_PANEL: &str = "ControlPanel";

/// The panels placed within the control panel, in the order they're drawn:
/// those before its own buttons, and those after.
const UNDER_BUTTONS: [&str; 2] = [OBJECT_DISPLAY, "ActionButtons"];

/// The panel showing what's selected: with nothing selected, only its own
/// pictures, as its parts show the selection.
const OBJECT_DISPLAY: &str = "ObjectDisplay";
/// The panel the minimap's drawn in, over the rest of the control panel.
const MINIMAP: &str = "GameMiniMap";

/// The match layer's own part that's on screen from the start, and the
/// panels placed against the whole screen that are, with the flag each
/// needs, if any.
const ON_GAME: &str = "ControlPanelTop";
const GAME: &str = "Game";
type Flag = fn(&InterfaceFlags) -> bool;
const ON_SCREEN: [(&str, Option<Flag>); 4] = [
    (groups::FLOATER, None),
    ("FactionAbilitiesFloater", None),
    ("FactionExperience", Some(|f| f.faction_experience)),
    ("RecruitItemFloater", Some(|f| f.recruit_item_floater)),
];

/// The control panel's own parts that only some games have, with the flag
/// each needs.
const OPTIONAL: [(&str, Flag); 2] = [
    ("SidePanelTabs", |f| f.side_panel),
    ("ButtonPause", |f| f.pause_button),
];

/// A button whose pictures are the states it's held in.
struct Press {
    does: Does,
    click: crate::ui::Click,
    /// Whether it stays on while what it's for is, rather than only being
    /// pushed.
    stays: bool,
}

/// The kind of a widget that stays on while what it's for is, which one
/// game can have where another has a button that's only pushed.
const TOGGLE: &str = "TOGGLE_BUTTON";

/// What a [`Press`] is for.
#[derive(Clone, Copy)]
enum Does {
    /// One of the controls both interfaces share.
    Uses(HudControl),
    /// Opens or closes a part of this interface.
    Opens(Opens),
}

/// A part of this interface that a button opens and closes, whose button
/// is on while it's open.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Opens {
    GroupStrip,
    AbilityColumn,
}

impl Opens {
    /// What asks for it, and what its button's
    /// [`called`](crate::ui::called).
    const fn names(self) -> (&'static str, &'static str) {
        match self {
            Opens::GroupStrip => (crate::control_groups::TOGGLE_STRIP, "groups.toggle"),
            Opens::AbilityColumn => (crate::special_ops::TOGGLE_COLUMN, "special_ops.toggle"),
        }
    }
}

impl Press {
    /// A button pushed to use `control`.
    const fn push(control: HudControl) -> Press {
        Press {
            does: Does::Uses(control),
            click: crate::ui::Click::PUSH,
            stays: false,
        }
    }

    /// A button that stays on while what `does` is.
    const fn toggle(does: Does) -> Press {
        Press {
            does,
            click: crate::ui::Click::TOGGLE,
            stays: true,
        }
    }

    fn asks(&self) -> String {
        match self.does {
            Does::Uses(control) => control.asks(),
            Does::Opens(part) => part.names().0.into(),
        }
    }

    /// The idle button's, if it's one.
    fn idle(&self) -> Option<Idle> {
        match self.does {
            Does::Uses(HudControl::Idle(idle)) => Some(idle),
            _ => None,
        }
    }

    /// Whether it's the control panel's `widget`.
    fn is(&self, widget: &str) -> bool {
        match self.does {
            Does::Uses(control) => control.widget().is_some_and(|w| w == widget),
            Does::Opens(_) => false,
        }
    }
}

/// The idle buttons, each in the panel its [`Idle`] names.
static IDLE: [Press; 2] = [
    Press::push(HudControl::Idle(Idle::ALL[0])),
    Press::push(HudControl::Idle(Idle::ALL[1])),
];

static PRESSABLE: [Press; 11] = [
    Press::push(HudControl::Menu),
    Press::toggle(Does::Uses(HudControl::Pause)),
    Press::toggle(Does::Uses(HudControl::SupplyBorder)),
    Press::toggle(Does::Uses(HudControl::Chat)),
    Press::push(HudControl::Slower),
    Press::push(HudControl::Faster),
    Press::push(HudControl::Panel(Panel::Objectives)),
    Press::push(HudControl::Panel(Panel::Technologies)),
    Press::push(HudControl::Panel(Panel::MessageLog)),
    Press::toggle(Does::Uses(HudControl::Panel(Panel::Politics))),
    Press::toggle(Does::Uses(HudControl::Panel(Panel::Settlements))),
];

/// The widgets the interface repeats once for each entry a panel lists,
/// such as a group or a command: templates, not shown themselves, and
/// with nothing listed at rest.
const ENTRIES: [&str; 4] = [
    "Item",
    "GroupButton",
    crate::actions::WIDGET,
    abilities::ENTRY,
];

/// The command grid.
const GRID: &str = "ActionButtons";
/// The part of a grid button its command's icon is drawn in.
const GRID_ICON: &str = "ActionButtonsButtonDecal";
/// The fields giving how far in from each edge of a grid button its icon
/// is drawn, normally and while it's held down.
const ICON_INSET: &str = "action_button_unpressed_client_";
const ICON_INSET_PRESSED: &str = "action_button_pressed_client_";

/// One step from the screen to a picture: into a child's bounds, cut to
/// what they're in or not, or moved by an offset.
#[derive(Clone, Copy)]
enum Step {
    Into(Bounds),
    Uncut(Bounds),
    By([f32; 2]),
}

/// Draws the original's panels, in the skin of the player's nation.
#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    loaded: Res<Loaded>,
    sim: Res<Sim>,
    local: Res<Local>,
    bindings: Res<crate::keys::Bindings>,
    mut images: ResMut<Assets<Image>>,
    mut faces: ResMut<Assets<bevy::text::Font>>,
    formats: Res<CompressedImageFormatSupport>,
    minimap: Res<crate::minimap::Minimap>,
    (operations, designs): (
        Option<Res<crate::special_ops::Panel>>,
        Option<Res<crate::favourites::Looks>>,
    ),
    displays: Res<crate::displays::Displays>,
) {
    let game = &loaded.game;
    let politics_open = displays.is_open(crate::displays::Panel::Politics);
    let skin = skin(game, &sim, &local);
    let widgets = game.game_widgets();
    let named = |name: &str| (widgets.iter()).find(|w| w.name == name);
    let mut column = None;
    let mut strip = None;
    let mut experience = None;
    let mut drawer = Drawer {
        pictures: Pictures::new(game, skin.as_ref(), &mut images, formats.0),
        flags: game.interface_flags(),
        drawn: Vec::new(),
        pressables: Vec::new(),
    };
    let mut grid = None;
    let mut letters = lettering::Letters::default();
    let mut object = None;
    let mut favourites = None;
    // Where the minimap's drawn, and its panel's pictures over it.
    let mut minimap_at = None;
    if let Some(top) = named(GAME).and_then(|g| g.find(ON_GAME)) {
        drawer.widget(top, &[]);
    }
    if let Some(panel) = named(CONTROL_PANEL)
        && let Some(chain) = drawer.own(panel, &[])
    {
        for name in UNDER_BUTTONS {
            match named(name) {
                Some(w) if name == OBJECT_DISPLAY => {
                    if let Some(within) = drawer.own(w, &chain) {
                        let fonts = (&mut letters, &mut *faces);
                        let at = reach(&within);
                        object = Some(object::Layout::read(w, at, &mut drawer.pictures, fonts));
                    }
                }
                Some(w) if name == GRID => {
                    if let Some(within) = drawer.own(w, &chain) {
                        for child in &w.children {
                            drawer.widget(child, &within);
                        }
                        grid = w.find(crate::actions::WIDGET).map(|b| (reach(&within), b));
                    }
                }
                Some(w) => drawer.widget(w, &chain),
                None => {}
            }
        }
        favourites = (designs.as_deref().zip(named(crate::favourites::WIDGET)))
            .and_then(|(looks, w)| favourites::Built::new(w, &chain, looks, &mut drawer));
        for child in &panel.children {
            drawer.widget(child, &chain);
        }
        minimap_at = named(MINIMAP).and_then(|widget| {
            let within = drawer.own(widget, &chain)?;
            let under = drawer.drawn.len();
            for child in &widget.children {
                drawer.widget(child, &within);
            }
            Some((within, drawer.drawn.split_off(under)))
        });
    }
    for (name, flag) in ON_SCREEN {
        if flag.is_some_and(|f| !f(&drawer.flags)) {
            continue;
        }
        let Some(widget) = named(name) else {
            continue;
        };
        // A resource bar rests that far from its bounds until a preview
        // slides it there.
        let offset = (widget.fields.value("hidden_offset"))
            .and_then(point2)
            .map(Step::By);
        let Some(within) = drawer.own(widget, &Vec::from_iter(offset)) else {
            continue;
        };
        if name == groups::FLOATER {
            strip = Some(groups::build(widget, &within, &mut drawer));
            continue;
        }
        let panel = operations.as_deref();
        if name == abilities::FLOATER {
            column = Some(abilities::build(
                widget,
                &within,
                &mut drawer,
                panel,
                &bindings,
            ));
            continue;
        }
        for child in &widget.children {
            drawer.widget(child, &within);
        }
        if name == experience::WIDGET {
            let fonts = (&mut letters, &mut *faces);
            experience = experience::build(widget, &within, &mut drawer, panel, fonts);
        }
    }
    for press in &IDLE {
        let panel = press.idle().and_then(|idle| named(idle.widget()));
        if let Some(panel) = panel
            && let Some(within) = drawer.own(panel, &[])
        {
            for button in panel.children.iter().filter(|b| b.visible) {
                drawer.pressable(press, button, &within);
            }
        }
    }
    // The message log goes where the layouts put it, or failing that in the
    // corner between the floater along the top and the one down the left.
    let screen = Rect::SCREEN;
    let edge = |name: &str, of: fn(Rect) -> f32| named(name).map_or(0.0, |w| of(w.bounds(screen)));
    let log = named(LOG).map(|w| w.bounds(screen));
    commands.insert_resource(log.map_or_else(
        || LogAt {
            at: Vec2::new(
                edge(LOG_LEFT_OF, |at| at.right),
                edge(LOG_UNDER, |at| at.bottom),
            ),
            width: crate::messages::WIDTH,
        },
        |at| LogAt {
            at: Vec2::new(at.left, at.top),
            width: at.right - at.left,
        },
    ));
    let (short, key) = (short_colour(game), key_colour(game));
    let shortage = named(shortage::WIDGET).map(|w| shortage::build(w, &mut drawer));
    let politics = politics::build(&widgets, &mut drawer, (&mut letters, &mut *faces));
    let times: Vec<_> = (times::WIDGETS.iter())
        .filter_map(|&(name, which)| {
            let fonts = (&mut letters, &mut *faces);
            times::build(named(name)?, which, &mut drawer, fonts)
        })
        .collect();
    let cells = game.economy_bar();
    let impact = drawer.flags.economic_impact;
    let resource_bars: Vec<_> = (bars::BARS.iter())
        .filter(|name| **name != bars::BARS[0] || impact)
        .filter_map(|name| named(name))
        .map(|bar| drawer.bar(bar, &cells, (&mut letters, &mut faces)))
        .collect();
    let pane = tips::Built::new(
        &widgets,
        &mut drawer.pictures,
        (&mut letters, &mut faces),
        (key, short),
    );
    let buttons = grid.map(|(area, button)| grid_buttons(area, button, &mut drawer.pictures));
    let (drawn, pressables) = (drawer.drawn, drawer.pressables);
    let mut docked = None;
    // Where the original stretches it over a wider window instead.
    let frame = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
            Frame,
            GlobalZIndex(crate::ui::layer::HUD),
            Pickable::IGNORE,
        ))
        .with_children(|screen| {
            for (chain, image) in drawn {
                screen.spawn(picture(&chain, image));
            }
            // Over the panels' pictures, as what's selected shows on them.
            if object.is_some() {
                screen.spawn(object::Holder::bundle());
            }
            if let Some(favourites) = favourites {
                favourites.spawn(screen);
            }
            for bar in resource_bars {
                bar.spawn(screen, game, &letters, short);
            }
            for button in buttons.into_iter().flatten() {
                button.spawn(screen);
            }
            for button in pressables {
                button.spawn(screen, &bindings);
            }
            if let Some(column) = column {
                column.spawn(screen);
            }
            if let Some(strip) = strip {
                strip.spawn(screen);
            }
            if let Some(experience) = experience {
                experience.spawn(screen, &letters);
            }
            if let Some(shortage) = shortage {
                shortage.spawn(screen);
            }
            for label in times {
                label.spawn(screen, &letters);
            }
            if let Some(politics) = politics {
                politics.spawn(screen, politics_open);
            }
            if let Some((within, over)) = minimap_at {
                screen.spawn((placed(&within), minimap.view()));
                for (chain, image) in over {
                    screen.spawn(picture(&chain, image));
                }
            }
            docked = pane.map(|pane| pane.spawn(screen));
        })
        .id();
    // Every hint on the layouts' screen is said in the pane.
    if let Some(pane) = docked {
        commands.entity(frame).insert(crate::ui::Docks(pane));
    }
    // After the layouts' own, so as not to change which face stands in for
    // theirs the data doesn't hold.
    letters.read(game, &mut faces, lettering::PLAIN);
    commands.insert_resource(letters);
    if let Some(object) = object {
        commands.insert_resource(object);
    }
    commands.init_resource::<LayoutScale>();
}

/// One of the panels' pictures, given the steps from the screen to it.
fn picture(chain: &[Step], image: Handle<Image>) -> impl Bundle {
    (
        placed(chain),
        ImageNode::new(image).with_mode(NodeImageMode::Stretch),
        // Clicks on the panels aren't the map's.
        Blocks,
        RelativeCursorPosition::default(),
    )
}

/// The colour of what the player's short of or can't do.
fn short_colour(game: &data::GameData) -> Color {
    (game.invalid_colour()).map_or(Color::srgb(1.0, 0.0, 0.0), Color::srgb_from_array)
}

/// The colour of the key marked in a name.
fn key_colour(game: &data::GameData) -> Color {
    (game.highlight_colour()).map_or(Color::srgb(1.0, 1.0, 0.0), Color::srgb_from_array)
}

/// Where on the layouts' screen the steps from it lead.
fn reach(chain: &[Step]) -> Rect {
    chain.iter().fold(Rect::SCREEN, |within, step| match *step {
        Step::Into(b) => b.place(within),
        Step::Uncut(b) => b.uncut(within),
        Step::By([x, y]) => within.moved(x, y),
    })
}

/// A picture's node, given the steps from the screen to it.
fn placed(chain: &[Step]) -> Node {
    on_screen(reach(chain))
}

/// The node covering `at`, a rectangle of the layouts' screen.
pub(crate) fn on_screen(at: Rect) -> Node {
    placed_in(at, Rect::SCREEN)
}

/// The node covering `at`, a rectangle of the layouts' screen, within the
/// node covering `frame`, as shares of its size.
fn placed_in(at: Rect, frame: Rect) -> Node {
    // A frame with no size has nothing to be a share of.
    let share = |v: f32, of: f32| Val::Percent(100.0 * v / of.max(1.0));
    Node {
        position_type: PositionType::Absolute,
        left: share(at.left - frame.left, frame.width()),
        top: share(at.top - frame.top, frame.height()),
        width: share(at.width().max(0.0), frame.width()),
        height: share(at.height().max(0.0), frame.height()),
        ..default()
    }
}

/// The skin of the viewing player's nation, which the original's panels
/// are drawn in.
pub(crate) fn skin(game: &data::GameData, sim: &Sim, local: &Local) -> Option<data::Skin> {
    let nation = (local.0)
        .and_then(|p| sim.0.sides.player(p))
        .and_then(|p| p.nation.clone())?;
    let nations = game.nations();
    let nation = nations.into_iter().find(|n| n.id == nation.as_str())?;
    game.skin(&nation.skin)
}

/// Reads the group display's [`Cards`] from the original's layouts, for
/// an interface that embeds them without drawing the rest.
pub(crate) fn load_cards(
    mut commands: Commands,
    loaded: Res<Loaded>,
    sim: Res<Sim>,
    local: Res<Local>,
    mut images: ResMut<Assets<Image>>,
    mut faces: ResMut<Assets<bevy::text::Font>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    let game = &loaded.game;
    let skin = skin(game, &sim, &local);
    let widgets = game.game_widgets();
    let named = |name: &str| (widgets.iter()).find(|w| w.name == name);
    let Some(display) = named(OBJECT_DISPLAY) else {
        return;
    };
    let mut pictures = Pictures::new(game, skin.as_ref(), &mut images, formats.0);
    let mut letters = lettering::Letters::default();
    let at = display.bounds(Rect::SCREEN);
    let layout = object::Layout::read(display, at, &mut pictures, (&mut letters, &mut faces));
    commands.insert_resource(Cards { layout, letters });
}

/// Takes down what [`load_cards`] read.
pub(crate) fn unload_cards(mut commands: Commands) {
    commands.remove_resource::<Cards>();
}

/// The pictures read so far, by archive path. They're decoded afresh for
/// each reading of the layouts rather than shared in the
/// [`ImageCache`](crate::ui::ImageCache), as their pixels are read to cut
/// and grey them, which a picture loses once it's drawn.
pub(crate) struct Pictures<'a> {
    /// The company logos to leave out, as
    /// [`GameData::company_logos`](data::GameData::company_logos) gives
    /// them.
    logos: Vec<(String, Option<[f32; 4]>)>,
    game: &'a data::GameData,
    skin: Option<&'a data::Skin>,
    images: &'a mut Assets<Image>,
    formats: bevy::image::CompressedImageFormats,
    known: HashMap<String, Option<Handle<Image>>>,
}

impl<'a> Pictures<'a> {
    /// None read yet, from `game`, in `skin` where it has them.
    pub(crate) fn new(
        game: &'a data::GameData,
        skin: Option<&'a data::Skin>,
        images: &'a mut Assets<Image>,
        formats: bevy::image::CompressedImageFormats,
    ) -> Self {
        Pictures {
            logos: Vec::new(),
            game,
            skin,
            images,
            formats,
            known: HashMap::new(),
        }
    }

    /// Has pictures drawn without the company logos in them.
    pub(crate) fn without_logos(self) -> Self {
        let logos = self.game.company_logos();
        Pictures { logos, ..self }
    }

    /// Where they're kept.
    pub(crate) fn images(&mut self) -> &mut Assets<Image> {
        self.images
    }

    fn get(&mut self, path: &str) -> Option<Handle<Image>> {
        if let Some(known) = self.known.get(path) {
            return known.clone();
        }
        let logo = (self.logos.iter()).find(|(p, _)| p.eq_ignore_ascii_case(path));
        let logo = logo.map(|(_, within)| *within);
        if logo == Some(None) {
            return None;
        }
        let skinned = self.skin.and_then(|s| s.read(path));
        let image = (skinned.or_else(|| self.game.read(path)))
            .and_then(|bytes| textures::decode(&bytes, path, self.formats, true))
            .and_then(|image| match logo.flatten() {
                Some(within) => cleared(&image, within),
                None => Some(image),
            })
            .map(|i| self.images.add(i));
        self.known.insert(path.to_string(), image.clone());
        image
    }

    /// The picture at `path` and its size.
    pub(crate) fn sized(&mut self, path: &str) -> Option<(Handle<Image>, UVec2)> {
        let handle = self.get(path)?;
        let size = self.images.get(&handle)?.size();
        Some((handle, size))
    }

    /// The picture at `path`'s size and its pixels, four bytes each, for
    /// making pictures of its parts.
    fn rgba(&mut self, path: &str) -> Option<(UVec2, Vec<u8>)> {
        let handle = self.get(path)?;
        let image = crate::ui::rgba8(self.images.get(&handle)?)?;
        Some((image.size(), image.data?))
    }
}

/// `image` with what's within a left, top, right and bottom cleared away.
fn cleared(image: &Image, within: [f32; 4]) -> Option<Image> {
    let mut image = crate::ui::rgba8(image)?;
    let wide = image.width() as usize;
    let [left, top, right, bottom] = within.map(|edge| edge.max(0.0) as usize);
    let right = right.min(wide);
    let rows = image.data.as_mut()?.chunks_exact_mut(wide * 4);
    for row in rows.take(bottom).skip(top) {
        if let Some(part) = row.get_mut(left * 4..right * 4) {
            part.fill(0);
        }
    }
    Some(image)
}

/// A value written as two numbers, e.g. `0,25`.
fn point2(value: &str) -> Option<[f32; 2]> {
    let (x, y) = value.split_once(',')?;
    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
}

/// What's drawn so far, in order, with the steps to each picture.
struct Drawer<'a> {
    pictures: Pictures<'a>,
    flags: InterfaceFlags,
    drawn: Vec<(Vec<Step>, Handle<Image>)>,
    pressables: Vec<BuiltPressable>,
}

impl Drawer<'_> {
    /// Adds the pictures a widget shows at rest, `within` the steps to its
    /// parent.
    fn widget(&mut self, widget: &Widget, within: &[Step]) {
        let Some(chain) = self.own(widget, within) else {
            return;
        };
        for child in &widget.children {
            self.widget(child, &chain);
        }
    }

    /// Adds the pictures of a widget's own, not its children's, and gives
    /// the steps to its bounds; `None` for a widget not shown.
    fn own(&mut self, widget: &Widget, within: &[Step]) -> Option<Vec<Step>> {
        let optional = (OPTIONAL.iter()).find(|(name, _)| widget.name == *name);
        let entry = (ENTRIES.iter()).any(|name| widget.name == *name);
        if !widget.visible || entry || optional.is_some_and(|(_, flag)| !flag(&self.flags)) {
            return None;
        }
        let press = (PRESSABLE.iter()).find(|p| p.is(widget.name.as_str()));
        if let Some(press) = press {
            self.pressable(press, widget, within);
            return None;
        }
        let mut chain = within.to_vec();
        if let Some(view) = &widget.view {
            chain.push(Step::Into(view.bounds));
            self.element(view, &chain);
        }
        for part in &widget.parts {
            let mut chain = chain.clone();
            chain.push(Step::Into(part.bounds));
            self.element(part, &chain);
        }
        Some(chain)
    }

    /// Keeps a [`PRESSABLE`] widget to spawn as a button, with all its
    /// pictures, as each is placed and the states each is drawn in.
    fn pressable(&mut self, press: &'static Press, widget: &Widget, within: &[Step]) {
        let mut chain = within.to_vec();
        let mut faces = Vec::new();
        if let Some(view) = &widget.view {
            chain.push(Step::Into(view.bounds));
            self.faces(view, &chain, &[], &mut faces);
        }
        for part in &widget.parts {
            let mut chain = chain.clone();
            chain.push(Step::Into(part.bounds));
            self.faces(part, &chain, &[], &mut faces);
        }
        // Such as the picture a frame's drawn around.
        for child in widget.children.iter().filter(|c| c.visible) {
            self.widget_faces(child, &chain, &mut faces);
        }
        // An idle panel the game leaves empty has no button.
        if faces.is_empty() && press.idle().is_some() {
            return;
        }
        let (name, help) = widget.tooltip(&self.pictures.game.strings());
        self.pressables.push(BuiltPressable {
            press,
            click: laid::pressed(widget, press.click),
            stays: press.stays || widget.kind.as_deref() == Some(TOGGLE),
            name: name.unwrap_or_default(),
            help: help.unwrap_or_default(),
            at: reach(&chain),
            faces,
        });
    }

    /// Adds a widget's pictures within a [`PRESSABLE`] one to `faces`,
    /// `within` the steps to its parent.
    fn widget_faces(&mut self, widget: &Widget, within: &[Step], faces: &mut Vec<Face>) {
        let mut chain = within.to_vec();
        if let Some(view) = &widget.view {
            chain.push(Step::Into(view.bounds));
            self.faces(view, &chain, &[], faces);
        }
        for part in &widget.parts {
            let mut chain = chain.clone();
            chain.push(Step::Into(part.bounds));
            self.faces(part, &chain, &[], faces);
        }
        for child in widget.children.iter().filter(|c| c.visible) {
            self.widget_faces(child, &chain, faces);
        }
    }

    /// Adds `element`'s pictures and its children's to `faces`, each drawn
    /// in the states it and those it's in are, `chain` ending in its own
    /// bounds.
    fn faces(
        &mut self,
        element: &ViewElement,
        chain: &[Step],
        within: &[ViewElement],
        faces: &mut Vec<Face>,
    ) {
        let mut when = within.to_vec();
        when.push(ViewElement {
            children: Vec::new(),
            ..element.clone()
        });
        if let Some(image) = (element.texture.as_deref()).and_then(|t| self.pictures.get(t)) {
            let greyed = (self.pictures.images.get(&image))
                .and_then(grey)
                .map(|g| self.pictures.images.add(g));
            faces.push(Face {
                at: reach(chain),
                when: when.clone(),
                image,
                greyed,
            });
        }
        for child in &element.children {
            let mut chain = chain.to_vec();
            chain.push(Step::Into(child.bounds));
            self.faces(child, &chain, &when, faces);
        }
    }

    /// Adds a view element's pictures, `chain` ending in its own bounds.
    fn element(&mut self, element: &ViewElement, chain: &[Step]) {
        if !element.shown(&RESTING) {
            return;
        }
        if let Some(image) = (element.texture.as_deref()).and_then(|t| self.pictures.get(t)) {
            self.drawn.push((chain.to_vec(), image));
        }
        for child in &element.children {
            let mut chain = chain.to_vec();
            chain.push(Step::Into(child.bounds));
            self.element(child, &chain);
        }
    }
}

/// One of the command grid's buttons, and the mouse buttons that went
/// down on it and are still down, which hold it down.
#[derive(Component, Default)]
pub struct GridButton(Vec<MouseButton>);

/// A picture of a grid button's that's drawn only in the states it names.
#[derive(Component)]
pub struct Shows(ViewElement);

/// A grid button's command icon, and how far in from each edge of the
/// button it's drawn, as a fraction of the button's size, normally and
/// while held down.
#[derive(Component)]
pub struct GridIcon {
    inset: [f32; 4],
    pressed: [f32; 4],
}

/// A grid button ready to spawn.
struct Built {
    slot: usize,
    at: Rect,
    /// Its frame's pictures, each with when it's drawn.
    frame: Vec<(ViewElement, Handle<Image>)>,
    icon: GridIcon,
    click: crate::actions::SlotClick,
}

impl Built {
    fn spawn(self, screen: &mut bevy::ecs::hierarchy::ChildSpawnerCommands) {
        let slot = self.slot;
        let fill = Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ..default()
        };
        let mut button = screen.spawn((
            GridButton::default(),
            Slot(slot),
            self.click,
            on_screen(self.at),
            Button,
            Hovered::default(),
            Visibility::Hidden,
            Blocks,
            RelativeCursorPosition::default(),
        ));
        button
            .with_children(|button| {
                for (element, image) in self.frame {
                    button.spawn((
                        fill.clone(),
                        ImageNode::new(image).with_mode(NodeImageMode::Stretch),
                        Shows(element),
                        Pickable::IGNORE,
                    ));
                }
                button.spawn((
                    fill.clone(),
                    ImageNode::default().with_mode(NodeImageMode::Stretch),
                    self.icon,
                    Pickable::IGNORE,
                ));
            })
            .observe(crate::drawn::presses)
            .observe(hold);
    }
}

/// A button of [`PRESSABLE`]'s, drawn in the states it's held in.
#[derive(Component, Default)]
pub struct Pressable {
    /// Whether it's switched on, such as the pause button while the match
    /// is paused; set by whatever it asks for.
    pub selected: bool,
}

/// One of a [`Pressable`]'s pictures: where it's drawn on the screen, the
/// view elements it's in, from the outermost to its own, each of whose
/// states must hold for it to be drawn, and its picture and a greyed one
/// for while the button's disabled.
struct Face {
    at: Rect,
    when: Vec<ViewElement>,
    image: Handle<Image>,
    greyed: Option<Handle<Image>>,
}

/// A [`Face`] as spawned.
#[derive(Component)]
pub struct Drawn {
    when: Vec<ViewElement>,
    image: Handle<Image>,
    greyed: Option<Handle<Image>>,
}

/// A [`Pressable`] ready to spawn.
struct BuiltPressable {
    press: &'static Press,
    /// What it plays as it's pressed, if its layout doesn't silence it.
    click: Option<crate::ui::Click>,
    /// Whether it stays on while what it's for is.
    stays: bool,
    name: String,
    help: String,
    at: Rect,
    faces: Vec<Face>,
}

impl BuiltPressable {
    fn spawn(
        self,
        screen: &mut bevy::ecs::hierarchy::ChildSpawnerCommands,
        bindings: &crate::keys::Bindings,
    ) {
        let press = self.press;
        let asks = press.asks();
        let at = self.at;
        let mut button = screen.spawn((
            Pressable::default(),
            crate::button_flashes::Sends(crate::heard::runs(&asks).to_string()),
            crate::keys::Named::new(bindings, asks.as_str(), self.name),
            crate::ui::Hint(self.help),
            on_screen(at),
            Button,
            Hovered::default(),
            Blocks,
            RelativeCursorPosition::default(),
        ));
        if let Some(click) = self.click {
            button.insert(click);
        }
        if let Some(idle) = press.idle() {
            button.insert(idle);
        }
        match press.does {
            Does::Uses(control) => draws(&mut button, control),
            Does::Opens(part) => {
                let (asks, called) = part.names();
                button.insert((Asks::new(asks), crate::ui::called(called), part));
            }
        }
        if self.stays {
            button.insert(Stays);
        }
        button.with_children(|button| {
            for face in self.faces {
                button.spawn((
                    placed_in(face.at, at),
                    ImageNode::new(face.image.clone()).with_mode(NodeImageMode::Stretch),
                    Visibility::Hidden,
                    Drawn {
                        when: face.when,
                        image: face.image,
                        greyed: face.greyed,
                    },
                    Pickable::IGNORE,
                ));
            }
        });
    }
}

/// A [`Pressable`] that stays on while the control it draws is
/// [`Chosen`].
#[derive(Component)]
pub struct Stays;

/// Switches each button that [`Stays`] on, or that [`Opens`] something, on
/// while what it's for is.
pub fn select_toggles(
    strip: Option<Res<crate::control_groups::StripOpen>>,
    column: Res<crate::special_ops::ColumnOpen>,
    mut buttons: Query<(&mut Pressable, Option<&Opens>, Option<&Chosen>), Toggles>,
) {
    for (mut button, opens, chosen) in &mut buttons {
        let on = match opens {
            Some(Opens::GroupStrip) => strip.as_ref().is_some_and(|s| s.0),
            Some(Opens::AbilityColumn) => column.0,
            None => chosen.is_some_and(|c| c.0),
        };
        if button.selected != on {
            button.selected = on;
        }
    }
}

type Toggles = Or<(With<Stays>, With<Opens>)>;

/// Shows each [`Pressable`]'s pictures for the states it's in: switched on
/// or not, hovered, held down, and disabled where it can't be pressed,
/// greyed as the original greys a command it can't give.
#[allow(clippy::type_complexity)]
pub fn show_pressables(
    buttons: Query<(
        &Pressable,
        &Hovered,
        Has<bevy::ui::Pressed>,
        Has<bevy::ui::InteractionDisabled>,
        &Children,
        Option<&crate::button_flashes::Sends>,
    )>,
    mut faces: Query<(&Drawn, &mut Visibility, &mut ImageNode)>,
    flashing: crate::button_flashes::Flashing,
) {
    for (button, hovered, pressed, disabled, children, sends) in &buttons {
        let holding = holding(button.selected, hovered.get(), pressed, disabled);
        let on = sends.is_some_and(|s| flashing.sends(&s.0));
        let holding = match on {
            true => {
                let drawn = children.iter().filter_map(|c| faces.get(c).ok());
                let targetable = targetable(drawn.flat_map(|(d, ..)| &d.when));
                flashed(holding, on, targetable)
            }
            false => holding,
        };
        for &child in children {
            let Ok((drawn, mut shown, mut image)) = faces.get_mut(child) else {
                continue;
            };
            let all = drawn.when.iter().all(|e| e.shown(&holding));
            shown.set_if_neq(crate::ui::visible(all));
            let picture = match (disabled, &drawn.greyed) {
                (true, Some(greyed)) => greyed,
                _ => &drawn.image,
            };
            if image.image != *picture {
                image.image = picture.clone();
            }
        }
    }
}

/// `holding` while a flash for a trigger has the button's border on:
/// targeted, or focused where its layout has no targeted look.
pub(super) fn flashed(
    mut holding: [&'static str; 6],
    on: bool,
    targetable: bool,
) -> [&'static str; 6] {
    match (on, targetable) {
        (false, _) => {}
        (true, true) => holding[4] = "TARGETED",
        (true, false) => holding[1] = "FOCUSED",
    }
    holding
}

/// Whether any of a button's pictures is drawn only while it's targeted.
pub(super) fn targetable<'a>(elements: impl IntoIterator<Item = &'a ViewElement>) -> bool {
    (elements.into_iter()).any(|e| e.when.iter().any(|w| w.eq_ignore_ascii_case("TARGETED")))
}

/// The states a button's held in, as its layout names them.
fn holding(selected: bool, hovered: bool, pressed: bool, disabled: bool) -> [&'static str; 6] {
    let usable = !disabled;
    [
        if usable { "ENABLED" } else { "DISABLED" },
        if hovered && usable {
            "FOCUSED"
        } else {
            "UNFOCUSED"
        },
        if pressed && usable {
            "PRESSED"
        } else {
            "UNPRESSED"
        },
        if selected { "SELECTED" } else { "UNSELECTED" },
        "UNTARGETED",
        "CLOSED",
    ]
}

/// The grid's buttons: `button`'s layout repeated in each cell of
/// `area`, centred, as the interface spec's command grid lays them out.
fn grid_buttons(area: Rect, button: &Widget, pictures: &mut Pictures) -> Vec<Built> {
    let [columns, rows] = [COLUMNS, ROWS];
    let cell = [
        (area.width() / columns as f32).floor(),
        (area.height() / rows as f32).floor(),
    ];
    let origin = Rect::sized(cell[0], cell[1]);
    let size = button.bounds(origin);
    let gap = [
        ((cell[0] - size.width()) / 2.0).floor(),
        ((cell[1] - size.height()) / 2.0).floor(),
    ];
    let frame: Vec<(ViewElement, Handle<Image>)> = (button.view.iter())
        .flat_map(|v| &v.children)
        .filter_map(|e| Some((e.clone(), pictures.get(e.texture.as_deref()?)?)))
        .collect();
    let inset = |prefix: &str, side: &str, of: f32| {
        let key = format!("{prefix}{side}");
        button.fields.number::<f32>(&key).unwrap_or(0.0) / of
    };
    let insets = |prefix: &str| {
        [
            inset(prefix, "L", size.width()),
            inset(prefix, "T", size.height()),
            inset(prefix, "R", size.width()),
            inset(prefix, "B", size.height()),
        ]
    };
    let click = crate::actions::SlotClick(laid::pressed(button, crate::ui::Click::COMMAND));
    // Only buttons that draw their command's icon have a place for it.
    let has_icon = button.parts.iter().any(|p| p.name == GRID_ICON);
    (0..columns * rows)
        .filter(|_| has_icon)
        .map(|slot| {
            let left = area.left + (slot % columns) as f32 * cell[0] + gap[0];
            let top = area.top + (slot / columns) as f32 * cell[1] + gap[1];
            Built {
                slot,
                at: Rect {
                    left,
                    top,
                    right: left + size.width(),
                    bottom: top + size.height(),
                },
                frame: frame.clone(),
                icon: GridIcon {
                    inset: insets(ICON_INSET),
                    pressed: insets(ICON_INSET_PRESSED),
                },
                click,
            }
        })
        .collect()
}

/// A mouse button going down on a grid button, which holds it down while
/// it stays down.
fn hold(press: On<PointerPress>, mut buttons: Query<&mut GridButton>) {
    let held = match press.button {
        PointerButton::Primary => MouseButton::Left,
        PointerButton::Secondary => MouseButton::Right,
        PointerButton::Middle => return,
    };
    if let Ok(mut button) = buttons.get_mut(press.entity)
        && !button.0.contains(&held)
    {
        button.0.push(held);
    }
}

/// Greyed copies of the grid's icons, by the icon's.
#[derive(Resource, Default)]
pub struct Greyed(HashMap<AssetId<Image>, Handle<Image>>);

/// Makes the [`Greyed`] icons the first time the interface is put up in a
/// match, from their files, as the icons themselves keep their pixels only
/// until they're first drawn.
fn grey_icons(
    mut commands: Commands,
    greyed: Option<Res<Greyed>>,
    loaded: Res<Loaded>,
    looks: Res<crate::actions::Looks>,
    formats: Res<CompressedImageFormatSupport>,
    mut images: ResMut<Assets<Image>>,
) {
    if greyed.is_some() {
        return;
    }
    let game = &loaded.game;
    let mut greyed = Greyed::default();
    for icon in looks.icons() {
        let Some(path) = looks.source(icon) else {
            continue;
        };
        let decoded = crate::ui::read_image(game, path, formats.0);
        if let Some(grey) = decoded.as_ref().and_then(grey) {
            greyed.0.insert(icon.id(), images.add(grey));
        }
    }
    commands.insert_resource(greyed);
}

/// Shows each grid button as its slot holds, in the states the mouse
/// puts it in.
#[allow(clippy::type_complexity)]
pub fn show_grid(
    actions: Actions,
    mouse: Res<ButtonInput<MouseButton>>,
    mut buttons: Query<(&mut GridButton, &Slot, &Hovered, &Children, &mut Visibility)>,
    mut frames: Query<(&Shows, &mut Visibility), Without<GridButton>>,
    mut icons: Query<(&GridIcon, &mut ImageNode, &mut Node), Without<Shows>>,
    greyed: Res<Greyed>,
    flashing: crate::button_flashes::Flashing,
) {
    for (mut button, slot, hovered, children, mut visibility) in &mut buttons {
        if button.0.iter().any(|&b| !mouse.pressed(b)) {
            button.0.retain(|&b| mouse.pressed(b));
        }
        let pressed = !button.0.is_empty();
        let face = actions.at(slot.0).map(|a| &a.face);
        // An empty slot has no button, only the panel's picture.
        visibility.set_if_neq(crate::ui::visible(face.is_some()));
        let Some(face) = face else {
            continue;
        };
        // A grid button is never disabled, nor anything but toggled off.
        let holding = holding(false, hovered.get(), pressed, false);
        let on = flashing.slot(slot.0);
        let holding = match on {
            true => {
                let shows = children.iter().filter_map(|c| frames.get(c).ok());
                flashed(holding, on, targetable(shows.map(|(s, _)| &s.0)))
            }
            false => holding,
        };
        let icon = match (&face.icon, face.ready) {
            (Some(icon), true) => Some(icon.clone()),
            (Some(icon), false) => greyed.0.get(&icon.id()).cloned(),
            (None, _) => None,
        };
        for &child in children {
            if let Ok((shows, mut shown)) = frames.get_mut(child) {
                shown.set_if_neq(crate::ui::visible(shows.0.shown(&holding)));
            }
            if let Ok((inset, mut image, mut node)) = icons.get_mut(child) {
                let [l, t, r, b] = match pressed {
                    true => inset.pressed,
                    false => inset.inset,
                };
                let at = Node {
                    left: Val::Percent(100.0 * l),
                    top: Val::Percent(100.0 * t),
                    width: Val::Percent(100.0 * (1.0 - l - r)),
                    height: Val::Percent(100.0 * (1.0 - t - b)),
                    ..node.clone()
                };
                let at = Node {
                    display: match icon {
                        Some(_) => Display::Flex,
                        None => Display::None,
                    },
                    ..at
                };
                node.set_if_neq(at);
                if let Some(handle) = &icon
                    && image.image != *handle
                {
                    image.image = handle.clone();
                }
                // An ally's button is drawn in the ally's colour.
                let colour = face.tint.map_or(Color::WHITE, Color::srgb_from_array);
                if image.color != colour {
                    image.color = colour;
                }
            }
        }
    }
}

/// An icon as the original greys it: each pixel's colour mixed down to one
/// grey, darkened to under half.
pub(crate) fn grey(icon: &Image) -> Option<Image> {
    let mut out = crate::ui::rgba8(icon)?;
    for pixel in out.data.as_mut()?.as_chunks_mut::<4>().0 {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(f32::from);
        #[allow(clippy::approx_constant, reason = "the original's weight, not 1/π")]
        let grey = (0.114 * r + 0.318 * g + 0.043 * b).round() as u8;
        pixel[..3].fill(grey);
    }
    Some(out)
}

/// What drawing from the layouts takes, for the windows and dialogs drawn
/// in the original's look, in a match or over the menus.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct Drawing<'w, 's> {
    loaded: Option<Res<'w, Loaded>>,
    data: Option<Res<'w, crate::Data>>,
    sim: Option<Res<'w, Sim>>,
    local: Option<Res<'w, Local>>,
    images: Option<ResMut<'w, Assets<Image>>>,
    faces: Option<ResMut<'w, Assets<bevy::text::Font>>>,
    formats: Option<Res<'w, CompressedImageFormatSupport>>,
    /// A match's, which has read its own ahead.
    letters: Option<ResMut<'w, lettering::Letters>>,
    /// Those the system drawing has read, outside a match.
    own: bevy::prelude::Local<'s, lettering::Letters>,
}

impl Drawing<'_, '_> {
    /// Runs `then` with what to draw with, where there's all it takes.
    pub(crate) fn draw<R>(&mut self, then: impl FnOnce(&mut laid::Kit) -> R) -> Option<R> {
        let game = match (&self.loaded, &self.data) {
            (Some(loaded), _) => &loaded.game,
            (None, Some(data)) => &data.0,
            _ => return None,
        };
        let skin = match (&self.sim, &self.local) {
            (Some(sim), Some(local)) => skin(game, sim, local),
            _ => None,
        };
        let formats = self.formats.as_ref().map(|f| f.0).unwrap_or_default();
        let strings = game.strings();
        let images = self.images.as_mut()?;
        let mut pictures = Pictures::new(game, skin.as_ref(), images, formats).without_logos();
        let mut kit = laid::Kit {
            pictures: &mut pictures,
            letters: self.letters.as_deref_mut().unwrap_or(&mut self.own),
            faces: self.faces.as_mut()?,
            strings: &strings,
        };
        Some(then(&mut kit))
    }
}

#[cfg(test)]
mod tests {
    use bevy::asset::RenderAssetUsages;
    use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
    use data::widgets::{Bounds, Edge};

    use super::*;

    #[test]
    fn a_logo_is_cleared_from_its_picture_and_nothing_else_is() {
        let image = Image::new_fill(
            Extent3d {
                width: 4,
                height: 3,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[9; 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        // Past its right and bottom, as far as they go.
        let image = cleared(&image, [2.0, 1.0, 10.0, 10.0]).unwrap();
        let alphas: Vec<u8> = (image.data.unwrap().chunks(4)).map(|t| t[3]).collect();
        assert_eq!(alphas, [9, 9, 9, 9, 9, 9, 0, 0, 9, 9, 0, 0]);
    }

    /// AA's ammunition, whose layout runs far below the resource bar.
    #[test]
    fn a_step_into_bounds_is_cut_to_them_unless_it_says_not() {
        let down = |top, height| Bounds {
            top: Edge::Start(top),
            bottom: Edge::Past(height),
            ..Bounds::default()
        };
        let (bar, cell) = (down(520.0, 25.0), down(5.0, 77.0));
        let bottom = |chain: &[Step]| reach(chain).bottom;
        assert_eq!(bottom(&[Step::Into(bar), Step::Into(cell)]), 545.0);
        assert_eq!(bottom(&[Step::Uncut(bar), Step::Uncut(cell)]), 602.0);
    }

    #[test]
    fn a_stage_is_fitted_before_the_camera_knows_what_it_draws_to() {
        let mut app = App::new();
        app.insert_resource(UiScale(0.5))
            .init_resource::<LayoutScale>()
            .insert_resource(render::shot::Frame(UVec2::new(1280, 720)))
            .add_systems(Update, fit_view);
        let world = app.world_mut();
        world.spawn((
            Camera::default(),
            render::camera::RtsCamera::new(Vec3::ZERO),
        ));
        let stage = world.spawn((laid::Stage, Node::default())).id();
        app.update();
        let node = app.world().get::<Node>(stage).unwrap();
        assert_eq!((node.left, node.width), (px(320.0), px(1920.0)));
        let scale = *app.world().resource::<LayoutScale>();
        assert_eq!(scale, LayoutScale::of(1440.0, 720.0));
    }

    #[test]
    fn the_interfaces_camera_sees_nothing_of_the_map() {
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        world.run_system_once(spawn_overlay).expect("runs");
        let mut overlays = world.query_filtered::<&RenderLayers, With<Overlay>>();
        let layers = overlays.single(&world).expect("one with layers");
        assert!(!layers.intersects(&RenderLayers::default()));
    }

    #[test]
    fn leaving_takes_the_frame_down_but_keeps_the_log_and_the_whole_view() {
        use bevy::state::app::StatesPlugin;
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(crate::Screen::Match)
            .insert_resource(Hud::Original)
            .add_systems(OnExit(DRAWN), leave);
        crate::hud::add_states(&mut app);
        app.update();
        let world = app.world_mut();
        let gap = lettering::Measured {
            row_gap: Some(9.0),
            ..default()
        };
        let placed = Node {
            left: Val::Percent(5.0),
            ..default()
        };
        let log = world.spawn((crate::messages::LogBox, placed, gap)).id();
        let line = world.spawn((Node::default(), ChildOf(log))).id();
        let frame = world.spawn(Frame).add_child(log).id();
        let viewport = Some(Viewport::default());
        let camera = Camera {
            viewport,
            ..default()
        };
        let map = world
            .spawn((camera, render::camera::RtsCamera::new(Vec3::ZERO)))
            .id();
        *world.resource_mut::<Hud>() = Hud::Modern;
        app.update();
        let world = app.world();
        assert!(world.get_entity(frame).is_err());
        assert!(world.get_entity(log).is_ok());
        assert!(world.get::<ChildOf>(log).is_none());
        // Its lines go, to be drawn again in the next interface's look, and
        // it's laid out as before it was placed.
        assert!(world.get_entity(line).is_err());
        assert!(world.get::<lettering::Measured>(log).is_none());
        assert!(world.get::<messages::LogLetters>(log).is_none());
        assert_eq!(
            world.get::<Node>(log).unwrap().left,
            crate::messages::log_node().left
        );
        assert!(world.get::<Camera>(map).unwrap().viewport.is_none());
    }

    #[test]
    fn the_logs_lines_are_lettered_and_its_icons_measured_as_the_layouts() {
        let mut app = App::new();
        app.init_resource::<lettering::Letters>()
            .add_systems(Update, messages::letter);
        let world = app.world_mut();
        let on_screen = messages::LogLetters::on_screen();
        let log = world.spawn((on_screen, Node::default())).id();
        let row = world.spawn((Node::default(), ChildOf(log))).id();
        let icon = world.spawn((ImageNode::default(), ChildOf(row))).id();
        let text = world.spawn((Text::new("x"), ChildOf(row))).id();
        let gem = world.spawn((ImageNode::default(), ChildOf(text))).id();
        let elsewhere = world.spawn(Text::new("y")).id();
        app.update();
        let world = app.world();
        assert!(world.get::<lettering::Lettered>(text).is_some());
        assert!(world.get::<crate::messages::Shade>(text).is_some());
        assert!(world.get::<lettering::Lettered>(elsewhere).is_none());
        let measured = |e| world.get::<lettering::Measured>(e).copied();
        assert_eq!(
            measured(icon).and_then(|m| m.size),
            Some(crate::messages::ICON)
        );
        assert_eq!(
            measured(icon).and_then(|m| m.top_margin),
            Some(crate::messages::ICON_MARGIN)
        );
        assert_eq!(
            measured(row).and_then(|m| m.gap),
            Some(crate::messages::ICON_GAP)
        );
        // A side's gem within a line keeps its own size.
        assert!(measured(gem).is_none());
    }

    #[test]
    fn the_overlay_draws_to_the_same_kind_of_texture_as_the_map() {
        let mut app = App::new();
        app.add_systems(Update, match_textures);
        let world = app.world_mut();
        let map = (Msaa::Off, Hdr, render::camera::RtsCamera::new(Vec3::ZERO));
        let map = world.spawn(map).id();
        let overlay = world.spawn((Overlay, Msaa::Sample4)).id();
        app.update();
        let world = app.world();
        assert_eq!(world.get::<Msaa>(overlay), Some(&Msaa::Off));
        assert!(world.get::<Hdr>(overlay).is_some());
        app.world_mut().entity_mut(map).remove::<Hdr>();
        app.update();
        assert!(app.world().get::<Hdr>(overlay).is_none());
    }

    #[test]
    fn only_a_button_that_stays_on_is_on_while_its_control_is_chosen() {
        let mut app = App::new();
        app.insert_resource(crate::special_ops::ColumnOpen(true))
            .add_systems(Update, select_toggles);
        let world = app.world_mut();
        let stays = (Pressable::default(), Stays, Chosen(true));
        let stays = world.spawn(stays).id();
        let pushed = world.spawn((Pressable::default(), Chosen(true))).id();
        let column = (Pressable::default(), Opens::AbilityColumn);
        let column = world.spawn(column).id();
        app.update();
        let on = |app: &App, e| app.world().get::<Pressable>(e).unwrap().selected;
        assert_eq!(
            [stays, pushed, column].map(|e| on(&app, e)),
            [true, false, true]
        );
        app.world_mut().entity_mut(stays).insert(Chosen(false));
        app.update();
        assert!(!on(&app, stays));
    }

    #[test]
    fn what_is_drawn_over_the_view_scales_with_its_height() {
        assert_eq!(layout_scale(Vec2::new(1024.0, 768.0)), 1.0);
        assert_eq!(layout_scale(Vec2::new(1280.0, 720.0)), 720.0 / 768.0);
        // Too narrow for the window's height, the view's width decides.
        assert_eq!(layout_scale(Vec2::new(1280.0, 1024.0)), 1.25);
    }

    #[test]
    fn the_view_fits_the_layouts_shape_whichever_way_the_window_is_out() {
        let fit = |w, h| fit(UVec2::new(w, h));
        assert_eq!(fit(1280, 720), (UVec2::new(160, 0), UVec2::new(960, 720)));
        assert_eq!(fit(1280, 1024), (UVec2::new(0, 32), UVec2::new(1280, 960)));
        assert_eq!(fit(1024, 768), (UVec2::ZERO, UVec2::new(1024, 768)));
    }

    fn element(when: &[&str]) -> ViewElement {
        ViewElement {
            name: "Child".into(),
            kind: None,
            bounds: Bounds::default(),
            when: when.iter().map(|w| w.to_string()).collect(),
            texture: None,
            colour: [1.0; 3],
            text: None,
            font: None,
            justify: None,
            tiles: None,
            scenes: Vec::new(),
            fields: Default::default(),
            children: Vec::new(),
        }
    }

    #[test]
    fn a_face_shows_while_it_and_all_it_is_in_hold_greyed_while_disabled() {
        let mut app = App::new();
        app.add_systems(Update, show_pressables);
        let (image, greyed) = (
            Handle::<Image>::default(),
            Handle::Uuid(Default::default(), default()),
        );
        let face = app
            .world_mut()
            .spawn((
                Visibility::Hidden,
                ImageNode::new(image.clone()),
                Drawn {
                    when: vec![element(&["SELECTED"]), element(&["UNFOCUSED"])],
                    image: image.clone(),
                    greyed: Some(greyed.clone()),
                },
            ))
            .id();
        let button = app
            .world_mut()
            .spawn((Pressable::default(), Hovered(false)))
            .add_child(face)
            .id();
        let look = |app: &mut App| {
            app.update();
            let world = app.world();
            let shown = *world.get::<Visibility>(face).unwrap() == Visibility::Inherited;
            (shown, world.get::<ImageNode>(face).unwrap().image == greyed)
        };
        assert_eq!(look(&mut app), (false, false), "not selected");
        app.world_mut()
            .get_mut::<Pressable>(button)
            .unwrap()
            .selected = true;
        assert_eq!(look(&mut app), (true, false));
        app.world_mut().entity_mut(button).insert(Hovered(true));
        assert_eq!(look(&mut app), (false, false), "its own state fails");
        let mut button = app.world_mut().entity_mut(button);
        button.insert((Hovered(false), bevy::ui::InteractionDisabled));
        assert_eq!(look(&mut app), (true, true));
    }

    #[test]
    fn a_disabled_button_is_never_focused_nor_pressed_but_may_be_selected() {
        let held = holding(true, true, true, false);
        assert_eq!(held[..4], ["ENABLED", "FOCUSED", "PRESSED", "SELECTED"]);
        let held = holding(true, true, true, true);
        assert_eq!(
            held[..4],
            ["DISABLED", "UNFOCUSED", "UNPRESSED", "SELECTED"]
        );
        assert_eq!(holding(false, false, false, false), RESTING);
    }

    #[test]
    fn a_flashed_button_shows_targeted_or_else_focused() {
        let resting = holding(false, false, false, false);
        assert_eq!(flashed(resting, false, true), resting);
        assert_eq!(flashed(resting, true, true)[4], "TARGETED");
        let focused = flashed(resting, true, false);
        assert_eq!((focused[1], focused[4]), ("FOCUSED", "UNTARGETED"));
        assert!(targetable(&[element(&["TARGETED"])]));
        assert!(!targetable(&[element(&["FOCUSED"])]));
    }
}
