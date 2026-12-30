//! The options, a page over the whole screen that the main menu and the
//! menu over a match both open, and what's chosen in them. What the page
//! offers is described here, and drawn by [`modern`] or [`original`].

use std::collections::HashMap;
use std::ops::RangeInclusive;

use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::Smaa;
use bevy::ecs::system::{NonSendMarker, SystemParam};
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};
use bevy::window::{
    Monitor, MonitorSelection, OnMonitor, PrimaryMonitor, PrimaryWindow, RawHandleWrapper,
    VideoModeSelection, WindowMode, WindowResized,
};
use bevy::winit::WINIT_WINDOWS;
use raw_window_handle::RawDisplayHandle;
use serde::{Deserialize, Serialize};
use tgdata::{GameData, HotkeyConfiguration, Id, OptionsDialog};
use tgrender::camera::RtsCamera;
use tgsim::Action;

use crate::components::{Control, ControlOf, Level};
use crate::confirm::{self, Confirming};
use crate::drawn::{self, Draws};
use crate::effects::{DamageNumbers, ObjectNames};
use crate::fields::Field;
use crate::hud::{Hud, InMatch};
use crate::messages::{self, LogSettings, Notification};
use crate::orders::Orders;
use crate::placing::AutoPlacing;
use crate::scrolling::{CameraRotation, CameraZoom, ScrollSpeed};
use crate::sound::{Channel, Sounds, Volumes};
use crate::supply::Border;
use crate::times::Elapsed;
use crate::ui::{Chosen, Tooltips, layer, slug};
use crate::ui_scale::{UI_SCALES, UiScaleSetting};
use crate::{Nickname, NicknameSet, Screen, Sim};

mod modern;
mod original;

const UI_SCALE_HINT: &str =
    "A match played with the original interface scales with its view instead.";
const AUTO_PLACE: &str = "options_dialog_Child_text_10";

/// What the player has chosen, and what there is to choose from.
#[derive(Resource)]
pub struct Options {
    /// The sets of hotkeys the game has, as it lists them.
    configurations: Vec<HotkeyConfiguration>,
    /// The id of the set in use.
    hotkeys: Option<Id>,
    /// The speeds a match may be played at, as powers of two.
    speeds: RangeInclusive<f32>,
    /// How far the slider for them moves at least.
    step: f32,
    /// The one Defaults sets.
    speed: f32,
    /// Which game events the player can choose to be told of.
    notifications: Vec<Notification>,
    /// Whether there are names over things to show or hide, and structures
    /// for the game to place itself.
    names: bool,
    places: bool,
    /// What the game calls each setting, tab and group, where it has words
    /// for it.
    captions: HashMap<Setting, String>,
    tabs: HashMap<Tab, String>,
    titles: HashMap<Group, String>,
    /// What the game calls the ends of its sliders.
    ends: Ends,
    /// What the game's buttons for all of the options say.
    buttons: [(Does, String); 3],
    /// The game's question before Defaults.
    reset: String,
}

struct Ends {
    slow: String,
    fast: String,
    near: String,
    far: String,
}

impl Options {
    /// The game's own choices.
    pub fn new(game: &GameData, notifications: Vec<Notification>) -> Self {
        let strings = game.strings();
        let configurations = game.hotkey_configurations(&strings);
        let named = game.default_hotkey_configuration();
        let mut options = Options::of(configurations, named, &strings);
        options.notifications = notifications;
        options.speeds = game.game_speeds();
        options.step = game.game_speed_step().unwrap_or(options.step);
        options.speed = game.default_game_speed();
        options.names = game.offers_object_names();
        options.places = game.places_structures().is_some();
        if let Some(dialog) = &*game.options_dialog() {
            options.name(dialog, &strings);
        }
        options
    }

    /// With `named` the set of hotkeys in use, or the first where there's
    /// no such set.
    pub fn of(
        configurations: Vec<HotkeyConfiguration>,
        named: Option<Id>,
        strings: &tgdata::Strings,
    ) -> Self {
        let known = named.filter(|id| configurations.iter().any(|c| c.id == *id));
        let said = crate::ui::said(strings);
        // The game may offer to place structures without a switch for it.
        let place = said(AUTO_PLACE, Setting::AutoPlacing.called());
        Options {
            hotkeys: known.or_else(|| configurations.first().map(|c| c.id.clone())),
            configurations,
            speeds: -2.0..=2.0,
            step: 0.5,
            speed: 0.0,
            notifications: Vec::new(),
            names: true,
            places: true,
            captions: [(Setting::AutoPlacing, place)].into(),
            tabs: HashMap::new(),
            titles: HashMap::new(),
            ends: Ends {
                slow: said("options_slow", "Slow"),
                fast: said("options_fast", "Fast"),
                near: said("options_in", "In"),
                far: said("options_out", "Out"),
            },
            buttons: Does::ALL.map(|does| (does, said(does.said(), does.called()))),
            reset: said("ui_game_confirm_reset_options", "Reset Options?"),
        }
    }

    /// Calls everything what the game's own dialog does.
    fn name(&mut self, dialog: &OptionsDialog, strings: &tgdata::Strings) {
        for tab in Tab::ALL {
            let button = dialog.0.child(tab.widget());
            // Each is "... Options", which the page's title already says.
            if let Some(said) = button.and_then(|b| b.tooltip(strings).1) {
                let said = said.strip_suffix(" Options").unwrap_or(&said);
                self.tabs.insert(tab, said.to_string());
            }
        }
        for group in Group::ALL {
            for setting in group.settings(self) {
                let Some(widget) = setting.widget(self).map(str::to_string) else {
                    continue;
                };
                // The first's, as the others can be from panels of their own.
                if let Some(title) = dialog.title(&widget) {
                    let title = || strings.localized(title);
                    self.titles.entry(group).or_insert_with(title);
                }
                if let Some(caption) = dialog.caption(&widget) {
                    self.captions.insert(setting, strings.localized(caption));
                }
            }
        }
    }

    /// The set of hotkeys in use, if the game has any.
    pub fn hotkeys(&self) -> Option<&HotkeyConfiguration> {
        let chosen = self.hotkeys.as_ref()?;
        self.configurations.iter().find(|c| c.id == *chosen)
    }

    /// Uses the set of hotkeys with the id `id`, if the game has one.
    pub fn choose_hotkeys(&mut self, id: &str) {
        if let Some(c) = self.configurations.iter().find(|c| c.id.as_str() == id) {
            self.hotkeys = Some(c.id.clone());
        }
    }

    /// The nearest speed the slider can be left at to `power`, both as
    /// powers of two.
    fn speed(&self, power: f32) -> f32 {
        let nearest = (power / self.step).round() * self.step;
        nearest.clamp(*self.speeds.start(), *self.speeds.end())
    }

    fn caption(&self, setting: Setting) -> &str {
        match (setting, self.captions.get(&setting)) {
            (_, Some(caption)) => caption,
            (Setting::Notification(i), None) => &self.notifications[i].label,
            (_, None) => setting.called(),
        }
    }

    fn tab(&self, tab: Tab) -> &str {
        self.tabs.get(&tab).map_or(tab.called(), String::as_str)
    }

    /// Every setting offered, on whichever tab.
    fn settings(&self) -> Vec<Setting> {
        let groups = Group::ALL.into_iter();
        groups.flat_map(|g| g.settings(self)).collect()
    }

    fn title(&self, group: Group) -> &str {
        self.titles
            .get(&group)
            .map_or(group.called(), String::as_str)
    }
}

/// The options shown: those of the game, of how it's drawn, of how it
/// sounds, or of playing with others. The options open again on those they
/// were left on.
#[derive(Resource, Default, PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum Tab {
    #[default]
    Game,
    Video,
    Audio,
    Network,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Game, Tab::Video, Tab::Audio, Tab::Network];

    fn id(self) -> &'static str {
        match self {
            Tab::Game => "options.tab.game",
            Tab::Video => "options.tab.video",
            Tab::Audio => "options.tab.audio",
            Tab::Network => "options.tab.network",
        }
    }

    /// What it's called where the game doesn't say.
    fn called(self) -> &'static str {
        match self {
            Tab::Game => "Gameplay",
            Tab::Video => "Video",
            Tab::Audio => "Audio",
            Tab::Network => "Network",
        }
    }

    /// The button that shows it in the game's own dialog.
    fn widget(self) -> &'static str {
        match self {
            Tab::Game => "ShowGameplayButton",
            Tab::Video => "ShowVideoButton",
            Tab::Audio => "ShowAudioButton",
            Tab::Network => "ShowNetworkButton",
        }
    }
}

/// Settings shown together, under a title.
#[derive(PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum Group {
    Game,
    MessageLog,
    Ui,
    Notifications,
    Extras,
    Basic,
    Volume,
    Sounds,
    Lan,
}

impl Group {
    const ALL: [Group; 9] = [
        Group::Game,
        Group::MessageLog,
        Group::Ui,
        Group::Notifications,
        Group::Extras,
        Group::Basic,
        Group::Volume,
        Group::Sounds,
        Group::Lan,
    ];

    fn tab(self) -> Tab {
        match self {
            Group::Game | Group::MessageLog | Group::Ui => Tab::Game,
            Group::Notifications | Group::Extras => Tab::Game,
            Group::Basic => Tab::Video,
            Group::Volume | Group::Sounds => Tab::Audio,
            Group::Lan => Tab::Network,
        }
    }

    /// What it's called where the game doesn't say.
    fn called(self) -> &'static str {
        match self {
            Group::Game => "Game",
            Group::MessageLog => "Message Log",
            Group::Ui => "UI",
            Group::Notifications => "Notifications",
            Group::Extras => "Auxiliaries",
            Group::Basic => "Basic",
            Group::Volume => "Volume",
            Group::Sounds => "Sounds",
            Group::Lan => "LAN",
        }
    }

    /// The settings in it, of those `options` offers.
    fn settings(self, options: &Options) -> Vec<Setting> {
        use Setting::*;
        let all = match self {
            Group::Game => vec![GameSpeed, ScrollSpeed, Zoom, Hotkeys],
            Group::MessageLog => vec![LogFade, LogLines],
            Group::Ui => vec![
                Rotation,
                ShowTooltips,
                Confirmations,
                Names,
                Setting::AutoPlacing,
            ],
            Group::Notifications => (0..options.notifications.len()).map(Notification).collect(),
            Group::Extras => vec![Damage, SupplyBorder, ElapsedTime],
            Group::Basic => vec![Window, Resolution, Smoothing, UiScale, Interface],
            Group::Volume => Channel::ALL.map(Volume).to_vec(),
            Group::Sounds => vec![ChatSounds, Replies],
            Group::Lan => vec![Nickname],
        };
        let offered = |s: &Setting| match s {
            Names => options.names,
            Setting::AutoPlacing => options.places,
            _ => true,
        };
        all.into_iter().filter(offered).collect()
    }
}

