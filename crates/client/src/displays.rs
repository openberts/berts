//! The display panels: windows over the match, each opened by a button
//! of either interface's or by its key, one at a time. They hold it still
//! while they're up, unless it was already, and keep the map and its keys
//! from the player, except where the game has them as pages of a side panel,
//! which it plays on beside ([interface#side-panel-plays-on]). A panel opens
//! only while the interface has spawned its window.
//!
//! [interface#side-panel-plays-on]: ../../../docs/spec/interface.toml

use std::collections::HashMap;

use bevy::image::{CompressedImageFormats, TRANSPARENT_IMAGE_HANDLE};
use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui_widgets::ScrollArea;
use data::GameData;
use render::textures;

use crate::hud::controls::{self, HudControl};
use crate::intent::{Asked, Intent};
use crate::sound::Sounds;
use crate::ui::Blocks;
use crate::ui::{self, Font, Ink, Surface, label};
use crate::{Orders, Screen};
use sim::Action;

/// What the key that closes whichever panel is up is bound to.
pub(crate) const CLOSE_ALL: &str = "CloseSideOrDisplayPanel";

pub(crate) const PANELS: [Panel; 5] = [
    Panel::Objectives,
    Panel::Technologies,
    Panel::MessageLog,
    Panel::Politics,
    Panel::Settlements,
];

/// The layout the windows' places and sizes are given on.
const LAYOUT: Vec2 = Vec2::new(1024.0, 768.0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    Objectives,
    Technologies,
    MessageLog,
    Politics,
    /// Only where the game has the page: see
    /// [`offered`](crate::settlements::offered).
    Settlements,
}

impl Panel {
    /// What the keys that open it, and close it while it's up, are bound
    /// to.
    pub const fn keys(self) -> (&'static str, &'static str) {
        match self {
            Panel::Objectives => ("ButtonObjectives", "ObjectivesDisplayClose"),
            Panel::Technologies => ("ButtonTechnology", "TechnologyDisplayClose"),
            Panel::MessageLog => ("ButtonMessageLog", "MessageLogToggle"),
            // Its button's all the hotkey files have to close it.
            Panel::Politics => (crate::politics::BUTTON, crate::politics::BUTTON),
            Panel::Settlements => (crate::settlements::BUTTON, crate::settlements::BUTTON),
        }
    }

    /// What either interface's button that opens it is
    /// [`called`](crate::ui::called), so a script works with both.
    pub const fn called(self) -> &'static str {
        match self {
            Panel::Objectives => "panel.objectives",
            Panel::Technologies => "panel.technologies",
            Panel::MessageLog => "panel.messages",
            Panel::Politics => crate::politics::CALLED,
            Panel::Settlements => crate::settlements::CALLED,
        }
    }

    /// The window the original shows it in, where the hotkey files bind
    /// its keys, in a game with a `side_panel` or without.
    pub(crate) fn window(self, side_panel: bool) -> &'static str {
        match self {
            Panel::Objectives => "ObjectivesDisplay",
            Panel::Technologies => "TechnologyDisplay",
            Panel::MessageLog if side_panel => "SidePanelMessageLogPanel",
            Panel::MessageLog => "SideMessageLogPanel",
            Panel::Politics => crate::politics::WIDGET,
            Panel::Settlements => crate::settlements::WIDGET,
        }
    }

    /// The sound its window's layout has it make, as `key` says: none if
    /// it gives none, or names silence.
    fn sound(self, game: &GameData, key: &str) -> Option<String> {
        let widgets = game.game_widgets();
        let name = self.window(game.interface_flags().side_panel);
        let widget = (widgets.iter()).find_map(|w| match w.name == name {
            true => Some(w),
            false => w.find(name),
        })?;
        let audio = widget.fields.value(key)?;
        (!audio.eq_ignore_ascii_case("NULL")).then(|| audio.to_string())
    }

    /// Whether it makes a sound as it opens, so that a button opening it
    /// needn't.
    pub(crate) fn sounds(self, game: &GameData) -> bool {
        self.sound(game, OPENING).is_some()
    }
}

