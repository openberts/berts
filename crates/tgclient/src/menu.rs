//! The menus before a match: the main menu and the kinds of new game, which
//! open over the same screen, as the game has them.

use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;
use tgrender::textures;

use crate::components::{Control, ControlOf, Described};
use crate::drawn::{self, Drawn};
use crate::hud::Hud;
use crate::ui::{Font, Ink, Surface, backed, disabled, label, panel};
use crate::{Data, Look, Screen, confirm};

pub(crate) mod original;

pub struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_sub_state::<MenuPage>()
            .init_resource::<Logo>()
            .add_systems(
                OnEnter(Screen::MainMenu),
                (
                    read_logo,
                    describe_link,
                    backdrop.run_if(modern),
                    (crate::background::start, original::stage)
                        .chain()
                        .run_if(not(modern)),
                )
                    .chain(),
            );
        for page in [MenuPage::Top, MenuPage::NewGame, MenuPage::Multiplayer] {
            app.add_systems(
                OnEnter(page),
                (
                    describe,
                    spawn.run_if(modern),
                    original::spawn.run_if(not(modern)),
                )
                    .chain(),
            );
        }
    }
}

fn modern(hud: Res<Hud>) -> bool {
    *hud == Hud::Modern
}

/// Which of the main menu's columns is up.
#[derive(SubStates, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
#[source(Screen = Screen::MainMenu)]
pub(crate) enum MenuPage {
    #[default]
    Top,
    NewGame,
    Multiplayer,
}

/// Asks whether to exit the game, and does if so.
fn ask_quit(_: On<Activate>, mut commands: Commands, words: Res<confirm::Words>) {
    confirm::confirm(&mut commands, &words, Screen::MainMenu, "Quit?", quit);
}

/// An observer that exits the game.
pub fn quit(_: On<Activate>, mut exit: MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

/// An observer that moves to another screen.
pub fn go(to: Screen) -> impl Fn(On<Activate>, ResMut<NextState<Screen>>) {
    move |_, mut next| next.set(to)
}

/// An observer that opens one of the main menu's columns, from its own
/// screen or another.
pub fn open(
    page: MenuPage,
) -> impl Fn(On<Activate>, ResMut<NextState<Screen>>, ResMut<NextState<MenuPage>>) {
    move |_, mut screen, mut next| {
        screen.set_if_different(Screen::MainMenu);
        next.set(page);
    }
}

/// This project's page, which the main menu links to.
const PAGE: &str = env!("CARGO_PKG_REPOSITORY");

/// GitHub's mark, white on clear, and how big our own interface draws it.
const MARK: &str = "UI/Modern/Icons/github.svg";
const MARK_SIZE: f32 = 18.0;

/// The link to [`PAGE`], there whichever column is up.
#[derive(Component)]
struct PageLink;

fn describe_link(mut commands: Commands) {
    let root = commands
        .spawn((PageLink, DespawnOnExit(Screen::MainMenu)))
        .id();
    commands
        .spawn((Control::new("menu.github", "GitHub"), ControlOf(root)))
        .observe(open_page);
}

/// Opens [`PAGE`] in the player's browser, unless there's no window and so
/// nobody to see it.
fn open_page(_: On<Activate>, windows: Query<(), With<PrimaryWindow>>) {
    if windows.is_empty() {
        info!("not opening {PAGE} without a window");
    } else if let Err(e) = ::open::that_detached(PAGE) {
        warn!("can't open {PAGE}: {e}");
    }
}

/// What stays on the main menu's screen whichever column is up.
/// The camera comes with [`crate::backdrop`].
fn backdrop(
    mut commands: Commands,
    look: Res<Look>,
    link: Single<Entity, (With<PageLink>, Without<Drawn>)>,
    described: Described,
    data: Res<Data>,
    mut images: ResMut<Assets<Image>>,
    formats: Res<CompressedImageFormatSupport>,
) {
    // Twice as big as it's drawn, for screens with that many pixels.
    let height = (MARK_SIZE * 2.0) as u32;
    let mark = textures::read_at(&data.0, MARK, height, formats.0, true).map(|i| images.add(i));
    let version = format!("Version {}", look.version);
    let mut backing = commands.spawn((
        // Backed to be read over the map.
        panel(
            Surface::Hud,
            Node {
                position_type: PositionType::Absolute,
                left: px(16),
                bottom: px(12),
                // As much round the button on each side, and more after
                // the words, which have no frame of their own.
                padding: UiRect::all(px(6)).with_right(px(12)),
                align_items: AlignItems::Center,
                column_gap: px(10),
                ..default()
            },
        ),
        DespawnOnExit(Screen::MainMenu),
    ));
    backing.with_children(|backing| {
        for control in described.controls(*link) {
            let node = Node {
                padding: UiRect::all(px(6)),
                ..crate::ui::padded()
            };
            let look = (crate::ui::clickable(crate::ui::card(node)), crate::ui::Card);
            let mut button = backing.spawn(look);
            button.with_children(|button| {
                if let Some(mark) = &mark {
                    button.spawn((
                        ImageNode::new(mark.clone()),
                        Node {
                            width: px(MARK_SIZE),
                            height: px(MARK_SIZE),
                            ..default()
                        },
                        Pickable::IGNORE,
                    ));
                }
            });
            drawn::draws(&mut button, control.entity);
        }
        backing.spawn(label(version, Font::Body, Ink::Muted));
    });
    commands.entity(*link).insert(Drawn);
}

/// The column of buttons down the right of the menus, as the game has it.
fn column(commands: &mut Commands, page: MenuPage) -> Entity {
    let root = commands
        .spawn((
            DespawnOnExit(page),
            Node {
                width: percent(100),
                height: percent(100),
                justify_content: JustifyContent::End,
                ..default()
            },
        ))
        .id();
    commands.spawn((ChildOf(root), side())).id()
}

/// A [`column`]'s panel, for other pages to have one like it.
pub fn side() -> impl Bundle {
    backed(
        Surface::Panel,
        Node {
            width: px(320),
            height: percent(100),
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(32)),
            row_gap: px(12),
            ..default()
        },
    )
}