/// Something the options set, on the control that sets it.
#[derive(Component, PartialEq, Eq, Hash, Clone, Copy, Debug)]
enum Setting {
    GameSpeed,
    ScrollSpeed,
    Zoom,
    Hotkeys,
    LogFade,
    LogLines,
    Rotation,
    ShowTooltips,
    Confirmations,
    Names,
    AutoPlacing,
    /// By its place in the options'.
    Notification(usize),
    Damage,
    SupplyBorder,
    ElapsedTime,
    Window,
    Resolution,
    Smoothing,
    UiScale,
    Interface,
    Volume(Channel),
    ChatSounds,
    Replies,
    Nickname,
}

/// How a [`Setting`] is set.
#[derive(PartialEq, Clone, Copy, Debug)]
enum Kind {
    /// On or off.
    Switch,
    /// By a [`Level`].
    Slider,
    /// From a list that opens under it.
    List,
    /// By typing.
    Text,
}

impl Setting {
    fn kind(self) -> Kind {
        use Setting::*;
        match self {
            GameSpeed | ScrollSpeed | Zoom | LogFade | LogLines | Volume(_) => Kind::Slider,
            Hotkeys | Window | Resolution | Smoothing | UiScale | Interface => Kind::List,
            Nickname => Kind::Text,
            _ => Kind::Switch,
        }
    }

    /// Whether Defaults sets it: not what would change the window or the
    /// interface under the player.
    fn has_default(self) -> bool {
        use Setting::*;
        !matches!(self, Window | Resolution | UiScale | Interface | Nickname)
    }

    /// What its control is called.
    fn id(self, options: &Options) -> String {
        use Setting::*;
        let id = match self {
            GameSpeed => "options.game-speed",
            ScrollSpeed => "options.camera-scroll-speed",
            Zoom => "options.camera-zoom",
            Hotkeys => "options.hotkeys",
            LogFade => "options.message-log.fade",
            LogLines => "options.message-log.lines",
            Rotation => "options.camera-rotation",
            ShowTooltips => "options.tooltips",
            Confirmations => "options.confirmation-dialogs",
            Names => "options.names",
            Setting::AutoPlacing => "options.auto-place-structures",
            Notification(i) => {
                let label = &options.notifications[i].label;
                return format!("options.notification.{}", slug(label));
            }
            Damage => "options.damage-numbers",
            SupplyBorder => "options.supply-border",
            ElapsedTime => "options.elapsed-game-time",
            Window => "options.display",
            Resolution => "options.resolution",
            Smoothing => "options.anti-aliasing",
            UiScale => "options.ui-scale",
            Interface => "options.hud",
            Volume(Channel::Main) => "options.volume.main",
            Volume(Channel::Fx) => "options.volume.fx",
            Volume(Channel::Speech) => "options.volume.speech",
            Volume(Channel::Music) => "options.volume.music",
            ChatSounds => "options.sound.chat",
            Replies => "options.sound.replies",
            Nickname => "options.nickname",
        };
        id.into()
    }

    /// What it's called where the game doesn't say.
    fn called(self) -> &'static str {
        use Setting::*;
        match self {
            GameSpeed => "Game Speed",
            ScrollSpeed => "Camera Scroll Speed",
            Zoom => "Camera Zoom",
            Hotkeys => "Hotkeys",
            LogFade => "Message Log Fade",
            LogLines => "Maximum Message Lines",
            Rotation => "Camera Rotation",
            ShowTooltips => "Tooltips",
            Confirmations => "Confirmation Dialogs",
            Names => "Names",
            Setting::AutoPlacing => "Auto-Place Structures",
            Notification(_) => "Notification",
            Damage => "Damage Numbers",
            SupplyBorder => "Supply Border",
            ElapsedTime => "Elapsed Game Time",
            Window => "Window",
            Resolution => "Resolution",
            Smoothing => "Anti-aliasing",
            UiScale => "Interface Scale",
            Interface => "Interface",
            Volume(Channel::Main) => "Main Volume",
            Volume(Channel::Fx) => "FX Volume",
            Volume(Channel::Speech) => "Speech Volume",
            Volume(Channel::Music) => "Music Volume",
            ChatSounds => "Chat Notification",
            Replies => "Unit Acknowledgement",
            Nickname => "Nickname",
        }
    }

    /// What sets it in the game's own dialog, if anything does.
    fn widget(self, options: &Options) -> Option<&str> {
        use Setting::*;
        Some(match self {
            GameSpeed => "GameSpeedSlider",
            ScrollSpeed => "CameraScrollSlider",
            Zoom => "CameraZoomSlider",
            Hotkeys => "DropDownHotkeySelect",
            LogFade => "MessageLogFadeTimeSlider",
            LogLines => "MessageLogMaximumLinesSlider",
            Rotation => "ToggleCameraRotate",
            ShowTooltips => "ToggleToolTips",
            Confirmations => "ToggleConfirmationDialog",
            Names => "ToggleShowVFXObjectName",
            Setting::AutoPlacing => "ToggleStructureAutoPlace",
            Notification(i) => &options.notifications[i].name,
            Damage => "ToggleDamageNumbers",
            SupplyBorder => "ToggleZoneSupply",
            ElapsedTime => "ToggleElapsedGameTime",
            Window | Smoothing | UiScale | Interface => return None,
            Resolution => "DropDownResolution",
            Volume(Channel::Main) => "AudioMainVolumeSlider",
            Volume(Channel::Fx) => "AudioFXVolumeSlider",
            Volume(Channel::Speech) => "AudioSpeechVolumeSlider",
            Volume(Channel::Music) => "AudioMusicVolumeSlider",
            ChatSounds => "ToggleChatSounds",
            Replies => "ToggleUnitAcknowledgement",
            Nickname => "NetworkLanNicknameEditbox",
        })
    }
}

/// The options, over the whole screen, described by the controls on it.
#[derive(Component)]
#[require(Before)]
pub struct Page;

/// On a [`Page`], the interface that drew it.
#[derive(Component)]
struct DrawnBy(Hud);

/// On a control, the [`Tab`] it shows.
#[derive(Component)]
struct Shows(Tab);

/// On a control for all of the options, what it does.
#[derive(Component, PartialEq, Eq, Clone, Copy, Debug)]
enum Does {
    /// Puts them back to the game's own.
    Defaults,
    /// Leaves them as they are.
    Ok,
    /// Puts back what's been changed on this page, and leaves.
    Cancel,
}

impl Does {
    /// In the order the game has them.
    const ALL: [Does; 3] = [Does::Defaults, Does::Ok, Does::Cancel];

    fn id(self) -> &'static str {
        match self {
            Does::Defaults => "options.defaults",
            Does::Ok => "options.ok",
            Does::Cancel => "options.cancel",
        }
    }

    /// The button that does it in the game's own dialog.
    fn widget(self) -> &'static str {
        match self {
            Does::Defaults => "OptionsButtonDefaults",
            Does::Ok => "OptionsButtonOK",
            Does::Cancel => "OptionsButtonCancel",
        }
    }

    /// The string the game has for it.
    fn said(self) -> &'static str {
        match self {
            Does::Defaults => "options_dialog_OptionsButtonDefaults_Client_View_text",
            Does::Ok => "options_dialog_OptionsButtonOK_Client_View_text",
            Does::Cancel => "options_dialog_OptionsButtonCancel_Client_View_text",
        }
    }

    /// What it's called where the game doesn't say.
    fn called(self) -> &'static str {
        match self {
            Does::Defaults => "Defaults",
            Does::Ok => "Ok",
            Does::Cancel => "Cancel",
        }
    }
}

/// What a [`Setting`] is set to.
#[derive(Clone, PartialEq, Debug)]
enum Value {
    On(bool),
    /// Of a slider's, in what it's kept in rather than how far along.
    At(f32),
    Picked(Pick),
    /// The window's mode and size, which choosing either can change, and
    /// the size it has out of the modes that take the whole screen.
    Screened(Display, Vec2, Option<Vec2>),
    /// What the player goes by, and whether they've said so.
    Called(Nickname, NicknameSet),
}

/// On a [`Page`], what each setting changed on it was before, which outlasts
/// the page being drawn again.
#[derive(Component, Default)]
struct Before(HashMap<Setting, Value>);

/// What the settings are before the player has chosen any.
#[derive(Resource, Default)]
struct Stock(HashMap<Setting, Value>);

/// Takes the settings as they stand for the stock ones.
pub fn take_stock(world: &mut World) {
    let taken = world.run_system_cached(|settings: Settings| {
        let mut all = settings.all();
        all.insert(Setting::GameSpeed, Value::At(settings.options.speed));
        all
    });
    match taken {
        Ok(all) => world.insert_resource(Stock(all)),
        Err(e) => warn!("options: no defaults: {e}"),
    }
}

/// What a [`Setting`]'s control sets is called.
#[derive(Component)]
struct Caption(String);

/// Which list of choices is open, by what it sets.
#[derive(Resource, Default, PartialEq, Clone, Copy, Debug)]
struct Open(Option<Setting>);

/// On a control that's one of the open list's choices, what it chooses.
#[derive(Component, Clone, PartialEq, Debug)]
enum Pick {
    Hotkeys(Id),
    Window(Display),
    Resolution(UVec2),
    Smoothing(AntiAliasing),
    UiScale(f32),
    Interface(Hud),
}

/// On what's drawn of a list of choices: what opens it, or the list.
#[derive(Component, Clone, Copy)]
struct InList;

/// The [`Field`] the player's nickname is typed in, with the nickname from
/// before typing, which stands while what's typed is no name.
#[derive(Component)]
struct NicknameBox(String);

/// How the window takes the screen.
#[derive(PartialEq, Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    /// With a frame, at the size chosen.
    Windowed,
    /// Without a frame, covering the screen at the size the screen is
    /// already: switching to or from other windows is quick, as nothing
    /// changes the screen's own mode.
    Borderless,
    /// Taking the screen for itself, in the screen's mode.
    Fullscreen,
}

impl Display {
    const ALL: [Display; 3] = [Display::Windowed, Display::Borderless, Display::Fullscreen];