/// Which panel's up, and whether opening it paused the match.
#[derive(Resource, Default)]
pub struct Displays {
    open: Option<Panel>,
    paused_it: bool,
    /// Whether they're pages of a side panel, which the match plays on
    /// beside, rather than windows over it.
    side_panel: bool,
    /// The real time a panel last made a sound.
    sounded: Option<f64>,
}

impl Displays {
    /// With `panel` up.
    #[cfg(test)]
    pub(crate) fn showing(panel: Panel) -> Displays {
        Displays {
            open: Some(panel),
            ..default()
        }
    }

    /// The panel that's up, if it takes the match over while it is.
    pub fn over_match(&self) -> Option<Panel> {
        self.open.filter(|_| !self.side_panel)
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        self.open == Some(panel)
    }

    /// Whether `panel`'s window is open and due to be brought up to date
    /// `now`: at once on opening, then once a second. `refreshed` holds
    /// when it last was, while it stays open.
    pub fn due(&self, panel: Panel, refreshed: &mut Option<f64>, now: f64) -> bool {
        if !self.is_open(panel) {
            *refreshed = None;
            return false;
        }
        if refreshed.is_some_and(|then| now - then < 1.0) {
            return false;
        }
        *refreshed = Some(now);
        true
    }

    /// The window of the panel that's up, whose keys are heard while it
    /// is.
    pub fn window(&self) -> Option<&'static str> {
        self.open.map(|p| p.window(self.side_panel))
    }

    /// Whether a key pressing `widget` is heard while a panel's up: only
    /// the panels' own buttons, which put another in its place.
    pub fn passes(&self, widget: &str) -> bool {
        (PANELS.iter()).any(|p| p.keys().0.eq_ignore_ascii_case(widget))
    }

    /// Keeps the match paused when the panel closes, as a pause asked for
    /// while it's up should.
    pub fn keep_paused(&mut self) {
        self.paused_it = false;
    }
}

/// Whether no panel's up that takes the match over, as none is before a
/// match sets them up.
pub fn off_match(displays: Option<Res<Displays>>) -> bool {
    displays.is_none_or(|d| d.over_match().is_none())
}

/// A panel's window.
#[derive(Component)]
pub struct PanelWindow(pub(crate) Panel);

/// The box a panel's window shows its contents in.
#[derive(Component)]
pub struct Contents(pub Panel);

/// A window's place and look.
pub struct Window {
    pub panel: Panel,
    pub title: String,
    /// Its place and size on the game's 1024 by 768 layout.
    pub at: Vec2,
    pub size: Vec2,
    /// Whether its contents scroll in a darker pane, rather than laying
    /// out panes of their own.
    pub pane: bool,
}

pub struct DisplaysPlugin;

impl Plugin for DisplaysPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Displays>()
            .add_systems(OnEnter(Screen::Match), start)
            .init_resource::<Icons>()
            .add_systems(PostUpdate, draw_icons.after(bevy::ui::UiSystems::Layout))
            .add_systems(
                Update,
                keys.in_set(Keys)
                    .after(crate::pause::Toggle)
                    .after(crate::keys::send)
                    .run_if(in_state(Screen::Match))
                    .run_if(loaded),
            )
            .add_systems(
                Update,
                keep_wheel
                    .before(render::camera::Controls)
                    .run_if(in_state(Screen::Match)),
            );
    }
}

/// Starts a match with no panel up.
fn start(mut displays: ResMut<Displays>, loaded: Option<Res<crate::Loaded>>) {
    *displays = Displays {
        side_panel: loaded.is_some_and(|l| l.game.interface_flags().side_panel),
        ..default()
    };
}

/// Keeps the mouse wheel from the map while the pointer's over the panel
/// that's up.
fn keep_wheel(
    mut scrolled: ResMut<AccumulatedMouseScroll>,
    displays: Res<Displays>,
    blocking: Query<(Entity, &RelativeCursorPosition), With<Blocks>>,
    parents: Query<&ChildOf>,
    windows: Query<&PanelWindow>,
) {
    if displays.open.is_none() || scrolled.delta == Vec2::ZERO {
        return;
    }
    let up = |entity| (windows.get(entity)).is_ok_and(|w| displays.is_open(w.0));
    let over = blocking.iter().any(|(entity, pointer)| {
        pointer.cursor_over && (up(entity) || parents.iter_ancestors(entity).any(up))
    });
    if over {
        *scrolled = AccumulatedMouseScroll::default();
    }
}

