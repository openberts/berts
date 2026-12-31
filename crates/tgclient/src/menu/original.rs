//! The main menu as the original interface draws it, from its layouts,
//! fitted to the window at the layouts' 4:3 shape, over the menus'
//! [`background`](crate::background).

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use tgdata::widgets::Rect;

use super::{Column, MARK, MenuPage, PageLink, Part};
use crate::background::{self, Background};
use crate::components::Described;
use crate::drawn::{self, Drawn, Picture};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Drawer, Kit, Laid, Stage};
use crate::ui::ButtonId;
use crate::video::Looping;
use crate::{Look, Screen};

/// The layout files.
const MAIN: &str = "UI/Menus/main.tgi";
const SINGLE_PLAYER: &str = "UI/Menus/singleplayer_menu.tgi";
const MULTIPLAYER: &str = "UI/Menus/multiplayer.tgi";

const VERSION: &str = "MainMenuLabelVersion";

/// The globe that turns behind a gap in AA's columns, and the logo on the
/// background: a company's in AA, so left out, and the game's in K2.
const GLOBE: &str = "MiniMenuBackground";
const LOGO: &str = "MenuBackgroundLogo";

/// The badge that links to this project's page, covering what shows of the
/// publisher's logo in AA, and the size of the mark in its middle.
const BADGE: Rect = Rect {
    left: 23.0,
    top: 720.0,
    right: 118.0,
    bottom: 756.0,
};
const BADGE_MARK: f32 = 28.0;
const BADGE_COLOUR: Color = Color::srgb(0.141, 0.161, 0.184);
/// Where the version starts beside it, as AA lays it out. K2 has it in the
/// corner, where the badge goes.
const VERSION_LEFT: f32 = 130.0;

/// The shadow under the badge, like the one in the picture of the
/// publisher's logo. It's in shares of the badge so as to scale with it.
fn badge_shadow() -> BoxShadow {
    let across = |pixels: f32| percent(pixels / BADGE.width() * 100.0);
    let down = |pixels: f32| percent(pixels / BADGE.height() * 100.0);
    let colour = Color::BLACK.with_alpha(0.5);
    BoxShadow::new(colour, px(0), down(5.6), across(2.0), across(1.65))
}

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
    look: Res<Look>,
    background: Res<Background>,
    link: Single<Entity, (With<PageLink>, Without<Drawn>)>,
    described: Described,
    mut drawing: Drawing,
) {
    let on_screen = || DespawnOnExit(Screen::MainMenu);
    commands.spawn((Camera2d, Drawer, on_screen()));
    let window = (on_screen(), laid::window(Color::BLACK));
    let window = commands.spawn(window).id();
    let stage = laid::stage(&mut commands, window);
    drawing.draw(|kit| {
        let background = background.0.as_ref();
        backing(&mut commands, stage, background, look.version, kit);
    });
    commands.entity(*link).insert(Drawn);
    for control in described.controls(*link) {
        let mut button = commands.spawn((
            Laid::over(BADGE, Vec2::ZERO),
            Node::default(),
            Button,
            Hovered::default(),
            crate::ui::Click::PUSH,
            crate::ui::Blocks,
            ChildOf(stage),
        ));
        drawn::draws(&mut button, control.entity);
    }
}

/// The main menu as it shows behind something that goes over it on `stage`:
/// all of it there, and none of it to be used.
pub(crate) fn behind(
    commands: &mut Commands,
    stage: Entity,
    background: Option<&Handle<Image>>,
    version: &str,
    kit: &mut Kit,
) {
    backing(commands, stage, background, version, kit);
    let (file, name) = laid_out(MenuPage::Top);
    let widgets = kit.game().menu_widgets(file);
    let Some(panel) = widgets.iter().find(|w| w.name == name) else {
        return;
    };
    laid::view(commands, stage, panel, Rect::SCREEN, kit);
    let within = panel.bounds(Rect::SCREEN);
    for part in [Part::NewGame, Part::Multiplayer, Part::Options, Part::Exit] {
        if let Some(widget) = panel.child(button(part, MenuPage::Top)) {
            laid::button(commands, stage, (widget, within), "", false, kit)
                .remove::<(Button, ButtonId)>();
        }
    }
    // Keeps the pointer off it all.
    commands.spawn((
        Laid::over(Rect::SCREEN, Vec2::ZERO),
        Node::default(),
        crate::ui::Blocks,
        ChildOf(stage),
    ));
}