    fn name(self) -> &'static str {
        match self {
            Display::Windowed => "Windowed",
            Display::Borderless => "Borderless",
            Display::Fullscreen => "Fullscreen",
        }
    }

    pub fn of(mode: WindowMode) -> Self {
        match mode {
            WindowMode::Windowed => Display::Windowed,
            WindowMode::BorderlessFullscreen(_) => Display::Borderless,
            WindowMode::Fullscreen(..) => Display::Fullscreen,
        }
    }

    pub fn mode(self) -> WindowMode {
        self.mode_on(MonitorSelection::Current)
    }

    /// As [`mode`](Self::mode), on the screen `on` rather than the one the
    /// window's on.
    pub fn mode_on(self, on: MonitorSelection) -> WindowMode {
        match self {
            Display::Windowed => WindowMode::Windowed,
            Display::Borderless => WindowMode::BorderlessFullscreen(on),
            Display::Fullscreen => WindowMode::Fullscreen(on, VideoModeSelection::Current),
        }
    }
}

/// How the edges of the map's 3D scene are smoothed.
#[derive(Resource, Default, PartialEq, Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AntiAliasing {
    Off,
    /// Four samples to each pixel: the one count every GPU wgpu runs on
    /// takes.
    #[default]
    Msaa,
    Fxaa,
    Smaa,
}

impl AntiAliasing {
    const ALL: [AntiAliasing; 4] = [
        AntiAliasing::Off,
        AntiAliasing::Msaa,
        AntiAliasing::Fxaa,
        AntiAliasing::Smaa,
    ];

    fn name(self) -> &'static str {
        match self {
            AntiAliasing::Off => "Off",
            AntiAliasing::Msaa => "MSAA",
            AntiAliasing::Fxaa => "FXAA",
            AntiAliasing::Smaa => "SMAA",
        }
    }
}

fn hud_name(hud: Hud) -> &'static str {
    match hud {
        Hud::Modern => "Modern",
        Hud::Original => "Original",
    }
}

/// The interface's scales offered, of [`UI_SCALES`].
const UI_SCALE_CHOICES: [f32; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];

/// A scale as the options show it, e.g. `125%`.
fn percentage(scale: f32) -> String {
    format!("{:.0}%", scale * 100.0)
}

/// The window's size before it last took the whole screen, to go back to.
#[derive(Resource, Default)]
pub struct WindowedSize(pub Option<Vec2>);

fn lines_range() -> RangeInclusive<f32> {
    *messages::LINES.start() as f32..=*messages::LINES.end() as f32
}

fn share(range: &RangeInclusive<f32>, value: f32) -> f32 {
    ((value - range.start()) / (range.end() - range.start())).clamp(0.0, 1.0)
}

fn along(range: &RangeInclusive<f32>, share: f32) -> f32 {
    range.start() + (range.end() - range.start()) * share
}

/// The sizes offered for the window, of those the screen has room for
/// with its frame.
const RESOLUTIONS: [(u32, u32); 9] = [
    (1024, 768),
    (1280, 720),
    (1280, 800),
    (1366, 768),
    (1440, 900),
    (1600, 900),
    (1920, 1080),
    (2560, 1440),
    (3840, 2160),
];

/// Whether a window is on Wayland, which has no exclusive fullscreen: asked
/// for, it does nothing.
pub fn on_wayland(handle: &RawHandleWrapper) -> bool {
    matches!(handle.get_display_handle(), RawDisplayHandle::Wayland(_))
}

/// A screen's size in logical pixels, as a window's is given.
pub fn room(monitor: &Monitor) -> UVec2 {
    let size = UVec2::new(monitor.physical_width, monitor.physical_height).as_dvec2();
    (size / monitor.scale_factor).as_uvec2()
}

/// The sizes offered for the window, smallest first, of those smaller than
/// a screen with `room`, which leaves room for its frame.
pub fn fitting(room: Option<UVec2>) -> impl Iterator<Item = UVec2> {
    let sizes = RESOLUTIONS.iter().map(|&(w, h)| UVec2::new(w, h));
    sizes.filter(move |s| room.is_none_or(|room| s.cmplt(room).all()))
}

/// How many steps the scroll speed slider moves in for each 1 of speed, and
/// the zoom slider for each 1 of zoom.
const SCROLL_STEPS: f32 = 10.0;
const ZOOM_STEPS: f32 = 100.0;

fn scroll_tops() -> RangeInclusive<f32> {
    let [lo, hi] = tgdata::CameraScroll::TOPS;
    lo..=hi
}

/// The zooms the slider runs over: the match's view's limits, which it
/// also has from the main menu, where the next match starts at it.
fn zooms() -> RangeInclusive<f32> {
    let (near, far) = tgrender::camera::GAME_ZOOM;
    near..=far
}

/// The value `share` along `range`, to the nearest of `steps` for each 1.
/// Divided last, so a step is the nearest float to it, as saved.
fn stepped(range: &RangeInclusive<f32>, share: f32, steps: f32) -> f32 {
    let to = (along(range, share) * steps).round() / steps;
    to.clamp(*range.start(), *range.end())
}

pub struct OptionsPlugin;

/// Where the page is described and drawn, ahead of whatever keeps what's
/// drawn looking as it stands.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw;

impl Plugin for OptionsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Open>()
            .init_resource::<Stock>()
            .init_resource::<Tab>()
            .init_resource::<AntiAliasing>()
            .init_resource::<WindowedSize>()
            .init_resource::<LogSettings>()
            .init_resource::<CameraRotation>()
            .init_resource::<DamageNumbers>()
            .init_resource::<ScrollSpeed>()
            .init_resource::<CameraZoom>()
            .init_resource::<Tooltips>()
            .init_resource::<Confirming>()
            .add_systems(OnEnter(Screen::Options), screen)
            .add_systems(PreUpdate, follow_window)
            .add_systems(
                Update,
                rename_in_match
                    .run_if(in_state(Screen::Match))
                    .run_if(resource_exists::<crate::orders::Orders>),
            )
            .add_systems(PostUpdate, anti_alias)
            .add_systems(
                Update,
                (
                    // Ahead of the game menu, whose Escape it takes first.
                    // What's typed is taken before a key that leaves.
                    type_nickname.before(crate::pause::Toggle),
                    keys.before(crate::pause::Toggle),
                    close_list,
                    offer,
                    offer_choices,
                    tell,
                    redraw,
                    (modern::draw, modern::lists)
                        .chain()
                        .run_if(up(Hud::Modern)),
                    (
                        // Its videos may not be playing yet, for a page
                        // first drawn in ours.
                        crate::background::start
                            .run_if(in_state(Screen::Options))
                            .run_if(resource_exists::<crate::Data>)
                            .run_if(any_match_filter::<(With<Page>, Without<drawn::Drawn>)>),
                        original::draw,
                        original::list,
                    )
                        .chain()
                        .run_if(up(Hud::Original)),
                )
                    .chain()
                    .in_set(Draw)
                    .before(crate::hud::Draw)
                    .run_if(any_with_component::<Page>),
            );
    }
}

/// The interface the options are drawn in: the match's while there's one,
/// which follows the choice.
fn interface(playing: Option<Res<State<InMatch>>>, chosen: Res<Hud>) -> Hud {
    playing.map_or(*chosen, |playing| playing.get().0)
}

/// Whether the options are drawn in `hud`.
fn up(hud: Hud) -> impl Fn(Option<Res<State<InMatch>>>, Res<Hud>) -> bool + Clone {
    move |playing, chosen| interface(playing, chosen) == hud
}

fn screen(mut commands: Commands, options: Res<Options>) {
    let drawer = crate::hud::original::laid::Drawer;
    commands.spawn((Camera2d, drawer, DespawnOnExit(Screen::Options)));
    let page = page(&mut commands, &options);
    commands.entity(page).insert(DespawnOnExit(Screen::Options));
}

/// Puts the options over the whole screen, on top of whatever's there,
/// until their button to leave them is pressed.
pub fn page(commands: &mut Commands, options: &Options) -> Entity {
    commands.insert_resource(Open(None));
    let page = Node {
        position_type: PositionType::Absolute,
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let page = commands
        .spawn((Page, page, GlobalZIndex(layer::PAGE), crate::ui::Covers))
        .id();
    for tab in Tab::ALL {
        commands
            .spawn((
                Control::new(tab.id(), options.tab(tab)),
                Shows(tab),
                Chosen(false),
                ControlOf(page),
            ))
            .observe(move |_: On<Activate>, mut shown: ResMut<Tab>| {
                shown.set_if_neq(tab);
            });
    }
    for (does, words) in &options.buttons {
        let control = (Control::new(does.id(), words), *does, ControlOf(page));
        let mut control = commands.spawn(control);
        match does {
            Does::Defaults => control.observe(ask_defaults),
            Does::Ok => control.observe(|_: On<Activate>, mut commands: Commands| {
                commands.run_system_cached(leave);
            }),
            Does::Cancel => control.observe(cancel),
        };
    }
    page
}

/// Asks whether to put the settings back to the game's own, over the
/// options and all they hold ([options#defaults-question]).
///
/// [options#defaults-question]: ../../../docs/spec/options.toml
fn ask_defaults(
    _: On<Activate>,
    mut commands: Commands,
    words: Res<confirm::Words>,
    options: Res<Options>,
    screen: Res<State<Screen>>,
    mut open: ResMut<Open>,
) {
    open.set_if_neq(Open(None));
    let reset = |_: On<Activate>, mut commands: Commands| {
        commands.run_system_cached(defaults);
    };
    let question = options.reset.clone();
    confirm::confirm(&mut commands, &words, *screen.get(), question, reset).modal(&mut commands);
}

/// Puts the settings on every tab back to the game's own, and the nickname,
/// which has none, to what it was before it was typed over
/// ([options#defaults-every-page], [options#defaults-values]).
///
/// [options#defaults-every-page]: ../../../docs/spec/options.toml
/// [options#defaults-values]: ../../../docs/spec/options.toml
fn defaults(
    stock: Res<Stock>,
    mut settings: Settings,
    mut open: ResMut<Open>,
    mut boxes: Query<(&mut Field, &mut NicknameBox)>,
) {
    let kept = |s: &Setting| s.has_default();
    for setting in settings.options.settings().into_iter().filter(kept) {
        if let Some(value) = stock.0.get(&setting) {
            settings.note(setting);
            settings.put(setting, value);
        }
    }
    let before = settings.before.iter();
    let named = before.filter_map(|b| b.0.get(&Setting::Nickname)).next();
    if let Some(named) = named.cloned() {
        settings.put(Setting::Nickname, &named);
        for (mut field, mut shown) in &mut boxes {
            field.text.clone_from(&settings.nickname.0);
            shown.0.clone_from(&settings.nickname.0);
        }
    }
    // A list that's open stays so, marking what's chosen now.
    open.set_changed();
}

/// Puts back what's been changed since the options opened, and leaves them.
fn cancel(_: On<Activate>, mut commands: Commands, mut settings: Settings) {
    let mut changed = HashMap::new();
    for mut before in &mut settings.before {
        changed.extend(std::mem::take(&mut before.0));
    }
    for (setting, value) in &changed {
        settings.put(*setting, value);
    }
    commands.run_system_cached(leave);
}

/// Leaves the options: for the main menu from its own screen, else for
/// what they were spawned over.
fn leave(
    mut commands: Commands,
    screen: Res<State<Screen>>,
    mut next: ResMut<NextState<Screen>>,
    pages: Query<Entity, With<Page>>,
) {
    match screen.get() {
        Screen::Options => next.set(Screen::MainMenu),
        _ => pages.iter().for_each(|p| commands.entity(p).despawn()),
    }
}

/// Offers the settings of the tab chosen, in place of the last one's.
fn offer(
    mut commands: Commands,
    options: Res<Options>,
    tab: Res<Tab>,
    page: Single<(Entity, Ref<Page>)>,
    mut open: ResMut<Open>,
    settings: Query<Entity, With<Setting>>,
    mut tabs: Query<(&Shows, &mut Chosen)>,
) {
    let (page, added) = *page;
    if !tab.is_changed() && !added.is_added() {
        return;
    }
    open.set_if_neq(Open(None));
    for (shows, mut chosen) in &mut tabs {
        chosen.set_if_neq(Chosen(shows.0 == *tab));
    }
    for setting in &settings {
        commands.entity(setting).despawn();
    }
    for group in Group::ALL.into_iter().filter(|g| g.tab() == *tab) {
        for setting in group.settings(&options) {
            let caption = options.caption(setting);
            let mut control = commands.spawn((
                Control::new(setting.id(&options), caption),
                Caption(caption.to_string()),
                setting,
                ControlOf(page),
            ));
            match setting.kind() {
                Kind::Switch => _ = control.insert(Chosen(false)).observe(flip),
                Kind::Slider => {
                    let level = Level {
                        share: 0.0,
                        words: String::new(),
                        ends: setting.ends(&options),
                    };
                    control.insert(level).observe(slide);
                }
                Kind::List => _ = control.observe(open_list),
                Kind::Text => _ = control.observe(type_into),
            }
        }
    }
    commands.run_system_cached(drawn::redraw::<Page>);
}

impl Setting {
    /// What the ends of its slider are called.
    fn ends(self, options: &Options) -> [String; 2] {
        let Ends {
            slow,
            fast,
            near,
            far,
        } = &options.ends;
        match self {
            Setting::GameSpeed => {
                let speeds = &options.speeds;
                [speeds.start(), speeds.end()].map(|power| percentage(power.exp2()))
            }
            Setting::LogFade => [fast.clone(), slow.clone()],
            Setting::LogLines => {
                [messages::LINES.start(), messages::LINES.end()].map(ToString::to_string)
            }
            Setting::ScrollSpeed => [slow.clone(), fast.clone()],
            Setting::Zoom => [near.clone(), far.clone()],
            _ => [0.0, 1.0].map(percentage),
        }
    }
}

/// How fast the match is played, and whose that is to set.
#[derive(SystemParam)]
struct Speeding<'w> {
    screen: Option<Res<'w, State<Screen>>>,
    orders: Option<ResMut<'w, Orders>>,
    sim: Option<Res<'w, Sim>>,
    displays: Option<ResMut<'w, crate::displays::Displays>>,
}