/// Where the panels' keys are read, for what shows them to go after.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub struct Keys;

/// Whether the loading screen has gone, so the match is up to look at.
pub fn loaded(loading: Query<(), With<crate::loading::LoadingScreen>>) -> bool {
    loading.is_empty()
}

/// Spawns a panel's window, hidden: its title, the box it shows its
/// contents in, and a Close button. Returns the window and the box.
pub fn spawn_window(commands: &mut Commands, window: Window) -> (Entity, Entity) {
    let at = |v: f32, of: f32| percent(100.0 * v / of);
    let panel = window.panel;
    let mut contents = Entity::PLACEHOLDER;
    let spawned = commands
        .spawn((
            PanelWindow(panel),
            Blocks,
            RelativeCursorPosition::default(),
            ui::panel(
                Surface::Hud,
                Node {
                    position_type: PositionType::Absolute,
                    display: Display::None,
                    left: at(window.at.x, LAYOUT.x),
                    top: at(window.at.y, LAYOUT.y),
                    width: at(window.size.x, LAYOUT.x),
                    height: at(window.size.y, LAYOUT.y),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(12)),
                    row_gap: px(8),
                    ..default()
                },
            ),
            GlobalZIndex(ui::layer::DIALOG),
            DespawnOnExit(Screen::Match),
        ))
        .with_children(|parent| {
            // Only the Close button below, without the game's second one at
            // the top.
            parent.spawn(label(window.title, Font::HudTitle, Ink::Body));
            let node = Node {
                flex_direction: FlexDirection::Column,
                row_gap: px(3),
                flex_grow: 1.0,
                min_height: px(0),
                ..default()
            };
            let mut spawned = parent.spawn(Contents(panel));
            match window.pane {
                true => spawned.insert((
                    pane(Node {
                        overflow: Overflow::scroll_y(),
                        ..node
                    }),
                    ScrollArea,
                    ScrollPosition::default(),
                )),
                false => spawned.insert(node),
            };
            contents = spawned.id();
            parent
                .spawn(Node {
                    justify_content: JustifyContent::Center,
                    ..default()
                })
                .with_children(|row| {
                    let mut close = row.spawn(ui::button("Close", Font::Hud));
                    let button = close.id();
                    let close = &mut close.commands_mut().entity(button);
                    controls::draws(close, HudControl::Close(panel));
                });
        })
        .id();
    (spawned, contents)
}

/// A darker pane in a window, for a list to go in.
pub fn pane(node: Node) -> impl Bundle {
    ui::panel(
        Surface::Slot,
        Node {
            padding: UiRect::all(px(8)),
            ..node
        },
    )
}

/// What opening and closing the panels reads and changes.
#[derive(bevy::ecs::system::SystemParam)]
pub struct Toggling<'w, 's> {
    displays: ResMut<'w, Displays>,
    orders: ResMut<'w, Orders>,
    windows: Query<'w, 's, (&'static PanelWindow, &'static mut Node)>,
    loaded: Option<Res<'w, crate::Loaded>>,
    sounds: Option<ResMut<'w, Sounds>>,
    time: Res<'w, Time>,
    real: Res<'w, Time<Real>>,
}

/// What a layout gives the sounds of a panel opening and closing as.
const OPENING: &str = "set_sound";
const CLOSING: &str = "unset_sound";

/// How long after one panel's sound another's goes unheard, in real
/// seconds ([sounds#panel-sound-spacing]).
///
/// [sounds#panel-sound-spacing]: ../../../docs/spec/sounds.toml
const SPACING: f64 = 0.25;

impl Toggling<'_, '_> {
    /// Opens `panel`, or closes it if it's up.
    pub fn toggle(&mut self, panel: Panel) {
        match self.displays.is_open(panel) {
            true => self.close(),
            false => self.open(panel),
        }
    }

