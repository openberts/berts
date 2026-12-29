//! The main menu as the original interface draws it, from its layouts,
//! fitted to the window at the layouts' 4:3 shape, over the menus'
//! [`background`](crate::background).

use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use bevy::text::Font as Face;
use tgdata::widgets::Rect;

use super::{Column, MenuPage, Part};
use crate::background::{self, Background};
use crate::components::Described;
use crate::drawn::{self, Drawn};
use crate::hud::original::Pictures;
use crate::hud::original::laid::{self, Drawer, Kit, Laid, Stage};
use crate::hud::original::lettering::Letters;
use crate::video::Looping;
use crate::{Data, Look, Screen};

/// The layout files.
const MAIN: &str = "UI/Menus/main.tgi";
const SINGLE_PLAYER: &str = "UI/Menus/singleplayer_menu.tgi";
const MULTIPLAYER: &str = "UI/Menus/multiplayer.tgi";

const VERSION: &str = "MainMenuLabelVersion";

/// The globe that turns behind a gap in AA's columns, and the logo on the
/// background: a company's in AA, so left out, and the game's in K2.
const GLOBE: &str = "MiniMenuBackground";
const LOGO: &str = "MenuBackgroundLogo";

/// A column's layout file and panel.
fn laid_out(page: MenuPage) -> (&'static str, &'static str) {
    match page {
        MenuPage::Top => (MAIN, "MainMenu"),
        MenuPage::NewGame => (SINGLE_PLAYER, "SinglePlayerMenu"),
        MenuPage::Multiplayer => (MULTIPLAYER, "MultiplayerMenu"),
    }
}

/// The button that draws a control of the column `page`.
fn button(part: Part, page: MenuPage) -> &'static str {
    match part {
        Part::NewGame => "MainMenuButtonSinglePlayer",
        Part::Multiplayer => "MainMenuButtonMultiplayer",
        Part::Options => "MainMenuButtonOptions",
        Part::Exit => "MainMenuButtonQuit",
        Part::Campaign => "SinglePlayerMenuButtonCampaign",
        Part::Custom => "SinglePlayerMenuButtonCustom",
        Part::WorldWar => "SinglePlayerMenuButtonMetagame",
        Part::Lan => "MultiplayerMenuButtonLAN",
        Part::Internet => "MultiplayerMenuButtonInternet",
        Part::Back if page == MenuPage::Multiplayer => "MultiplayerMenuButtonMain",
        Part::Back => "SinglePlayerMenuButtonMain",
    }
}

/// Sets up what stays whichever column is up: the background, what's
/// on it, and the version.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage(
    mut commands: Commands,
    data: Res<Data>,
    look: Res<Look>,
    background: Res<Background>,
    mut images: ResMut<Assets<Image>>,
    mut faces: ResMut<Assets<Face>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    let game = &data.0;
    let on_screen = || DespawnOnExit(Screen::MainMenu);
    commands.spawn((Camera2d, Drawer, on_screen()));
    let window = commands
        .spawn((
            on_screen(),
            Node {
                width: percent(100),
                height: percent(100),
                ..default()
            },
            BackgroundColor(Color::BLACK),
        ))
        .id();
    let stage = commands
        .spawn((
            Stage,
            Node {
                position_type: PositionType::Absolute,
                overflow: Overflow::clip(),
                ..default()
            },
            ChildOf(window),
        ))
        .id();
    if let Some(background) = &background.0 {
        commands.spawn((
            Laid::over(Rect::SCREEN, Vec2::ZERO),
            Node::default(),
            ImageNode::new(background.clone()).with_mode(NodeImageMode::Stretch),
            Pickable::IGNORE,
            ChildOf(stage),
        ));
    }
    if let Some(globe) = game.screen_widget(background::FILE, GLOBE) {
        let videos = Looping::new(globe.videos.clone(), 0, &mut images);
        commands.spawn((
            Laid::over(globe.bounds(Rect::SCREEN), Vec2::ZERO),
            Node::default(),
            ImageNode::new(videos.image.clone()).with_mode(NodeImageMode::Stretch),
            videos,
            Pickable::IGNORE,
            ChildOf(stage),
        ));
    }
    let strings = game.strings();
    let mut kit = Kit {
        pictures: &mut Pictures::new(game, None, &mut images, formats.0).without_logos(),
        letters: &mut Letters::default(),
        faces: &mut faces,
        strings: &strings,
    };
    if let Some(logo) = game.screen_widget(background::FILE, LOGO) {
        let at = logo.bounds(Rect::SCREEN);
        for part in &logo.parts {
            laid::elements(&mut commands, stage, part, at, &mut kit);
        }
    }
    let widgets = game.menu_widgets(MAIN);
    let version = widgets.iter().find(|w| w.name == VERSION);
    if let Some((version, part)) = version.and_then(|v| Some((v, v.label_part()?))) {
        let at = part.bounds.place(version.bounds(Rect::SCREEN));
        let words = format!("Version {}", look.version);
        let at = Laid::over(at, Vec2::ZERO);
        laid::label(&mut commands, stage, at, part, words, &mut kit);
    }
}

/// Draws the column that's up.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn(
    mut commands: Commands,
    page: Res<State<MenuPage>>,
    stage: Single<Entity, With<Stage>>,
    controls: Single<Entity, (With<Column>, Without<Drawn>)>,
    described: Described,
    parts: Query<&Part>,
    data: Res<Data>,
    mut images: ResMut<Assets<Image>>,
    mut faces: ResMut<Assets<Face>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    let page = *page.get();
    commands.entity(*controls).insert(Drawn);
    let (file, name) = laid_out(page);
    let game = &data.0;
    let widgets = game.menu_widgets(file);
    let Some(panel) = widgets.iter().find(|w| w.name == name) else {
        return;
    };
    let strings = game.strings();
    let mut kit = Kit {
        pictures: &mut Pictures::new(game, None, &mut images, formats.0).without_logos(),
        letters: &mut Letters::default(),
        faces: &mut faces,
        strings: &strings,
    };
    let column = commands
        .spawn((
            DespawnOnExit(page),
            Laid::over(Rect::SCREEN, Vec2::ZERO),
            Node::default(),
            Pickable::IGNORE,
            ChildOf(*stage),
        ))
        .id();
    if let Some(view) = &panel.view {
        laid::elements(&mut commands, column, view, Rect::SCREEN, &mut kit);
    }
    let within = panel.bounds(Rect::SCREEN);
    for control in described.controls(*controls) {
        let Ok(&part) = parts.get(control.entity) else {
            continue;
        };
        let Some(widget) = panel.child(button(part, page)) else {
            continue;
        };
        let placed = (widget, within);
        let mut drawn = laid::button(
            &mut commands,
            column,
            placed,
            "",
            control.disabled,
            &mut kit,
        );
        drawn::draws(&mut drawn, control.entity);
    }
}