impl Speeding<'_> {
    /// The match whose speed the slider sets, while this machine may set
    /// it.
    fn set_by(&self) -> Option<&Orders> {
        let scene = (self.sim.as_ref()).is_some_and(|sim| sim.0.triggers.cutscene);
        let screen = self.screen.as_ref();
        let playing = screen.is_some_and(|s| *s.get() == Screen::Match);
        let orders = self.orders.as_deref();
        orders.filter(|o| playing && !scene && o.may(&Action::Speed(1.0)))
    }

    /// How fast the match is played, as a power of two. It's normal while
    /// it isn't this machine's to set.
    fn power(&self) -> f32 {
        self.set_by().map_or(0.0, |o| o.speeding().log2())
    }

    /// Asks for a speed.
    fn ask(&mut self, power: f32) {
        if self.set_by().is_none() {
            return;
        }
        let Some(orders) = self.orders.as_deref_mut() else {
            return;
        };
        if (orders.speeding().log2() - power).abs() > f32::EPSILON {
            let asked = vec![Action::Speed(power.exp2())];
            crate::clock::ask(orders, self.displays.as_deref_mut(), asked);
        }
    }
}

/// The window, with what it's shown through and the screen it's on.
type Placed = (
    &'static mut Window,
    Option<&'static RawHandleWrapper>,
    Option<&'static OnMonitor>,
);

/// Everything the options set.
#[derive(SystemParam)]
struct Settings<'w, 's> {
    options: ResMut<'w, Options>,
    rotation: ResMut<'w, CameraRotation>,
    tooltips: ResMut<'w, Tooltips>,
    confirming: ResMut<'w, Confirming>,
    names: ResMut<'w, ObjectNames>,
    placing: ResMut<'w, AutoPlacing>,
    damage: ResMut<'w, DamageNumbers>,
    border: ResMut<'w, Border>,
    elapsed: ResMut<'w, Elapsed>,
    log: ResMut<'w, LogSettings>,
    sounds: ResMut<'w, Sounds>,
    volumes: ResMut<'w, Volumes>,
    scroll: ResMut<'w, ScrollSpeed>,
    zoom: ResMut<'w, CameraZoom>,
    anti_aliasing: ResMut<'w, AntiAliasing>,
    ui_scale: ResMut<'w, UiScaleSetting>,
    hud: ResMut<'w, Hud>,
    windowed: ResMut<'w, WindowedSize>,
    speed: Speeding<'w>,
    window: Query<'w, 's, Placed, With<PrimaryWindow>>,
    monitors: Query<'w, 's, &'static Monitor>,
    primary: Query<'w, 's, &'static Monitor, With<PrimaryMonitor>>,
    nickname: ResMut<'w, Nickname>,
    nickname_set: ResMut<'w, NicknameSet>,
    before: Query<'w, 's, &'static mut Before>,
}

impl Settings<'_, '_> {
    /// What each setting is set to, of those there are.
    fn all(&self) -> HashMap<Setting, Value> {
        let settings = self.options.settings().into_iter();
        settings.filter_map(|s| Some((s, self.value(s)?))).collect()
    }

    /// What a setting is set to.
    fn value(&self, setting: Setting) -> Option<Value> {
        Some(match setting {
            Setting::Window | Setting::Resolution => {
                let (window, ..) = self.window.single().ok()?;
                let display = Display::of(window.mode);
                Value::Screened(display, window.size(), self.windowed.0)
            }
            Setting::Nickname => Value::Called(self.nickname.clone(), *self.nickname_set),
            _ => match setting.kind() {
                Kind::Switch => Value::On(self.on(setting)),
                Kind::Slider => Value::At(self.at(setting)),
                Kind::List => Value::Picked(self.picked(setting)?),
                Kind::Text => return None,
            },
        })
    }

    /// Sets a setting to what it was.
    fn put(&mut self, setting: Setting, value: &Value) {
        if self.value(setting).as_ref() == Some(value) {
            return;
        }
        match value {
            Value::On(_) => self.flip(setting),
            Value::At(at) => self.set(setting, *at),
            Value::Picked(pick) => self.choose(pick),
            Value::Screened(display, size, windowed) => {
                self.windowed.0 = *windowed;
                if let Ok((mut window, ..)) = self.window.single_mut() {
                    window.mode = display.mode();
                    // The others are the screen's size.
                    if *display == Display::Windowed {
                        window.resolution.set(size.x, size.y);
                    }
                }
            }
            Value::Called(nickname, set) => {
                self.nickname.set_if_neq(nickname.clone());
                self.nickname_set.set_if_neq(*set);
            }
        }
    }

    /// Notes what a setting about to change on the page was before, for
    /// Cancel. Only what the page changes, as the match's speed and the
    /// window's size can change from elsewhere meanwhile.
    fn note(&mut self, setting: Setting) {
        // One undoes the other.
        let setting = match setting {
            Setting::Resolution => Setting::Window,
            setting => setting,
        };
        let Some(value) = self.value(setting) else {
            return;
        };
        for mut before in &mut self.before {
            before.0.entry(setting).or_insert_with(|| value.clone());
        }
    }

    /// Whether a switch is on.
    fn on(&self, setting: Setting) -> bool {
        match setting {
            Setting::Rotation => self.rotation.0,
            Setting::ShowTooltips => self.tooltips.0,
            Setting::Confirmations => self.confirming.0,
            Setting::Names => self.names.0,
            Setting::AutoPlacing => self.placing.0,
            Setting::Notification(i) => self.log.on(&self.options.notifications[i]),
            Setting::Damage => self.damage.0,
            Setting::SupplyBorder => self.border.0,
            Setting::ElapsedTime => self.elapsed.0,
            Setting::ChatSounds => self.sounds.switches.chat,
            Setting::Replies => self.sounds.switches.replies,
            _ => false,
        }
    }

    fn flip(&mut self, setting: Setting) {
        let on = match setting {
            Setting::Rotation => &mut self.rotation.0,
            Setting::ShowTooltips => &mut self.tooltips.0,
            Setting::Confirmations => &mut self.confirming.0,
            Setting::Names => &mut self.names.0,
            Setting::AutoPlacing => &mut self.placing.0,
            Setting::Notification(i) => {
                self.log.flip(&self.options.notifications[i]);
                return;
            }
            Setting::Damage => &mut self.damage.0,
            Setting::SupplyBorder => &mut self.border.0,
            Setting::ElapsedTime => &mut self.elapsed.0,
            Setting::ChatSounds => &mut self.sounds.switches.chat,
            Setting::Replies => &mut self.sounds.switches.replies,
            _ => return,
        };
        *on = !*on;
    }

    /// Whether it can be set now: a notification under another only while
    /// that's on, and the game's speed only while it's this machine's to
    /// set.
    fn usable(&self, setting: Setting) -> bool {
        match setting {
            Setting::GameSpeed => self.speed.set_by().is_some(),
            Setting::Notification(i) => (self.options.notifications[i].under)
                .and_then(|over| self.options.notifications.get(over))
                .is_none_or(|over| self.log.on(over)),
            _ => true,
        }
    }