    /// Opens `panel` in place of whichever is up, holding the match still
    /// if it wasn't already, unless it plays on beside them.
    pub fn open(&mut self, panel: Panel) {
        let was = self.displays.open;
        if let Some(was) = was {
            self.sound(was, CLOSING);
        }
        self.sound(panel, OPENING);
        let displays = &mut *self.displays;
        if !displays.side_panel && displays.open.is_none() {
            // A multiplayer match, even one hosted here, is other people's too,
            // and plays on.
            displays.paused_it = !self.orders.pausing() && !self.orders.multiplayer();
            if !self.orders.multiplayer() {
                self.orders.act(Action::Pause(true));
            }
        }
        displays.open = Some(panel);
        self.show();
    }

    /// Closes whichever panel's up, letting the match go on if opening it
    /// held it.
    pub fn close(&mut self) {
        let Some(was) = self.displays.open.take() else {
            return;
        };
        self.sound(was, CLOSING);
        if std::mem::take(&mut self.displays.paused_it) {
            self.orders.act(Action::Pause(false));
        }
        self.show();
    }

    /// Plays the sound `panel`'s layout gives as `key`, if it gives one,
    /// unless a panel's has only just played.
    fn sound(&mut self, panel: Panel, key: &str) {
        let (Some(loaded), Some(sounds)) = (&self.loaded, &mut self.sounds) else {
            return;
        };
        let Some(audio) = panel.sound(&loaded.game, key) else {
            return;
        };
        let now = self.real.elapsed_secs_f64();
        if (self.displays.sounded).is_none_or(|then| now - then >= SPACING) {
            self.displays.sounded = Some(now);
            sounds.interface(&self.time, &audio);
        }
    }

    fn show(&mut self) {
        for (PanelWindow(panel), mut node) in &mut self.windows {
            crate::ui::show(&mut node, self.displays.is_open(*panel));
        }
    }
}

/// Opens or closes the panels as asked: a panel's own close, or closing
/// whatever's up, closes it, and a panel's button opens it or, up, closes
/// it.
fn keys(mut intents: MessageReader<Intent>, mut toggling: Toggling) {
    let asked = Asked::read(&mut intents);
    let windowed = |panel: Panel| (toggling.windows.iter()).any(|(w, _)| w.0 == panel);
    let wants = |name: &str| asked.wants(name);
    if let Some(open) = toggling.displays.open
        && (wants(open.keys().1) || wants(CLOSE_ALL))
    {
        toggling.close();
        return;
    }
    let panel = (PANELS.iter()).find(|&&p| wants(p.keys().0) && windowed(p));
    if let Some(&panel) = panel {
        toggling.toggle(panel);
    }
}

/// The path of our interface's icon `name`, such as one white on clear for a
/// button to tint.
pub fn icon(name: &str) -> String {
    format!("UI/Modern/Icons/{name}.svg")
}

/// An image node showing the icon at a path in the data, an SVG drawn
/// again whenever its size on screen changes, so it's never scaled.
#[derive(Component)]
#[require(ImageNode)]
pub struct Icon {
    path: String,
    /// The height in physical pixels it was last drawn at.
    drawn: u32,
}

impl Icon {
    pub fn new(path: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            drawn: 0,
        }
    }
}

/// The icons drawn so far, by path, each at the height it was last drawn
/// at, kept from one match to the next. Only the last is kept, so scaling
/// the interface through many sizes doesn't keep a drawing at each.
#[derive(Resource, Default)]
pub struct Icons(HashMap<String, (u32, Handle<Image>)>);

impl Icons {
    /// The image at `path` in `game`, an SVG drawn `height` texels down
    /// and anything else at its own size, blank if it isn't there or
    /// won't decode.
    pub fn get(
        &mut self,
        game: &GameData,
        path: &str,
        height: u32,
        images: &mut Assets<Image>,
        formats: CompressedImageFormats,
    ) -> Handle<Image> {
        let height = if textures::is_svg(path) { height } else { 0 };
        if let Some((drawn, image)) = self.0.get(path)
            && *drawn == height
        {
            return image.clone();
        }
        let image = textures::read_at(game, path, height, formats, true);
        let image = image.map_or(TRANSPARENT_IMAGE_HANDLE, |i| images.add(i));
        self.0.insert(path.to_string(), (height, image.clone()));
        image
    }
}