/// Draws what stays whichever column is up.
fn backing(
    commands: &mut Commands,
    stage: Entity,
    background: Option<&Handle<Image>>,
    version: &str,
    kit: &mut Kit,
) {
    if let Some(background) = background {
        commands.spawn(laid::pictured(stage, Rect::SCREEN, background.clone()));
    }
    if let Some(globe) = kit.game().screen_widget(background::FILE, GLOBE) {
        let videos = Looping::new(globe.videos.clone(), 0, kit.pictures.images());
        commands.spawn((
            laid::pictured(stage, globe.bounds(Rect::SCREEN), videos.image.clone()),
            videos,
        ));
    }
    if let Some(logo) = kit.game().screen_widget(background::FILE, LOGO) {
        let at = logo.bounds(Rect::SCREEN);
        for part in &logo.parts {
            laid::elements(commands, stage, part, at, kit);
        }
    }
    let widgets = kit.game().menu_widgets(MAIN);
    let label = widgets.iter().find(|w| w.name == VERSION);
    if let Some((label, part)) = label.and_then(|v| Some((v, v.label_part()?))) {
        let at = part.bounds.place(label.bounds(Rect::SCREEN));
        let words = format!("Version {version}");
        let at = Laid {
            at: Some(Vec2::new(VERSION_LEFT, BADGE.top)),
            height: Some(BADGE.height()),
            ..Laid::over(at, Vec2::ZERO)
        };
        let version = laid::label(commands, stage, at, part, words, kit);
        // Level with the badge's middle.
        commands.entity(version).insert(Node {
            align_items: AlignItems::Center,
            ..default()
        });
    }
    commands.spawn((
        Laid::over(BADGE, Vec2::ZERO),
        Node::default(),
        BackgroundColor(BADGE_COLOUR),
        badge_shadow(),
        Pickable::IGNORE,
        ChildOf(stage),
    ));
    if let Some((mark, _)) = kit.pictures.sized(MARK) {
        let across = (BADGE.width() - BADGE_MARK) / 2.0;
        let down = (BADGE.height() - BADGE_MARK) / 2.0;
        let at = Rect {
            left: BADGE.left + across,
            top: BADGE.top + down,
            right: BADGE.right - across,
            bottom: BADGE.bottom - down,
        };
        commands.spawn(laid::pictured(stage, at, mark));
    }
}

/// Draws the column that's up.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn(
    mut commands: Commands,
    page: Res<State<MenuPage>>,
    // Not the one a question's drawn on.
    stage: Single<Entity, (With<Stage>, Without<Picture>)>,
    controls: Single<Entity, (With<Column>, Without<Drawn>)>,
    described: Described,
    parts: Query<&Part>,
    mut drawing: Drawing,
) {
    let page = *page.get();
    commands.entity(*controls).insert(Drawn);
    let (file, name) = laid_out(page);
    drawing.draw(|kit| {
        let widgets = kit.game().menu_widgets(file);
        let Some(panel) = widgets.iter().find(|w| w.name == name) else {
            return;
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
        laid::view(&mut commands, column, panel, Rect::SCREEN, kit);
        let within = panel.bounds(Rect::SCREEN);
        for control in described.controls(*controls) {
            let Ok(&part) = parts.get(control.entity) else {
                continue;
            };
            let Some(widget) = panel.child(button(part, page)) else {
                continue;
            };
            let (placed, disabled) = ((widget, within), control.disabled);
            let mut drawn = laid::button(&mut commands, column, placed, "", disabled, kit);
            drawn::draws(&mut drawn, control.entity);
        }
    });
}