    /// How far along its slider a setting is, and what that's called.
    fn level(&self, setting: Setting) -> (f32, String) {
        match setting {
            Setting::GameSpeed => {
                let speeds = &self.options.speeds;
                let power = self.options.speed(self.speed.power());
                (share(speeds, power), percentage(power.exp2()))
            }
            Setting::ScrollSpeed => {
                let top = self.scroll.0;
                (share(&scroll_tops(), top), format!("{top}"))
            }
            Setting::Zoom => {
                let zoom = self.zoom.0;
                (share(&zooms(), zoom), format!("{zoom:.2}"))
            }
            Setting::LogFade => {
                let ms = self.log.fade_ms;
                let words = match ms < 100.0 {
                    true => format!("{ms:.0} ms"),
                    false => format!("{:.1} s", ms / 1000.0),
                };
                (share(&messages::FADE_MS, ms), words)
            }
            Setting::LogLines => {
                let lines = self.log.lines;
                (share(&lines_range(), lines as f32), lines.to_string())
            }
            Setting::Volume(channel) => {
                let volume = self.volumes.get(channel);
                (volume, percentage(volume))
            }
            _ => (0.0, String::new()),
        }
    }

    /// Sets a setting to the step nearest `share` along its slider.
    fn slide(&mut self, setting: Setting, share: f32) {
        let to = match setting {
            Setting::GameSpeed => {
                let power = along(&self.options.speeds, share);
                self.options.speed(power)
            }
            Setting::ScrollSpeed => stepped(&scroll_tops(), share, SCROLL_STEPS),
            Setting::Zoom => stepped(&zooms(), share, ZOOM_STEPS),
            Setting::LogFade => along(&messages::FADE_MS, share).round(),
            Setting::LogLines => along(&lines_range(), share).round(),
            _ => share,
        };
        self.set(setting, to);
    }

    /// What a slider sets, as it's kept.
    fn at(&self, setting: Setting) -> f32 {
        match setting {
            Setting::GameSpeed => self.speed.power(),
            Setting::ScrollSpeed => self.scroll.0,
            Setting::Zoom => self.zoom.0,
            Setting::LogFade => self.log.fade_ms,
            Setting::LogLines => self.log.lines as f32,
            Setting::Volume(channel) => self.volumes.get(channel),
            _ => 0.0,
        }
    }

    /// Sets what a slider sets to `to`.
    fn set(&mut self, setting: Setting, to: f32) {
        match setting {
            Setting::GameSpeed => self.speed.ask(to),
            Setting::ScrollSpeed => _ = self.scroll.set_if_neq(ScrollSpeed(to)),
            Setting::Zoom => _ = self.zoom.set_if_neq(CameraZoom(to)),
            Setting::LogFade => self.log.fade_ms = to,
            Setting::LogLines => self.log.lines = to as usize,
            Setting::Volume(channel) => self.volumes.set(channel, to),
            _ => {}
        }
    }

    /// The choice a list has made, where it's one it offers or not.
    fn picked(&self, setting: Setting) -> Option<Pick> {
        let window = || self.window.single().ok().map(|(window, ..)| window);
        Some(match setting {
            Setting::Hotkeys => Pick::Hotkeys(self.options.hotkeys.clone()?),
            Setting::Window => Pick::Window(Display::of(window()?.mode)),
            Setting::Resolution => Pick::Resolution(size_of(window()?)),
            Setting::Smoothing => Pick::Smoothing(*self.anti_aliasing),
            Setting::UiScale => Pick::UiScale(self.ui_scale.0),
            Setting::Interface => Pick::Interface(*self.hud),
            _ => return None,
        })
    }

    /// The choices a list offers.
    fn choices(&self, setting: Setting) -> Vec<Pick> {
        let window = self.window.single().ok();
        match setting {
            Setting::Hotkeys => (self.options.configurations.iter())
                .map(|c| Pick::Hotkeys(c.id.clone()))
                .collect(),
            Setting::Window => {
                // Wayland has no exclusive fullscreen: asked for, it does
                // nothing.
                let wayland = window
                    .and_then(|(_, handle, _)| handle)
                    .is_some_and(on_wayland);
                (Display::ALL.into_iter())
                    .filter(|d| !(wayland && *d == Display::Fullscreen))
                    .map(Pick::Window)
                    .collect()
            }
            Setting::Resolution => {
                // The screen the window's on, which the other modes take
                // too.
                let on = window
                    .and_then(|(_, _, on)| on)
                    .and_then(|on| self.monitors.get(on.0).ok());
                let room = on.or(self.primary.single().ok()).map(room);
                fitting(room).map(Pick::Resolution).collect()
            }
            Setting::Smoothing => AntiAliasing::ALL.map(Pick::Smoothing).to_vec(),
            Setting::UiScale => (UI_SCALE_CHOICES.into_iter())
                .filter(|s| UI_SCALES.contains(s))
                .map(Pick::UiScale)
                .collect(),
            Setting::Interface => [Hud::Modern, Hud::Original].map(Pick::Interface).to_vec(),
            _ => Vec::new(),
        }
    }

    fn choose(&mut self, pick: &Pick) {
        match pick {
            Pick::Hotkeys(id) => self.options.hotkeys = Some(id.clone()),
            Pick::Window(display) => self.display(*display),
            Pick::Resolution(size) => {
                if let Ok((mut window, ..)) = self.window.single_mut() {
                    // Neither a maximised window nor one that fills the
                    // screen takes a size.
                    window.mode = WindowMode::Windowed;
                    window.set_maximized(false);
                    let size = size.as_vec2();
                    window.resolution.set(size.x, size.y);
                }
            }
            Pick::Smoothing(to) => _ = self.anti_aliasing.set_if_neq(*to),
            Pick::UiScale(to) => _ = self.ui_scale.set_if_neq(UiScaleSetting(*to)),
            Pick::Interface(to) => _ = self.hud.set_if_neq(*to),
        }
    }

    /// Has the window take the screen as `display` does.
    fn display(&mut self, display: Display) {
        let Ok((mut window, ..)) = self.window.single_mut() else {
            return;
        };
        // Taking the whole screen resizes the window to it, which not every
        // platform undoes on leaving.
        match (Display::of(window.mode), display) {
            (Display::Windowed, Display::Windowed) => {}
            (Display::Windowed, _) => self.windowed.0 = Some(window.size()),
            (_, Display::Windowed) => {
                if let Some(size) = self.windowed.0 {
                    window.resolution.set(size.x, size.y);
                }
            }
            _ => {}
        }
        window.mode = display.mode();
    }

    /// What a choice is called.
    fn name(&self, pick: &Pick) -> String {
        match pick {
            Pick::Hotkeys(id) => {
                let mut all = self.options.configurations.iter();
                all.find(|c| c.id == *id)
                    .map_or(String::new(), |c| c.name.clone())
            }
            Pick::Window(display) => display.name().into(),
            Pick::Resolution(size) => format!("{}x{}", size.x, size.y),
            Pick::Smoothing(to) => to.name().into(),
            Pick::UiScale(scale) => percentage(*scale),
            Pick::Interface(hud) => hud_name(*hud).into(),
        }
    }

    /// What a choice's control is called after the list's own.
    fn key(&self, pick: &Pick) -> String {
        match pick {
            Pick::Hotkeys(id) => slug(id.as_str()),
            pick => slug(&self.name(pick)),
        }
    }
}

/// Switches what a switch is for.
fn flip(activate: On<Activate>, controls: Query<&Setting>, mut settings: Settings) {
    if let Ok(&setting) = controls.get(activate.entity) {
        settings.note(setting);
        settings.flip(setting);
    }
}

/// Sets what a slider's moved to.
fn slide(moved: On<ValueChange<f32>>, controls: Query<&Setting>, mut settings: Settings) {
    if let Ok(&setting) = controls.get(moved.source) {
        settings.note(setting);
        settings.slide(setting, moved.value);
    }
}

/// Opens a list of choices, or closes it if it's the one open.
fn open_list(activate: On<Activate>, controls: Query<&Setting>, mut open: ResMut<Open>) {
    if let Ok(&setting) = controls.get(activate.entity) {
        open.0 = (open.0 != Some(setting)).then_some(setting);
    }
}

/// Offers the open list's choices, in place of the last one's.
fn offer_choices(
    mut commands: Commands,
    open: Res<Open>,
    settings: Settings,
    page: Single<Entity, With<Page>>,
    picks: Query<Entity, With<Pick>>,
) {
    if !open.is_changed() {
        return;
    }
    for pick in &picks {
        commands.entity(pick).despawn();
    }
    let Some(setting) = open.0 else {
        return;
    };
    let id = setting.id(&settings.options);
    let picked = settings.picked(setting);
    for pick in settings.choices(setting) {
        let id = format!("{id}.{}", settings.key(&pick));
        commands
            .spawn((
                Control::new(id, settings.name(&pick)),
                Chosen(picked.as_ref() == Some(&pick)),
                pick,
                ControlOf(*page),
            ))
            .observe(choose);
    }
}

/// Makes a choice from the open list, which closes it.
fn choose(
    activate: On<Activate>,
    picks: Query<&Pick>,
    mut settings: Settings,
    mut open: ResMut<Open>,
) {
    if let Ok(pick) = picks.get(activate.entity) {
        if let Some(setting) = open.0 {
            settings.note(setting);
        }
        settings.choose(pick);
        open.0 = None;
    }
}

/// Gives the keyboard to the box that draws the control pressed.
fn type_into(
    activate: On<Activate>,
    mut commands: Commands,
    fields: Query<(Entity, &Draws), With<Field>>,
) {
    if let Some((entity, _)) = fields.iter().find(|(_, of)| of.0 == activate.entity) {
        commands.trigger(Activate { entity });
    }
}

/// How a setting's control stands.
type Standing = (
    Entity,
    &'static Setting,
    &'static mut Control,
    Option<&'static mut Chosen>,
    Option<&'static mut Level>,
    Has<InteractionDisabled>,
);

/// Keeps each control saying what it sets is set to.
fn tell(mut commands: Commands, settings: Settings, mut controls: Query<Standing>) {
    for (entity, &setting, mut control, chosen, level, disabled) in &mut controls {
        if let Some(mut chosen) = chosen {
            chosen.set_if_neq(Chosen(settings.on(setting)));
        }
        if let Some(mut level) = level {
            let (share, words) = settings.level(setting);
            let ends = level.ends.clone();
            level.set_if_neq(Level { share, words, ends });
        }
        let words = match setting.kind() {
            Kind::List => {
                let picked = settings.picked(setting);
                Some(picked.map_or(String::new(), |p| settings.name(&p)))
            }
            Kind::Text => Some(settings.nickname.0.clone()),
            Kind::Switch | Kind::Slider => None,
        };
        if let Some(words) = words.filter(|w| *w != control.words) {
            control.words = words;
        }
        match (settings.usable(setting), disabled) {
            (true, true) => _ = commands.entity(entity).remove::<InteractionDisabled>(),
            (false, false) => _ = commands.entity(entity).insert(InteractionDisabled),
            _ => {}
        }
    }
}