/// Draws each [`Icon`] at its size on screen, once it's laid out and
/// again whenever that changes, as when the interface is scaled.
fn draw_icons(
    loaded: Option<Res<crate::Loaded>>,
    formats: Res<bevy::image::CompressedImageFormatSupport>,
    mut cache: ResMut<Icons>,
    mut images: ResMut<Assets<Image>>,
    mut icons: Query<(&mut Icon, &ComputedNode, &mut ImageNode), Changed<ComputedNode>>,
) {
    let Some(loaded) = loaded else {
        return;
    };
    for (mut icon, node, mut image) in &mut icons {
        let height = node.size().y.round() as u32;
        if height == 0 || height == icon.drawn {
            continue;
        }
        icon.drawn = height;
        image.image = cache.get(&loaded.game, &icon.path, height, &mut images, formats.0);
    }
}

#[cfg(test)]
mod tests {

    use bevy::state::app::StatesPlugin;
    use data::Hotkey;

    use super::*;
    use crate::intent::Asks;
    use crate::keys::Bindings;
    use crate::pause::{self, PausePlugin};

    fn hotkey(chord: &str, target: &str, command: Option<&str>) -> Hotkey {
        Hotkey {
            chord: chord.into(),
            target: target.into(),
            command: command.map(str::to_string),
        }
    }

