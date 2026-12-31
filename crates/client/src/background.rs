//! What the original's menus stand over, as
//! `docs/spec/campaigns.toml` says under "Menu background video": videos
//! played one after another, or a model's scene seen through a camera it
//! holds, whichever `UI/Menus/menu_background.tgi` has. The original's
//! main menu fills the screen with it, and the campaign screen has it
//! behind its missions; going from one to the other leaves it playing.

use bevy::image::CompressedImageFormatSupport;
use bevy::prelude::*;
use render::models::Models;
use render::{MapAssets, shot};

use crate::hud::Hud;
use crate::hud::original::laid;
use crate::video::Looping;
use crate::{Data, Screen};

/// Where it's laid out.
pub(crate) const FILE: &str = "UI/Menus/menu_background.tgi";
const PANEL: &str = "MenuBackground";
const VIDEOS: &str = "IntroCinematic";

/// How big a scene's picture is until it's fitted to where it's shown.
const SIZE: UVec2 = UVec2::new(1024, 768);

pub struct BackgroundPlugin;

impl Plugin for BackgroundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Background>().add_systems(
            Update,
            (
                stop.run_if(
                    |screen: Res<State<Screen>>, hud: Res<Hud>, data: Option<Res<Data>>| {
                        // The options change the interface over the lobby,
                        // where nothing starts it again but the lobby.
                        let swapped = *screen.get() == Screen::Lobby && hud.is_changed();
                        if !screen.is_changed() && !swapped {
                            return false;
                        }
                        let lobby = || data.is_some_and(|d| crate::lobby::has_background(&d.0));
                        !behind(*screen.get(), *hud, lobby)
                    },
                ),
                sharpen.run_if(any_with_component::<Scene>),
            ),
        );
    }
}

/// The picture it's drawn into, while there is one.
#[derive(Resource, Default)]
pub(crate) struct Background(pub(crate) Option<Handle<Image>>);

/// On everything that draws it.
#[derive(Component)]
pub(crate) struct Behind;

/// On the camera that draws a scene into the picture.
#[derive(Component)]
struct Scene;

/// Whether `screen` has it behind it, in the interface `hud`, where the
/// game's `lobby` may.
fn behind(screen: Screen, hud: Hud, lobby: impl FnOnce() -> bool) -> bool {
    match screen {
        Screen::Campaign => true,
        // The options go over the main menu.
        Screen::MainMenu | Screen::Options => hud == Hud::Original,
        Screen::Lobby => hud == Hud::Original && lobby(),
        _ => false,
    }
}

/// Starts it, unless it's showing already: the videos from one picked at
/// random.
pub(crate) fn start(
    mut commands: Commands,
    mut background: ResMut<Background>,
    data: Res<Data>,
    formats: Res<CompressedImageFormatSupport>,
    mut images: ParamSet<(ResMut<Assets<Image>>, MapAssets)>,
) {
    if background.0.is_some() {
        return;
    }
    let game = &data.0;
    let Some(panel) = game.screen_widget(FILE, PANEL) else {
        return;
    };
    let videos = panel.find(VIDEOS).map_or(Vec::new(), |v| v.videos.clone());
    if !videos.is_empty() {
        let first = (crate::random::Random::of_launch().next() * videos.len() as f32) as usize;
        let videos = Looping::new(videos, first, &mut images.p0());
        background.0 = Some(videos.image.clone());
        commands.spawn((videos, Behind));
        return;
    }
    let Some(scene) = panel.view.as_ref().and_then(|v| v.scenes.first()) else {
        return;
    };
    let picture = images.p0().add(shot::target(SIZE));
    let mut models = Models::new(game.clone(), formats.0, &[], false, "");
    let mut assets = images.p1();
    let (model, camera, into) = (&scene.model, &scene.camera, picture.clone());
    match models.stage_scene(&mut commands, &mut assets.models(), model, camera, into) {
        Some(spawned) => {
            for entity in spawned.all {
                commands.entity(entity).insert(Behind);
            }
            commands.entity(spawned.camera).insert(Scene);
            background.0 = Some(picture);
        }
        None => warn!("{model}: can't be shown behind the menus"),
    }
}

/// Draws a scene at the size the [`laid::Stage`] shows it.
fn sharpen(
    stages: Query<&Camera, With<laid::Drawer>>,
    background: Res<Background>,
    mut images: ResMut<Assets<Image>>,
) {
    let size = stages.iter().find_map(|c| c.physical_target_size());
    let Some((size, picture)) = size.zip(background.0.as_ref()) else {
        return;
    };
    let (_, size) = crate::hud::original::fit(size);
    if size.min_element() > 0
        && (images.get(picture)).is_some_and(|picture| picture.size() != size)
        && let Some(mut picture) = images.get_mut(picture)
    {
        *picture = shot::target(size);
    }
}

/// Takes it away.
fn stop(
    mut commands: Commands,
    mut background: ResMut<Background>,
    behind: Query<Entity, With<Behind>>,
) {
    background.0 = None;
    behind.iter().for_each(|e| commands.entity(e).despawn());
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;

    use super::*;

    #[test]
    fn it_plays_on_between_the_screens_that_have_it() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, BackgroundPlugin))
            .insert_resource(Hud::Original)
            .insert_state(Screen::MainMenu);
        let world = app.world_mut();
        world.resource_mut::<Background>().0 = Some(Handle::default());
        let drawing = world.spawn(Behind).id();
        let mut there = |screen| {
            let world = app.world_mut();
            world.resource_mut::<NextState<Screen>>().set(screen);
            app.update();
            let world = app.world();
            assert_eq!(
                world.get_entity(drawing).is_ok(),
                world.resource::<Background>().0.is_some()
            );
            world.get_entity(drawing).is_ok()
        };
        assert!(there(Screen::Campaign));
        assert!(there(Screen::MainMenu));
        assert!(!there(Screen::Loading));
    }

    #[test]
    fn our_own_main_menu_stands_over_a_map_instead() {
        assert!(behind(Screen::MainMenu, Hud::Original, || false));
        assert!(!behind(Screen::MainMenu, Hud::Modern, || true));
        assert!(behind(Screen::Campaign, Hud::Modern, || false));
        assert!(behind(Screen::Options, Hud::Original, || false));
        assert!(!behind(Screen::Options, Hud::Modern, || false));
        assert!(behind(Screen::Lobby, Hud::Original, || true));
        assert!(!behind(Screen::Lobby, Hud::Original, || false));
        assert!(!behind(Screen::Lobby, Hud::Modern, || true));
    }
}