/// Has the page drawn again once the interface isn't the one that drew it.
fn redraw(
    mut commands: Commands,
    playing: Option<Res<State<InMatch>>>,
    chosen: Res<Hud>,
    pages: Query<&DrawnBy, With<drawn::Drawn>>,
) {
    let now = interface(playing, chosen);
    if pages.iter().any(|by| by.0 != now) {
        commands.run_system_cached(drawn::redraw::<Page>);
    }
}

/// The page's keys ([options#options-keys]): Enter is Ok, Escape closes
/// whichever list is open or else is Cancel, and D is Defaults, without its
/// question, but while it's typed. None goes on to what the options are
/// over, and all are left to a question asked over them.
///
/// [options#options-keys]: ../../../docs/spec/options.toml
fn keys(
    mut commands: Commands,
    keys: Option<ResMut<ButtonInput<KeyCode>>>,
    mut open: ResMut<Open>,
    buttons: Query<(Entity, &Does)>,
    questions: Query<(), With<crate::confirm::Question>>,
    typing: crate::Typing,
) {
    let Some(mut keys) = keys.filter(|_| questions.is_empty()) else {
        return;
    };
    let enter = [KeyCode::Enter, KeyCode::NumpadEnter];
    let does = if keys.just_pressed(KeyCode::Escape) {
        Does::Cancel
    } else if keys.any_just_pressed(enter) {
        Does::Ok
    } else if keys.just_pressed(KeyCode::KeyD) && !typing.is_typing() {
        Does::Defaults
    } else {
        return;
    };
    for key in enter.into_iter().chain([KeyCode::Escape, KeyCode::KeyD]) {
        keys.clear_just_pressed(key);
    }
    if does == Does::Cancel && open.0.is_some() {
        open.0 = None;
        return;
    }
    if does == Does::Defaults {
        commands.run_system_cached(defaults);
        return;
    }
    for (entity, _) in buttons.iter().filter(|(_, d)| **d == does) {
        commands.trigger(Activate { entity });
    }
}

/// Closes whichever list is open on a press anywhere but on it.
fn close_list(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut open: ResMut<Open>,
    list: Query<&Hovered, With<InList>>,
) {
    let pressed = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if pressed && open.0.is_some() && !list.iter().any(|h| h.get()) {
        open.0 = None;
    }
}

/// Keeps the window's mode to what it is when the platform changes it, as
/// on leaving fullscreen by the system's own shortcut, so the options say
/// what it is and choosing the mode it had again isn't taken as no change.
pub fn follow_window(
    mut resized: MessageReader<WindowResized>,
    mut window: Query<(Entity, &mut Window), With<PrimaryWindow>>,
    _winit: NonSendMarker,
) {
    let Ok((entity, mut window)) = window.single_mut() else {
        return;
    };
    if !resized.read().any(|r| r.window == entity) {
        return;
    }
    let full =
        WINIT_WINDOWS.with_borrow(|w| w.get_window(entity).map(|w| w.fullscreen().is_some()));
    let Some(full) = full else {
        return;
    };
    let windowed = Display::of(window.mode) == Display::Windowed;
    if full == windowed {
        let now = if full {
            Display::Borderless
        } else {
            Display::Windowed
        };
        window.mode = now.mode();
    }
}

/// A window's size as the options show it, e.g. `1280x720`.
pub fn size_of(window: &Window) -> UVec2 {
    window.size().round().as_uvec2()
}

/// Gives the map's camera the anti-aliasing chosen, as it's chosen and as
/// each match spawns its own. The post-process kinds go without MSAA,
/// which they'd only add their cost to.
fn anti_alias(
    mut commands: Commands,
    chosen: Res<AntiAliasing>,
    cameras: Query<(Entity, Ref<RtsCamera>)>,
) {
    for (camera, added) in &cameras {
        if !chosen.is_changed() && !added.is_added() {
            continue;
        }
        let mut camera = commands.entity(camera);
        camera.remove::<(Fxaa, Smaa)>();
        match *chosen {
            AntiAliasing::Off => camera.insert(Msaa::Off),
            AntiAliasing::Msaa => camera.insert(Msaa::Sample4),
            AntiAliasing::Fxaa => camera.insert((Msaa::Off, Fxaa::default())),
            AntiAliasing::Smaa => camera.insert((Msaa::Off, Smaa::default())),
        };
    }
}

/// Has the player go by what's typed in the [`NicknameBox`] whenever that
/// makes a name.
fn type_nickname(boxes: Query<(&Field, &NicknameBox), Changed<Field>>, mut settings: Settings) {
    for (field, NicknameBox(before)) in &boxes {
        settings.note(Setting::Nickname);
        let typed = tghost::name(&field.text);
        // Not just for being put up with the name it has.
        if typed.is_some() && field.text != *before {
            settings.nickname_set.set_if_neq(NicknameSet(true));
        }
        let named = Nickname(typed.unwrap_or_else(|| before.clone()));
        settings.nickname.set_if_neq(named);
    }
}