    fn app() -> App {
        let hotkeys = [
            hotkey("f2", "ButtonTechnology", None),
            hotkey("f3", "ButtonMessageLog", None),
            hotkey("f2", "TechnologyDisplay", Some("TechnologyDisplayClose")),
            hotkey("f3", "SideMessageLogPanel", Some("MessageLogToggle")),
            hotkey("esc", "TechnologyDisplay", Some("TechnologyDisplayClose")),
            hotkey("esc", pause::MENU, None),
            hotkey("backspace", "TechnologyDisplay|1", Some(CLOSE_ALL)),
            hotkey("m", "game|action|verify", Some(MOVE)),
        ];
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, PausePlugin))
            .insert_state(Screen::Match)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<crate::actions::Page>()
            .init_resource::<crate::special_ops::Armed>()
            .init_resource::<crate::Focus>()
            .init_resource::<Displays>()
            .init_resource::<Orders>()
            .insert_resource(Bindings::new(&hotkeys, &data::Strings::default()))
            .add_message::<Intent>()
            .init_resource::<Sent>()
            .add_observer(crate::intent::send)
            .add_systems(
                Update,
                (
                    crate::keys::send.run_if(crate::keys_heard),
                    (keys, record).chain().after(pause::Toggle),
                )
                    .chain(),
            );
        for panel in [Panel::Technologies, Panel::MessageLog] {
            app.world_mut().spawn((PanelWindow(panel), Node::default()));
        }
        app.update();
        app
    }

    fn press(app: &mut App, key: KeyCode) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.press(key);
        app.update();
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(key);
        keys.clear();
    }

    fn open(app: &App) -> Option<Panel> {
        app.world().resource::<Displays>().open
    }

    const MOVE: &str = "ActorCommand move";

    /// Every intent sent so far.
    #[derive(Resource, Default)]
    struct Sent(Vec<String>);

    fn record(mut intents: MessageReader<Intent>, mut sent: ResMut<Sent>) {
        sent.0.extend(intents.read().map(|i| i.0.clone()));
    }

    fn sent(app: &App, name: &str) -> bool {
        app.world().resource::<Sent>().0.iter().any(|s| s == name)
    }

    #[test]
    fn a_panel_keeps_the_match_keys_to_itself() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        press(&mut app, KeyCode::KeyM);
        assert!(!sent(&app, MOVE));
        press(&mut app, KeyCode::Backspace);
        press(&mut app, KeyCode::KeyM);
        assert!(sent(&app, MOVE));
    }

    #[test]
    fn a_panels_own_keys_go_unheard_while_it_is_down() {
        let mut app = app();
        press(&mut app, KeyCode::Backspace);
        assert!(!sent(&app, CLOSE_ALL));
    }

    #[test]
    fn the_pause_menu_keeps_the_keys() {
        let mut app = app();
        press(&mut app, KeyCode::Escape);
        assert!(!app.world_mut().run_system_cached(pause::closed).unwrap());
        press(&mut app, KeyCode::KeyM);
        press(&mut app, KeyCode::F2);
        assert!(!sent(&app, MOVE) && open(&app).is_none());
    }

    /// By [message-boxes#modal].
    ///
    /// [message-boxes#modal]: ../../../docs/spec/message-boxes.toml
    #[test]
    fn a_message_box_keeps_the_keys() {
        let mut app = app();
        let asked = app.world_mut().spawn(crate::confirm::Question).id();
        for key in [KeyCode::Escape, KeyCode::KeyM, KeyCode::F2] {
            press(&mut app, key);
        }
        assert!(app.world_mut().run_system_cached(pause::closed).unwrap());
        assert!(!sent(&app, MOVE) && open(&app).is_none());
        app.world_mut().despawn(asked);
        press(&mut app, KeyCode::KeyM);
        assert!(sent(&app, MOVE), "the match has them back");
    }

    #[test]
    fn its_button_asks_as_its_key_does() {
        let mut app = app();
        let button = app.world_mut().spawn(Asks::new("ButtonTechnology")).id();
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: button });
        app.update();
        assert!(open(&app) == Some(Panel::Technologies));
    }

    #[test]
    fn a_panel_opens_only_where_it_has_a_window() {
        let mut app = app();
        let press = |app: &mut App| {
            let button = app.world_mut().spawn(Asks::new(crate::politics::BUTTON));
            let entity = button.id();
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity });
            app.update();
        };
        press(&mut app);
        assert!(open(&app).is_none());
        let window = (PanelWindow(Panel::Politics), Node::default());
        app.world_mut().spawn(window);
        press(&mut app);
        assert!(open(&app) == Some(Panel::Politics) && paused(&app));
        press(&mut app);
        assert!(open(&app).is_none() && !paused(&app));
        // Esc closes it though the hotkey files give it no key.
        press(&mut app);
        super::tests::press(&mut app, KeyCode::Escape);
        assert!(open(&app).is_none() && !paused(&app));
        let menu = app.world_mut().run_system_cached(pause::closed);
        assert!(menu.unwrap());
    }

    fn paused(app: &App) -> bool {
        app.world().resource::<Orders>().pausing()
    }

    #[test]
    fn its_key_opens_and_closes_it_pausing_the_match() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        assert!(open(&app) == Some(Panel::Technologies) && paused(&app));
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && !paused(&app));
        press(&mut app, KeyCode::F2);
        press(&mut app, KeyCode::Backspace);
        assert!(open(&app).is_none() && !paused(&app));
    }

    #[test]
    fn another_panels_key_opens_it_in_its_place() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        press(&mut app, KeyCode::F3);
        assert!(open(&app) == Some(Panel::MessageLog) && paused(&app));
        press(&mut app, KeyCode::F3);
        assert!(open(&app).is_none() && !paused(&app));
    }

    #[test]
    fn escape_closes_it_without_opening_the_menu() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        press(&mut app, KeyCode::Escape);
        assert!(open(&app).is_none() && !paused(&app));
        let menu = app.world_mut().run_system_cached(pause::closed);
        assert!(menu.unwrap());
    }

    #[test]
    fn the_wheel_over_a_panel_never_reaches_the_map() {
        // `interface#side-panel-plays-on`
        use bevy::ecs::system::RunSystemOnce;
        let mut world = World::new();
        let window = world.spawn(PanelWindow(Panel::Settlements)).id();
        let inside = world.spawn((Blocks, ChildOf(window))).id();
        let mut left = |open, cursor_over| {
            world.insert_resource(Displays { open, ..default() });
            world.insert_resource(AccumulatedMouseScroll {
                delta: Vec2::Y,
                ..default()
            });
            let pointer = RelativeCursorPosition {
                cursor_over,
                ..default()
            };
            world.entity_mut(inside).insert(pointer);
            world.run_system_once(keep_wheel).unwrap();
            world.resource::<AccumulatedMouseScroll>().delta.y
        };
        assert_eq!(left(Some(Panel::Settlements), true), 0.0);
        assert_eq!(left(Some(Panel::Settlements), false), 1.0);
        assert_eq!(left(None, true), 1.0);
    }

    #[test]
    fn the_match_plays_on_beside_a_side_panels_pages() {
        // `interface#side-panel-plays-on`, `interface#side-panel-open-close`
        let mut app = app();
        let pages = [
            (KeyCode::F1, "f1", Panel::Settlements, "CityManagement"),
            (KeyCode::F2, "f2", Panel::Technologies, "TechnologyDisplay"),
            (KeyCode::F3, "f3", Panel::Politics, "PoliticsDisplay"),
            (
                KeyCode::F4,
                "f4",
                Panel::MessageLog,
                "SidePanelMessageLogPanel",
            ),
            (KeyCode::F5, "f5", Panel::Objectives, "ObjectivesDisplay"),
        ];
        let mut hotkeys = vec![
            hotkey("esc", pause::MENU, None),
            hotkey("m", "game|action|verify", Some(MOVE)),
        ];
        for (_, chord, panel, place) in pages {
            hotkeys.push(hotkey(chord, panel.keys().0, None));
            hotkeys.push(hotkey("backspace", &format!("{place}|1"), Some(CLOSE_ALL)));
            app.world_mut().spawn((PanelWindow(panel), Node::default()));
        }
        app.insert_resource(Bindings::new(&hotkeys, &data::Strings::default()));
        app.world_mut().resource_mut::<Displays>().side_panel = true;
        for (key, _, panel, _) in pages {
            press(&mut app, key);
            assert!(open(&app) == Some(panel) && !paused(&app), "{panel:?}");
            app.world_mut().resource_mut::<Sent>().0.clear();
            press(&mut app, KeyCode::KeyM);
            assert!(sent(&app, MOVE), "{panel:?}");
            // Esc is the game menu's, as with no page up.
            press(&mut app, KeyCode::Escape);
            assert!(open(&app) == Some(panel), "{panel:?}");
            assert!(!app.world_mut().run_system_cached(pause::closed).unwrap());
            press(&mut app, KeyCode::Escape);
            press(&mut app, KeyCode::Backspace);
            assert!(open(&app).is_none() && !paused(&app), "{panel:?}");
            press(&mut app, key);
            press(&mut app, key);
            assert!(open(&app).is_none(), "{panel:?}");
            // Left up for the next to take its place.
            press(&mut app, key);
        }
    }

    #[test]
    fn a_pause_is_left_alone_by_a_side_panels_pages() {
        // `interface#side-panel-plays-on`
        let mut app = app();
        app.world_mut().resource_mut::<Displays>().side_panel = true;
        ask(&mut app, Action::Pause(true));
        for _ in 0..2 {
            press(&mut app, KeyCode::F2);
            assert!(paused(&app));
        }
    }

    #[test]
    fn it_leaves_a_multiplayer_match_playing() {
        let mut app = app();
        let (_host, orders, _) = crate::orders::testing::joined(&[1]);
        app.insert_resource(orders);
        press(&mut app, KeyCode::F2);
        assert!(open(&app) == Some(Panel::Technologies) && !paused(&app));
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && !paused(&app));
    }

    #[test]
    fn closing_it_leaves_a_match_paused_before_it_opened() {
        let mut app = app();
        (app.world_mut().resource_mut::<Orders>()).act(Action::Pause(true));
        press(&mut app, KeyCode::F2);
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && paused(&app));
    }

    /// Asks for `action` as the pause key or button would.
    fn ask(app: &mut App, action: Action) {
        let world = app.world_mut();
        world.resource_scope(|world, mut orders: Mut<Orders>| {
            let mut displays = world.resource_mut::<Displays>();
            crate::clock::ask(&mut orders, Some(&mut displays), vec![action]);
        });
    }

    #[test]
    fn a_pause_asked_while_it_was_up_holds_once_it_closes() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        ask(&mut app, Action::Pause(false));
        ask(&mut app, Action::Pause(true));
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && paused(&app));
    }

    #[test]
    fn an_unpause_asked_while_it_was_up_holds_once_it_closes() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        ask(&mut app, Action::Pause(false));
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && !paused(&app));
    }

    #[test]
    fn closing_it_leaves_a_match_paused_while_it_was_up() {
        let mut app = app();
        press(&mut app, KeyCode::F2);
        app.world_mut().resource_mut::<Displays>().keep_paused();
        press(&mut app, KeyCode::F2);
        assert!(open(&app).is_none() && paused(&app));
    }
}