/// Pushes the buttons after it to the bottom of a [`column`].
pub fn spacer() -> impl Bundle {
    Node {
        flex_grow: 1.0,
        ..default()
    }
}

/// What a column's controls are on.
#[derive(Component)]
struct Column;

/// Which of the menu's controls one is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    NewGame,
    Multiplayer,
    Options,
    Exit,
    Campaign,
    Custom,
    /// There only where the game has it.
    WorldWar,
    Lan,
    /// Not there yet, so can't be used.
    Internet,
    Back,
}

/// Describes the controls of the column that's up, for either interface to
/// draw.
fn describe(mut commands: Commands, page: Res<State<MenuPage>>, data: Res<Data>) {
    let page = *page.get();
    let world_war = page == MenuPage::NewGame && !data.0.dynamic_campaigns().is_empty();
    offer(&mut commands, page, world_war);
}

fn offer(commands: &mut Commands, page: MenuPage, world_war: bool) {
    let root = commands.spawn((Column, DespawnOnExit(page))).id();
    let control = |part, id: &str, words: &str| (Control::new(id, words), part, ControlOf(root));
    match page {
        MenuPage::Top => {
            (commands.spawn(control(Part::NewGame, "menu.new-game", "New Game")))
                .observe(open(MenuPage::NewGame));
            (commands.spawn(control(
                Part::Multiplayer,
                "menu.multiplayer",
                "Multiplayer",
            )))
            .observe(open(MenuPage::Multiplayer));
            (commands.spawn(control(Part::Options, "menu.options", "Options")))
                .observe(go(Screen::Options));
            (commands.spawn(control(Part::Exit, "menu.exit", "Exit"))).observe(ask_quit);
        }
        MenuPage::NewGame => {
            (commands.spawn(control(Part::Campaign, "menu.campaign", "Campaign")))
                .observe(go(Screen::Campaign));
            (commands.spawn(control(Part::Custom, "menu.custom", "Custom")))
                .observe(go(Screen::Lobby));
            if world_war {
                (commands.spawn(control(Part::WorldWar, "menu.world-war", "World War II")))
                    .observe(go(Screen::WorldWar));
            }
        }
        MenuPage::Multiplayer => {
            (commands.spawn(control(Part::Lan, "menu.lan", "LAN"))).observe(go(Screen::Lan));
            let internet = control(Part::Internet, "menu.internet", "Internet");
            commands.spawn((internet, InteractionDisabled));
        }
    }
    if page != MenuPage::Top {
        (commands.spawn(control(Part::Back, "menu.back", "Back"))).observe(open(MenuPage::Top));
    }
}

/// Our own emblem, for where the game has its logo.
#[derive(Resource, Default)]
struct Logo(Option<Handle<Image>>);