/// Has the person go by their nickname in the match once the options
/// over it are left, as what else is changed in them applies.
fn rename_in_match(
    pages: Query<(), With<Page>>,
    nickname: Res<Nickname>,
    mut orders: ResMut<crate::orders::Orders>,
) {
    if pages.is_empty() {
        orders.go_by(&nickname.0);
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;
    use crate::components;

    fn configuration(id: &str, name: &str) -> HotkeyConfiguration {
        HotkeyConfiguration {
            id: id.into(),
            name: name.into(),
            file: None,
        }
    }

    fn options(named: Option<&str>) -> Options {
        let configurations = vec![
            configuration("classic", "Standard"),
            configuration("visual", "Visual"),
        ];
        Options::of(
            configurations,
            named.map(Id::from),
            &tgdata::Strings::default(),
        )
    }

    fn app() -> App {
        app_on(Screen::Options)
    }

    /// As [`app`], with the options over `screen`.
    fn app_on(screen: Screen) -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            StatesPlugin,
            bevy::input::InputPlugin,
            OptionsPlugin,
            crate::fields::FieldsPlugin,
        ))
        .insert_state(screen)
        .insert_resource(options(Some("classic")))
        .insert_resource(Nickname("Player".into()))
        .init_resource::<NicknameSet>()
        .insert_resource(Volumes::from(tgdata::Volumes {
            main: 0.8,
            fx: 0.8,
            speech: 0.95,
            music: 0.7,
        }))
        .insert_resource(Sounds::of(Default::default(), &[]))
        .init_resource::<Border>()
        .insert_resource(Elapsed(false))
        .insert_resource(ObjectNames(true))
        .insert_resource(AutoPlacing(true))
        .insert_resource(UiScaleSetting(1.0))
        .init_resource::<confirm::Words>()
        .init_resource::<Hud>()
        .add_message::<WindowResized>();
        if screen != Screen::Options {
            let over = |mut commands: Commands, options: Res<Options>| {
                page(&mut commands, &options);
            };
            app.world_mut().run_system_cached(over).unwrap();
        }
        app.update();
        app
    }

    /// Uses the control called `id`, as a script does.
    fn activate(app: &mut App, id: &str) {
        components::activate(app.world_mut(), id).expect(id);
        app.update();
    }

    /// The control called `id`.
    fn control(app: &mut App, id: &str) -> components::Listed {
        components::read(app.world_mut(), id).expect(id)
    }

    /// The ids of the controls there are that start with `start`.
    fn ids(app: &mut App, start: &str) -> Vec<String> {
        let all = components::list(app.world_mut()).into_iter();
        all.map(|c| c.id)
            .filter(|id| id.starts_with(start))
            .collect()
    }

    fn level(app: &mut App, id: &str) -> Level {
        let entity = control(app, id).entity;
        app.world().get::<Level>(entity).unwrap().clone()
    }

    /// Slides the control called `id` to `share`.
    fn slide_to(app: &mut App, id: &str, share: f32) {
        let source = control(app, id).entity;
        app.world_mut().trigger(ValueChange {
            source,
            value: share,
            is_final: true,
        });
        app.update();
    }

    fn press(app: &mut App, chord: &str) {
        let keys = crate::drive::press(app.world_mut(), chord).unwrap();
        app.update();
        crate::drive::release(app.world_mut(), &keys);
        app.update();
    }

    fn nickname(app: &App) -> &str {
        &app.world().resource::<Nickname>().0
    }

    fn shown_nickname(app: &mut App) -> String {
        let world = app.world_mut();
        let mut boxes = world.query_filtered::<&Children, With<NicknameBox>>();
        let child = boxes.single(world).unwrap()[0];
        world.get::<Text>(child).unwrap().0.clone()
    }

    #[test]
    fn the_nickname_is_what_is_typed_trimmed_and_no_longer_than_a_name() {
        let mut app = app();
        activate(&mut app, "options.tab.network");
        app.update();
        assert_eq!(shown_nickname(&mut app), "Player");
        // Shown, it isn't yet set.
        assert!(!app.world().resource::<NicknameSet>().0);
        // Keys go nowhere until the box is pressed.
        press(&mut app, "a");
        assert_eq!(nickname(&app), "Player");
        activate(&mut app, "options.nickname");
        for _ in 0.."Player".len() {
            press(&mut app, "backspace");
        }
        // Nothing left is no name, so the last stands.
        assert_eq!(shown_nickname(&mut app), "_");
        assert_eq!(nickname(&app), "Player");
        for key in ["space", "b", "o", "b", "space"] {
            press(&mut app, key);
        }
        assert_eq!(shown_nickname(&mut app), " bob _");
        assert_eq!(nickname(&app), "bob");
        assert!(app.world().resource::<NicknameSet>().0);
        for _ in 0..30 {
            press(&mut app, "x");
        }
        assert_eq!(nickname(&app), format!(" bob {}", "x".repeat(13)).trim());
        // Enter is the options' own, and leaves them with the name it has.
        press(&mut app, "enter");
        assert_eq!(*app.world().resource::<State<Screen>>(), Screen::MainMenu);
        assert_eq!(nickname(&app).len(), 17);
    }

    #[test]
    fn starts_on_the_set_named_or_the_first() {
        let chosen = |named| options(named).hotkeys().map(|c| c.name.clone());
        assert_eq!(chosen(Some("visual")).as_deref(), Some("Visual"));
        assert_eq!(chosen(Some("missing")).as_deref(), Some("Standard"));
        assert_eq!(chosen(None).as_deref(), Some("Standard"));
        let none = Options::of(
            Vec::new(),
            Some("classic".into()),
            &tgdata::Strings::default(),
        );
        assert!(none.hotkeys().is_none());
    }

    #[test]
    fn the_list_opens_and_a_choice_from_it_is_kept() {
        let mut app = app();
        let choices = |app: &mut App| ids(app, "options.hotkeys.");
        assert!(choices(&mut app).is_empty());
        activate(&mut app, "options.hotkeys");
        assert_eq!(
            choices(&mut app),
            ["options.hotkeys.classic", "options.hotkeys.visual"]
        );
        assert!(control(&mut app, "options.hotkeys.classic").chosen);
        activate(&mut app, "options.hotkeys.visual");
        assert!(choices(&mut app).is_empty());
        assert_eq!(control(&mut app, "options.hotkeys").words, "Visual");
        let options = app.world().resource::<Options>();
        assert_eq!(options.hotkeys().map(|c| c.id.as_str()), Some("visual"));
    }

    #[test]
    fn a_resolution_chosen_sizes_the_window() {
        let mut app = app();
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.resolution");
        activate(&mut app, "options.resolution.1600x900");
        let world = app.world_mut();
        let window = world.query::<&Window>().single(world).unwrap();
        assert_eq!(window.size(), Vec2::new(1600.0, 900.0));
        assert_eq!(*world.resource::<Open>(), Open(None));
    }

    #[test]
    fn a_display_chosen_sets_the_window_mode_and_a_resolution_unsets_it() {
        let mut app = app();
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.display");
        activate(&mut app, "options.display.borderless");
        let mode = |app: &mut App| {
            let world = app.world_mut();
            Display::of(world.query::<&Window>().single(world).unwrap().mode)
        };
        assert_eq!(mode(&mut app), Display::Borderless);
        activate(&mut app, "options.resolution");
        activate(&mut app, "options.resolution.1600x900");
        assert_eq!(mode(&mut app), Display::Windowed);
    }

    #[test]
    fn each_display_is_the_mode_it_sets() {
        for display in Display::ALL {
            assert_eq!(Display::of(display.mode()), display);
        }
    }

    #[test]
    fn the_display_and_anti_aliasing_chosen_are_marked() {
        let mut app = app();
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.display");
        activate(&mut app, "options.display.fullscreen");
        activate(&mut app, "options.display");
        app.update();
        assert_eq!(
            marked(&mut app, "options.display."),
            ["options.display.fullscreen"]
        );
        activate(&mut app, "options.anti-aliasing");
        activate(&mut app, "options.anti-aliasing.fxaa");
        activate(&mut app, "options.anti-aliasing");
        app.update();
        assert_eq!(
            marked(&mut app, "options.anti-aliasing."),
            ["options.anti-aliasing.fxaa"]
        );
    }

    #[test]
    fn an_interface_chosen_is_set_and_marked() {
        let mut app = app();
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.hud");
        activate(&mut app, "options.hud.original");
        assert_eq!(*app.world().resource::<Hud>(), Hud::Original);
        activate(&mut app, "options.hud");
        assert_eq!(marked(&mut app, "options.hud."), ["options.hud.original"]);
    }

    #[test]
    fn a_ui_scale_chosen_is_set_and_marked() {
        let mut app = app();
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.ui-scale");
        activate(&mut app, "options.ui-scale.150");
        assert_eq!(app.world().resource::<UiScaleSetting>().0, 1.5);
        assert_eq!(*app.world().resource::<Open>(), Open(None));
        activate(&mut app, "options.ui-scale");
        assert_eq!(
            marked(&mut app, "options.ui-scale."),
            ["options.ui-scale.150"]
        );
    }

    /// The ids that start with `start` of the choices marked as made.
    fn marked(app: &mut App, start: &str) -> Vec<String> {
        let all = components::list(app.world_mut()).into_iter();
        (all.filter(|c| c.chosen && c.id.starts_with(start)))
            .map(|c| c.id)
            .collect()
    }

    #[test]
    fn anti_aliasing_chosen_reaches_cameras_now_and_later() {
        let mut app = app();
        let camera = || (Camera3d::default(), RtsCamera::new(Vec3::ZERO));
        let first = app.world_mut().spawn(camera()).id();
        app.update();
        assert_eq!(app.world().get::<Msaa>(first), Some(&Msaa::Sample4));
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.anti-aliasing");
        activate(&mut app, "options.anti-aliasing.smaa");
        let world = app.world();
        assert_eq!(world.get::<Msaa>(first), Some(&Msaa::Off));
        assert!(world.get::<Smaa>(first).is_some());
        activate(&mut app, "options.anti-aliasing");
        activate(&mut app, "options.anti-aliasing.fxaa");
        let later = app.world_mut().spawn(camera()).id();
        app.update();
        for camera in [first, later] {
            let world = app.world();
            assert!(world.get::<Smaa>(camera).is_none());
            assert!(world.get::<Fxaa>(camera).is_some());
        }
    }

    #[test]
    fn a_volume_slider_moved_sets_its_volume_and_says_it() {
        let mut app = app();
        activate(&mut app, "options.tab.audio");
        assert_eq!(level(&mut app, "options.volume.music").share, 0.7);
        slide_to(&mut app, "options.volume.music", 0.25);
        let volumes = app.world().resource::<Volumes>();
        assert_eq!(volumes.get(Channel::Music), 0.25);
        let music = level(&mut app, "options.volume.music");
        assert_eq!((music.share, music.words.as_str()), (0.25, "25%"));
        assert_eq!(level(&mut app, "options.volume.speech").words, "95%");
    }

    /// Whether the switch called `id` is on.
    fn ticked(app: &mut App, id: &str) -> bool {
        control(app, id).chosen
    }

    #[test]
    fn a_sound_switch_turns_its_sound_off_and_is_unticked() {
        let mut app = app();
        activate(&mut app, "options.tab.audio");
        assert!(ticked(&mut app, "options.sound.replies"));
        activate(&mut app, "options.sound.replies");
        assert!(!ticked(&mut app, "options.sound.replies"));
        assert!(ticked(&mut app, "options.sound.chat"));
        let switches = app.world().resource::<Sounds>().switches;
        assert!(!switches.replies && switches.chat);
    }

    #[test]
    fn the_border_switch_is_ticked_while_it_shows() {
        let mut app = app();
        let before = app.world().resource::<Border>().0;
        assert_eq!(ticked(&mut app, "options.supply-border"), before);
        activate(&mut app, "options.supply-border");
        assert_eq!(app.world().resource::<Border>().0, !before);
        assert_eq!(ticked(&mut app, "options.supply-border"), !before);
    }

    #[test]
    fn the_elapsed_time_switch_switches_it() {
        let mut app = app();
        activate(&mut app, "options.elapsed-game-time");
        assert!(app.world().resource::<Elapsed>().0);
    }

    #[test]
    fn a_notification_switch_can_be_pressed_only_while_what_its_under_is_on() {
        let mut app = app();
        let named = [("ToggleEngage", None), ("ToggleEngageAudioOnly", None)];
        let named = named.map(|(n, l)| (n.to_string(), l)).to_vec();
        app.world_mut().resource_mut::<Options>().notifications = Notification::all(named);
        activate(&mut app, "options.tab.audio");
        activate(&mut app, "options.tab.game");
        let usable =
            |app: &mut App| !control(app, "options.notification.toggleengageaudioonly").disabled;
        let engage = "options.notification.toggleengage";
        let on = ticked(&mut app, engage);
        assert_eq!(usable(&mut app), on);
        activate(&mut app, engage);
        assert_eq!(usable(&mut app), !on);
    }

    #[test]
    fn the_names_switch_hides_names_over_things() {
        let mut app = app();
        activate(&mut app, "options.names");
        assert!(!app.world().resource::<ObjectNames>().0);
    }

    #[test]
    fn the_auto_place_switch_leaves_placing_structures_to_the_player() {
        let mut app = app();
        activate(&mut app, "options.auto-place-structures");
        assert!(!app.world().resource::<AutoPlacing>().0);
    }

    #[test]
    fn the_camera_rotation_switch_lets_the_view_turn() {
        let mut app = app();
        assert!(!app.world().resource::<CameraRotation>().0);
        activate(&mut app, "options.camera-rotation");
        assert!(app.world().resource::<CameraRotation>().0);
    }

    #[test]
    fn the_damage_numbers_switch_shows_them() {
        let mut app = app();
        assert!(!app.world().resource::<DamageNumbers>().0);
        activate(&mut app, "options.damage-numbers");
        assert!(app.world().resource::<DamageNumbers>().0);
    }

    #[test]
    fn the_tooltips_and_confirmation_switches_turn_them_off() {
        let mut app = app();
        activate(&mut app, "options.tooltips");
        assert!(!app.world().resource::<Tooltips>().0);
        activate(&mut app, "options.confirmation-dialogs");
        assert!(!app.world().resource::<Confirming>().0);
    }

    /// Where the speed slider is, whether it's greyed and what it says the
    /// speed is.
    fn speed_slider(app: &mut App) -> (f32, bool, String) {
        let at = level(app, "options.game-speed");
        let greyed = control(app, "options.game-speed").disabled;
        (at.share, greyed, at.words)
    }

    #[test]
    fn the_game_speed_rests_greyed_at_normal_outside_a_match() {
        let mut app = app();
        app.update();
        let (at, greyed, said) = speed_slider(&mut app);
        assert_eq!((at, greyed, said.as_str()), (0.5, true, "100%"));
    }

    #[test]
    fn the_scroll_speed_slider_sets_the_top_speed_to_its_nearest_tenth() {
        let mut app = app_on(Screen::Options);
        app.update();
        let id = "options.camera-scroll-speed";
        let at = level(&mut app, id).share;
        assert!((at - 9.0 / 29.0).abs() < 1e-6, "the built-in 10");
        // Halfway from 1 to 30 is 15.5.
        slide_to(&mut app, id, 0.5);
        assert_eq!(app.world().resource::<ScrollSpeed>().0, 15.5);
        slide_to(&mut app, id, 0.123);
        assert_eq!(app.world().resource::<ScrollSpeed>().0, 4.6);
    }

    #[test]
    fn the_zoom_slider_shows_and_sets_the_remembered_zoom() {
        let mut app = app_on(Screen::Options);
        app.insert_resource(CameraZoom(0.5));
        app.update();
        let id = "options.camera-zoom";
        assert_eq!(level(&mut app, id).share, 0.0, "past its nearest, at In");
        slide_to(&mut app, id, 0.5);
        assert_eq!(app.world().resource::<CameraZoom>().0, 1.05);
    }

    #[test]
    fn the_game_speed_slider_sets_the_speed_to_its_nearest_step() {
        let mut app = app_on(Screen::Match);
        app.insert_resource(Orders::default());
        app.update();
        let (at, greyed, said) = speed_slider(&mut app);
        assert_eq!((at, greyed, said.as_str()), (0.5, false, "100%"));
        // 1.2 of the way from -2 to 2 is nearest 1, twice as fast.
        slide_to(&mut app, "options.game-speed", 0.8);
        assert_eq!(app.world().resource::<Orders>().speeding(), 2.0);
        let (at, _, said) = speed_slider(&mut app);
        assert_eq!((at, said.as_str()), (0.75, "200%"));
    }

    #[test]
    fn each_tab_offers_its_own_settings_alone() {
        let mut app = app();
        let settings = |app: &mut App| -> Vec<String> {
            let all = ids(app, "options.").into_iter();
            all.filter(|id| {
                !id.starts_with("options.tab.") && !Does::ALL.map(Does::id).contains(&id.as_str())
            })
            .collect()
        };
        assert!(settings(&mut app).contains(&"options.hotkeys".to_string()));
        activate(&mut app, "options.hotkeys");
        activate(&mut app, "options.tab.network");
        assert_eq!(settings(&mut app), ["options.nickname"]);
        assert!(control(&mut app, "options.tab.network").chosen);
        assert!(!control(&mut app, "options.tab.game").chosen);
        activate(&mut app, "options.tab.audio");
        assert_eq!(
            settings(&mut app),
            [
                "options.volume.main",
                "options.volume.fx",
                "options.volume.speech",
                "options.volume.music",
                "options.sound.chat",
                "options.sound.replies",
            ]
        );
    }

    #[test]
    fn our_interface_draws_every_control() {
        let mut app = app();
        for tab in Tab::ALL {
            activate(&mut app, tab.id());
            let all = components::list(app.world_mut());
            assert!(all.len() > Tab::ALL.len() + Does::ALL.len());
            let world = app.world_mut();
            let drawn: Vec<_> = world.query::<&Draws>().iter(world).map(|d| d.0).collect();
            for control in all {
                assert!(drawn.contains(&control.entity), "{}", control.id);
            }
        }
    }

    #[test]
    fn escape_closes_the_open_list_and_then_the_options() {
        let mut app = app();
        activate(&mut app, "options.hotkeys");
        press(&mut app, "esc");
        assert_eq!(*app.world().resource::<Open>(), Open(None));
        assert!(!ids(&mut app, "options.ok").is_empty());
        press(&mut app, "esc");
        assert_eq!(*app.world().resource::<State<Screen>>(), Screen::MainMenu);
    }

    #[test]
    fn keys_are_left_to_a_question_over_the_options() {
        let mut app = app();
        let question = app.world_mut().spawn(crate::confirm::Question).id();
        for key in ["enter", "esc"] {
            press(&mut app, key);
            assert_eq!(*app.world().resource::<State<Screen>>(), Screen::Options);
        }
        app.world_mut().despawn(question);
        press(&mut app, "enter");
        assert_eq!(*app.world().resource::<State<Screen>>(), Screen::MainMenu);
    }

    fn shown(app: &App) -> Screen {
        *app.world().resource::<State<Screen>>().get()
    }

    /// Changes something on every tab, of every kind.
    fn change(app: &mut App) {
        activate(app, "options.tab.game");
        activate(app, "options.tooltips");
        slide_to(app, "options.camera-scroll-speed", 1.0);
        slide_to(app, "options.message-log.lines", 1.0);
        activate(app, "options.hotkeys");
        activate(app, "options.hotkeys.visual");
        activate(app, "options.tab.video");
        activate(app, "options.anti-aliasing");
        activate(app, "options.anti-aliasing.off");
        activate(app, "options.ui-scale");
        activate(app, "options.ui-scale.150");
        activate(app, "options.tab.audio");
        slide_to(app, "options.volume.fx", 0.25);
        slide_to(app, "options.volume.fx", 0.5);
        activate(app, "options.sound.replies");
    }

    /// What everything the options set is set to.
    fn standing(app: &mut App) -> HashMap<Setting, Value> {
        let all = |settings: Settings| settings.all();
        app.world_mut().run_system_cached(all).unwrap()
    }

    #[test]
    fn cancel_puts_back_what_was_changed_on_every_tab_and_ok_keeps_it() {
        let mut app = app();
        let before = standing(&mut app);
        change(&mut app);
        let changed = standing(&mut app);
        assert_ne!(changed, before);
        press(&mut app, "enter");
        assert_eq!(shown(&app), Screen::MainMenu);
        assert_eq!(standing(&mut app), changed);

        let mut app = app_on(Screen::Options);
        change(&mut app);
        press(&mut app, "esc");
        assert_eq!(shown(&app), Screen::MainMenu);
        assert_eq!(standing(&mut app), before);
    }

    #[test]
    fn cancel_puts_back_the_interface_and_what_changed_before_it() {
        let mut app = app();
        let before = standing(&mut app);
        activate(&mut app, "options.tooltips");
        activate(&mut app, "options.tab.video");
        activate(&mut app, "options.hud");
        activate(&mut app, "options.hud.original");
        app.update();
        assert_eq!(*app.world().resource::<Hud>(), Hud::Original);
        activate(&mut app, "options.cancel");
        assert_eq!(standing(&mut app), before);
    }

    #[test]
    fn cancel_puts_back_the_window_and_its_size() {
        let mut app = app();
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let before = standing(&mut app);
        activate(&mut app, "options.tab.video");
        for (list, pick) in [
            ("options.resolution", "options.resolution.1600x900"),
            ("options.display", "options.display.borderless"),
        ] {
            activate(&mut app, list);
            activate(&mut app, pick);
        }
        assert_ne!(standing(&mut app), before);
        activate(&mut app, "options.cancel");
        assert_eq!(standing(&mut app), before);
    }

    #[test]
    fn cancel_puts_back_a_nickname_typed_and_that_none_was_set() {
        let mut app = app();
        activate(&mut app, "options.tab.network");
        app.update();
        activate(&mut app, "options.nickname");
        // Typed, not Defaults.
        press(&mut app, "d");
        app.update();
        assert_eq!(nickname(&app), "Playerd");
        assert!(app.world().resource::<NicknameSet>().0);
        press(&mut app, "esc");
        assert_eq!(nickname(&app), "Player");
        assert!(!app.world().resource::<NicknameSet>().0);
    }

    #[test]
    fn cancel_leaves_what_changed_from_elsewhere_meanwhile() {
        let mut app = app_on(Screen::Match);
        app.insert_resource(Orders::default());
        app.update();
        app.insert_resource(Elapsed(true));
        slide_to(&mut app, "options.game-speed", 1.0);
        assert_eq!(app.world().resource::<Orders>().speeding(), 4.0);
        activate(&mut app, "options.cancel");
        assert_eq!(app.world().resource::<Orders>().speeding(), 1.0);
        assert!(app.world().resource::<Elapsed>().0);
    }

    #[test]
    fn defaults_goes_back_to_stock_but_for_the_window_and_interface() {
        let mut app = app();
        take_stock(app.world_mut());
        let stock = standing(&mut app);
        change(&mut app);
        let changed = standing(&mut app);
        press(&mut app, "d");
        assert_eq!(shown(&app), Screen::Options);
        let now = standing(&mut app);
        for (setting, value) in &now {
            let from = match setting.has_default() {
                true => &stock,
                false => &changed,
            };
            assert_eq!(value, &from[setting], "{setting:?}");
        }
        assert_eq!(app.world().resource::<UiScaleSetting>().0, 1.5);
        // And Cancel puts back what they were before that.
        activate(&mut app, "options.cancel");
        assert_eq!(standing(&mut app), stock);
    }

    #[test]
    fn defaults_then_cancel_puts_back_the_players_own() {
        let mut app = app();
        take_stock(app.world_mut());
        let stock = standing(&mut app);
        change(&mut app);
        press(&mut app, "enter");
        let own = standing(&mut app);
        for (key, after) in [("esc", &own), ("enter", &stock)] {
            app.insert_resource(NextState::Pending(Screen::Options));
            app.update();
            press(&mut app, "d");
            press(&mut app, key);
            let now = standing(&mut app);
            for (setting, value) in now.iter().filter(|(s, _)| s.has_default()) {
                assert_eq!(value, &after[setting], "{key}: {setting:?}");
            }
        }
    }

    #[test]
    fn the_defaults_button_asks_first() {
        let mut app = app();
        take_stock(app.world_mut());
        let stock = standing(&mut app);
        activate(&mut app, "options.tooltips");
        let own = standing(&mut app);
        for (answer, after) in [("confirm.cancel", &own), ("confirm.ok", &stock)] {
            activate(&mut app, "options.defaults");
            assert_eq!(standing(&mut app), own);
            activate(&mut app, answer);
            assert_eq!(&standing(&mut app), after);
            assert_eq!(shown(&app), Screen::Options);
        }
    }

    #[test]
    fn defaults_drops_a_nickname_being_typed_and_marks_an_open_list_anew() {
        let mut app = app();
        take_stock(app.world_mut());
        activate(&mut app, "options.tab.network");
        app.update();
        activate(&mut app, "options.nickname");
        press(&mut app, "x");
        app.update();
        assert_eq!(nickname(&app), "Playerx");
        activate(&mut app, "options.defaults");
        activate(&mut app, "confirm.ok");
        app.update();
        assert_eq!(nickname(&app), "Player");
        assert!(shown_nickname(&mut app).starts_with("Player_"));
        assert!(!app.world().resource::<NicknameSet>().0);

        activate(&mut app, "options.tab.game");
        activate(&mut app, "options.hotkeys");
        activate(&mut app, "options.hotkeys.visual");
        activate(&mut app, "options.hotkeys");
        press(&mut app, "d");
        assert_eq!(
            marked(&mut app, "options.hotkeys."),
            ["options.hotkeys.classic"]
        );
    }

    #[test]
    fn the_options_open_on_the_tab_they_were_left_on() {
        let mut app = app();
        activate(&mut app, "options.tab.audio");
        for screen in [Screen::MainMenu, Screen::Options] {
            app.insert_resource(NextState::Pending(screen));
            app.update();
        }
        assert!(control(&mut app, "options.tab.audio").chosen);
        assert!(!ids(&mut app, "options.volume.main").is_empty());
    }

    #[test]
    fn both_interfaces_have_the_same_controls() {
        let mut app = app();
        for tab in Tab::ALL {
            activate(&mut app, tab.id());
            app.insert_resource(Hud::Modern);
            app.update();
            let ours = ids(&mut app, "options.");
            app.insert_resource(Hud::Original);
            app.update();
            app.update();
            assert_eq!(ids(&mut app, "options."), ours);
            let world = app.world_mut();
            let by = world.query::<&DrawnBy>().single(world).unwrap();
            assert_eq!(by.0, Hud::Original);
        }
    }

    /// K2's slider for it moves in doublings, and AA's in halves of one.
    #[test]
    fn the_speed_is_the_nearest_step_of_the_slider() {
        let mut options = options(None);
        assert_eq!(options.speed(0.6), 0.5);
        options.step = 1.0;
        assert_eq!(options.speed(0.6), 1.0);
        assert_eq!(options.speed(3.0), 2.0);
    }
}