/// Reads the [`Logo`] the first time the menu's up.
fn read_logo(
    mut logo: ResMut<Logo>,
    mut images: ResMut<Assets<Image>>,
    formats: Res<CompressedImageFormatSupport>,
    look: Res<Look>,
    data: Res<Data>,
    mut read: Local<bool>,
) {
    let Some(path) = look.logo.as_deref().filter(|_| !*read) else {
        return;
    };
    *read = true;
    if !data.0.exists(path) {
        warn!("no logo {path} in the data");
    }
    logo.0 = textures::read(&data.0, path, formats.0, true).map(|i| images.add(i));
}

/// Draws the column that's up in our own interface.
fn spawn(
    mut commands: Commands,
    page: Res<State<MenuPage>>,
    controls: Single<Entity, (With<Column>, Without<Drawn>)>,
    described: Described,
    parts: Query<&Part>,
    look: Res<Look>,
    logo: Res<Logo>,
) {
    let page = *page.get();
    let column = column(&mut commands, page);
    match &logo.0 {
        _ if page != MenuPage::Top => {}
        Some(logo) => {
            commands.spawn((
                ImageNode::new(logo.clone()),
                Node {
                    width: percent(100),
                    aspect_ratio: Some(1.0),
                    margin: UiRect::bottom(px(12)),
                    ..default()
                },
                ChildOf(column),
            ));
        }
        None => {
            let title = label(&look.title, Font::Title, Ink::Body);
            commands.spawn((title, ChildOf(column)));
        }
    }
    commands.entity(*controls).insert(Drawn);
    for part in described.controls(*controls) {
        if matches!(parts.get(part.entity), Ok(Part::Exit | Part::Back)) {
            commands.spawn((spacer(), ChildOf(column)));
        }
        let words = part.control.words.clone();
        if part.disabled {
            commands.spawn((disabled(words, Font::Large), ChildOf(column)));
            continue;
        }
        let button = crate::ui::button(words, Font::Large);
        let mut button = commands.spawn((button, ChildOf(column)));
        drawn::draws(&mut button, part.entity);
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;

    #[derive(Resource, Default)]
    struct Entered(u32);

    /// Presses a button that opens `page`.
    fn press(app: &mut App, page: MenuPage) {
        let world = app.world_mut();
        let entity = world.spawn_empty().observe(open(page)).id();
        world.trigger(Activate { entity });
        app.update();
    }

    #[test]
    fn columns_switch_without_leaving_the_screen() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin))
            .insert_state(Screen::MainMenu)
            .add_sub_state::<MenuPage>()
            .init_resource::<Entered>()
            .add_systems(OnEnter(Screen::MainMenu), |mut e: ResMut<Entered>| e.0 += 1);
        app.update();
        press(&mut app, MenuPage::NewGame);
        let page = |app: &App| *app.world().resource::<State<MenuPage>>().get();
        assert_eq!(page(&app), MenuPage::NewGame);
        press(&mut app, MenuPage::Top);
        assert_eq!(page(&app), MenuPage::Top);
        assert_eq!(app.world().resource::<Entered>().0, 1);
    }
    /// The ids of the controls `page` offers.
    fn offered(page: MenuPage, world_war: bool) -> Vec<String> {
        let mut world = World::new();
        offer(&mut world.commands(), page, world_war);
        world.flush();
        let listed = crate::components::list(&mut world).into_iter();
        listed.map(|control| control.id).collect()
    }

    #[test]
    fn world_war_ii_is_offered_only_where_the_game_has_it() {
        let has = [
            "menu.campaign",
            "menu.custom",
            "menu.world-war",
            "menu.back",
        ];
        assert_eq!(offered(MenuPage::NewGame, true), has);
        let hasnt = ["menu.campaign", "menu.custom", "menu.back"];
        assert_eq!(offered(MenuPage::NewGame, false), hasnt);
    }

    #[test]
    fn internet_is_there_but_cant_be_used() {
        let mut world = World::new();
        offer(&mut world.commands(), MenuPage::Multiplayer, false);
        world.flush();
        let used = crate::components::activate(&mut world, "menu.internet");
        assert_eq!(used, Err(crate::components::Unavailable::Disabled));
    }

    #[test]
    fn the_link_can_be_used_whichever_column_is_up() {
        for page in [MenuPage::Top, MenuPage::NewGame, MenuPage::Multiplayer] {
            let mut world = World::new();
            describe_link(world.commands());
            offer(&mut world.commands(), page, true);
            world.flush();
            // With no window, it opens nothing.
            let used = crate::components::activate(&mut world, "menu.github");
            assert_eq!(used, Ok(()));
        }
    }
}
