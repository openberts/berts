//! The window and the interface around a match: screenshots, pressing
//! buttons and keys, clicking the map, and pausing.

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured};
use bevy::time::Real;
use render::shot::Taken;

use crate::{Orders, Screen};
use sim::Action;

use super::Refused;
use super::play::barred;
use super::{Driver, SETTLE_FRAMES};

/// Saves what the window shows to `path`, which the next request waits for.
pub(super) fn screenshot(world: &mut World, path: &str) {
    let path = std::path::PathBuf::from(path);
    // A windowless run draws to an image, which is saved once it's settled.
    if !render::shot::take(world, path.clone()) {
        world.spawn(Screenshot::primary_window()).observe(
            move |captured: On<ScreenshotCaptured>, mut commands: Commands| {
                let saved = render::shot::save(&captured.image, &path).map(|_| path.clone());
                commands.trigger(Taken(saved));
            },
        );
    }
    super::awaiting_shot(world);
}

/// Says how a screenshot went, and lets the next request run.
pub(crate) fn shot_taken(taken: On<Taken>, mut driver: ResMut<Driver>) {
    let said = match &taken.0 {
        Ok(path) => format!("saved {}", path.display()),
        Err(e) => format!("screenshot: {e}"),
    };
    if let (Err(e), Some(driven)) = (&taken.0, &mut driver.driven) {
        *driven = Err(e.clone().into());
    }
    driver.say(&said);
    driver.shots = driver.shots.saturating_sub(1);
}

/// A button on screen, as `ui` lists it: a component's control, or any
/// other that's drawn.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct UiButton {
    pub(crate) id: String,
    /// What it says, or what's typed in it, where that's known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) words: Option<String>,
    /// The current choice of its group, or switched on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) chosen: bool,
    /// Whether it can't be pressed at all.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) disabled: bool,
    /// Why it can't do anything now, if it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dimmed: Option<String>,
}

/// What `ui` says: the buttons on screen, the components' first and then
/// the rest in reading order, and how many more have no id to press them
/// by.
#[derive(Debug, Clone, PartialEq, serde::Serialize, schemars::JsonSchema)]
pub(crate) struct Ui {
    pub(crate) buttons: Vec<UiButton>,
    pub(crate) unnamed: usize,
}

pub(crate) fn ui(world: &mut World) -> Ui {
    let (buttons, unnamed) = super::input::buttons(world);
    let drawn: Vec<UiButton> = (buttons.iter().filter(|b| !b.draws))
        .map(|b| UiButton {
            id: b.id.clone(),
            words: None,
            chosen: b.chosen,
            disabled: b.disabled,
            dimmed: None,
        })
        .collect();
    let controls = crate::components::list(world).into_iter();
    Ui {
        buttons: controls.map(UiButton::from).chain(drawn).collect(),
        unnamed,
    }
}

impl From<crate::components::Listed> for UiButton {
    fn from(control: crate::components::Listed) -> UiButton {
        UiButton {
            id: control.id,
            words: Some(control.words).filter(|words| !words.is_empty()),
            chosen: control.chosen,
            disabled: control.disabled,
            dimmed: control.dimmed,
        }
    }
}

/// A question that's up, which keeps everything else from being used until
/// it's answered.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) struct MessageBox {
    /// What it asks, if it's more than its buttons.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) text: Option<String>,
    /// What can be used in it: its answers, and any box to type in, say.
    pub(crate) buttons: Vec<UiButton>,
    /// The ids of those that answer it.
    #[serde(skip)]
    answers: Vec<String>,
}

impl MessageBox {
    /// The one that's up, or of more than one, the one that can be answered.
    pub(crate) fn of(world: &mut World) -> Option<MessageBox> {
        use crate::confirm::{Answer, Asking, Question};
        let cover = crate::components::topmost_cover(world).map(|(cover, _)| cover);
        let mut questions = world.query_filtered::<(Entity, Option<&Asking>), With<Question>>();
        let (root, asking) =
            (questions.iter(world)).max_by_key(|&(root, _)| Some(root) == cover)?;
        let text = asking.map(|a| a.words.clone()).filter(|t| !t.is_empty());
        let mut controls = crate::components::list(world);
        controls.retain(|c| {
            let of = world.get::<crate::components::ControlOf>(c.entity);
            of.is_some_and(|of| of.0 == root)
        });
        let answers = (controls.iter())
            .filter(|c| world.get::<Answer>(c.entity).is_some())
            .map(|c| c.id.clone())
            .collect();
        Some(MessageBox {
            text,
            answers,
            buttons: controls.into_iter().map(UiButton::from).collect(),
        })
    }

    /// The refusal of what it keeps from being done.
    fn covers(self) -> Refused {
        Refused::Covered {
            panel: Some("a message box".to_string()),
            buttons: self.answers,
        }
    }
}

/// Why there's no button `id` to press: a question that's up, or else that
/// it isn't on screen.
pub(super) fn missing(world: &mut World, id: String) -> Refused {
    match MessageBox::of(world) {
        Some(up) => up.covers(),
        None => Refused::Missing { button: id },
    }
}

/// Puts the cursor on what a click is to land on, naming it rather than
/// finding it where it's drawn, so the click reaches it wherever it is,
/// and gives the click once the interface has taken in what it's over.
pub(super) fn aim(world: &mut World, click: Click) -> Result<(), Refused> {
    let (at, named) = match &click.lands {
        &Lands::On(id) => {
            let sim = world
                .get_resource::<crate::Sim>()
                .ok_or(Refused::NotInMatch)?;
            // Said the same whether or not it still stands.
            if let Some(at) = super::look::remembered(world, id) {
                let b = super::look::remembered_target(world, id)
                    .ok_or(Refused::OutOfSight { thing: id })?;
                (at, crate::Focus::Building(b))
            } else {
                let at = super::play::thing_at(&sim.0, id)?;
                let named = match super::play::piece(&sim.0, id) {
                    Some(sim::Piece::Organization(r)) => crate::Focus::Organization(r),
                    Some(sim::Piece::Building(b)) => crate::Focus::Building(b),
                    None => return Err(format!("nothing on the map is {id}").into()),
                };
                (at, named)
            }
        }
        Lands::Ground(at) => {
            let loaded = world
                .get_resource::<crate::Loaded>()
                .ok_or(Refused::NotInMatch)?;
            let at = super::camera::on_map(&loaded.map.ground, *at)?;
            (at, crate::Focus::Nothing)
        }
        &Lands::Beside(id) => {
            let (Some(sim), Some(loaded)) = (
                world.get_resource::<crate::Sim>(),
                world.get_resource::<crate::Loaded>(),
            ) else {
                return Err(Refused::NotInMatch);
            };
            let at = match super::look::remembered(world, id) {
                Some(at) => at,
                None => super::play::thing_at(&sim.0, id)?,
            };
            let size = loaded.map.ground.size();
            let fog = world.get_resource::<crate::fog::Fog>();
            let at = beside(&sim.0, fog, size, at).ok_or(format!("no clear ground beside {id}"))?;
            (at, crate::Focus::Nothing)
        }
        Lands::Minimap { at, to } => {
            let loaded = world
                .get_resource::<crate::Loaded>()
                .ok_or(Refused::NotInMatch)?;
            for at in std::iter::once(at).chain(to) {
                super::camera::on_map(&loaded.map.ground, *at)?;
            }
            let minimap =
                (world.get_resource::<crate::minimap::Minimap>()).ok_or("there's no minimap")?;
            let across = minimap.across(*at);
            world.resource_mut::<crate::pointing::Placed>().0 = None;
            world.resource_mut::<crate::pointing::Named>().0 = None;
            world.resource_mut::<super::input::OnMinimap>().0 = Some(across);
            let mut driver = world.resource_mut::<Driver>();
            driver.click = Some(click);
            driver.settling = SETTLE_FRAMES;
            return Ok(());
        }
    };
    world.resource_mut::<super::input::OnMinimap>().0 = None;
    world.resource_mut::<crate::pointing::Placed>().0 = Some(at);
    world.resource_mut::<crate::pointing::Named>().0 = Some(named);
    let mut driver = world.resource_mut::<Driver>();
    driver.click = Some(click);
    driver.settling = SETTLE_FRAMES;
    Ok(())
}

/// Presses a button of the interface, by its id, with a mouse button.
pub(super) fn click_ui(
    world: &mut World,
    id: &str,
    button: MouseButton,
    keys: &[KeyCode],
) -> Result<(), Refused> {
    if !keys.is_empty() {
        return Err("a button is clicked with no keys held".into());
    }
    match button {
        MouseButton::Right => super::input::right_click(world, id)?,
        _ => super::input::click(world, id)?,
    }
    world.resource_mut::<Driver>().settling = SETTLE_FRAMES;
    Ok(())
}

/// A click `mouse` gives, and what it's to land on.
pub(super) struct Click {
    pub(super) button: MouseButton,
    pub(super) keys: Vec<KeyCode>,
    pub(super) lands: Lands,
}

/// What a click on the map is to land on.
pub(super) enum Lands {
    /// The thing with an id.
    On(u32),
    /// The ground at x y, whatever stands there.
    Ground([f32; 2]),
    /// The nearest clear ground beside the thing with an id.
    Beside(u32),
    /// The minimap, where it draws x y, dragged across it to `to` if
    /// that's given.
    Minimap { at: [f32; 2], to: Option<[f32; 2]> },
}

impl Click {
    /// Presses it where the cursor is, unless the interface wouldn't take
    /// what it's to land on: a thing out of sight, say, or one something
    /// else keeps the cursor from.
    pub(super) fn press(self, world: &mut World) -> Result<(), Refused> {
        if !input_free(world) {
            return Err(Refused::Scene);
        }
        // A panel takes the click, whatever stands on the map beneath it.
        if let Some(refused) = covered(world) {
            return Err(refused);
        }
        // The match may have ended while the screen settled.
        let (Some(&under), Some(sim)) = (
            world.get_resource::<crate::Focus>(),
            world.get_resource::<crate::Sim>(),
        ) else {
            return Err(Refused::NotInMatch);
        };
        let sim = &sim.0;
        match self.lands {
            // The cursor's on nothing it shows, over one only remembered.
            Lands::On(id)
                if under == crate::Focus::Nothing
                    && super::look::remembered_target(world, id).is_some() => {}
            Lands::On(id) => {
                let wanted = super::play::piece(sim, id);
                if wanted.is_none() || under.piece() != wanted {
                    return Err(missed(world, id, under));
                }
            }
            Lands::Minimap { .. } if !on_minimap(world) => {
                return Err("the minimap isn't on screen to click".into());
            }
            _ => {}
        }
        let dragged = match &self.lands {
            Lands::Minimap { to: Some(to), .. } => {
                (world.get_resource::<crate::minimap::Minimap>()).map(|m| m.across(*to))
            }
            _ => None,
        };
        super::input::hold(world, &self.keys);
        super::input::mouse(world, self.button, bevy::input::ButtonState::Pressed);
        let mut driver = world.resource_mut::<Driver>();
        driver.dragged = dragged;
        driver.held.extend(self.keys);
        driver.held_mouse = Some(self.button);
        driver.clicked = true;
        driver.settling = SETTLE_FRAMES;
        Ok(())
    }
}

/// Why a click meant for the thing with id `thing` found the cursor on
/// `under` instead.
fn missed(world: &World, thing: u32, under: crate::Focus) -> Refused {
    let sim = &world.resource::<crate::Sim>().0;
    let player = world.get_resource::<crate::Local>().and_then(|l| l.0);
    let (clear, none) = Default::default();
    let fog = world.get_resource::<crate::fog::Fog>().unwrap_or(&clear);
    let scenery = (world.get_resource::<crate::banners::Scenery>()).unwrap_or(&none);
    let pickable = |focus| crate::pointing::pickable(sim, fog, scenery, player, focus);
    let wanted = super::play::piece(sim, thing).map(|piece| match piece {
        sim::Piece::Organization(r) => crate::Focus::Organization(r),
        sim::Piece::Building(b) => crate::Focus::Building(b),
    });
    if !wanted.is_some_and(pickable) {
        return Refused::OutOfSight { thing };
    }
    let by = match under {
        _ if !pickable(under) => None,
        crate::Focus::Nothing => None,
        crate::Focus::Organization(r) => Some(sim.organizations[r].id),
        crate::Focus::Building(b) => Some(sim.buildings[b].id),
        crate::Focus::Flare(id) => Some(id),
    };
    Refused::InTheWay { thing, by }
}

/// The refusal of a click on the map that a panel would take, if one would:
/// a question that's up, the display panel that is, or else one under the
/// cursor.
fn covered(world: &mut World) -> Option<Refused> {
    use bevy::ecs::system::RunSystemOnce;
    if let Some(up) = MessageBox::of(world) {
        return Some(up.covers());
    }
    let by = |panel| Refused::Covered {
        panel,
        buttons: Vec::new(),
    };
    let up = (world.get_resource::<crate::displays::Displays>()).and_then(|d| d.over_match());
    if let Some(panel) = up {
        return Some(by(Some(panel.called().to_string())));
    }
    let under = world.run_system_once(|panels: crate::ui::Panels| panels.under_cursor());
    under.unwrap_or(false).then(|| by(None))
}

/// Whether the map hears clicks, as it doesn't during a scripted scene.
fn input_free(world: &mut World) -> bool {
    use bevy::ecs::system::RunSystemOnce;
    (world.run_system_once(crate::curtains::input_free)).unwrap_or(true)
}

/// Whether the cursor is on the map the minimap draws, and not on what
/// covers it.
fn on_minimap(world: &mut World) -> bool {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::ui::RelativeCursorPosition;
    let spot = world.run_system_once(
        |minimap: Option<Res<crate::minimap::Minimap>>,
         views: Query<&RelativeCursorPosition, With<crate::minimap::MinimapView>>| {
            minimap.map(|m| m.spot(&views))
        },
    );
    matches!(spot, Ok(Some(crate::minimap::Spot::At(_))))
}

/// The nearest point on a map `size` across to `at`, out from it in
/// rings, that's clear by a little of the buildings and units the player
/// sees, as they would pick ground beside something to put a thing down
/// on.
fn beside(
    sim: &sim::World,
    fog: Option<&crate::fog::Fog>,
    size: f32,
    at: [f32; 2],
) -> Option<[f32; 2]> {
    const GAP: f32 = 2.0;
    let clear = |p: [f32; 2]| {
        let building = sim.buildings.iter().enumerate().any(|(i, b)| {
            let there = match fog.map(|f| f.building(i)) {
                None | Some(crate::fog::Look::Shown) => !b.gone(),
                // It may have gone, which the player can't tell.
                Some(crate::fog::Look::Remembered) => true,
                Some(crate::fog::Look::Hidden) => false,
            };
            there
                && match &b.obstacle {
                    Some(o) => o.distance(p) < GAP,
                    None => (b.position[0] - p[0]).hypot(b.position[1] - p[1]) < GAP,
                }
        });
        let unit = (sim.units.iter().enumerate())
            .filter(|&(i, u)| u.alive() && fog.is_none_or(|f| f.shows_unit(i)))
            .any(|(_, u)| (u.position[0] - p[0]).hypot(u.position[1] - p[1]) < GAP);
        !building && !unit
    };
    let rings = (1..=16).map(|r| r as f32 * 3.0);
    rings
        .flat_map(|r| {
            (0..8).map(move |a| {
                let a = a as f32 * std::f32::consts::FRAC_PI_4;
                [at[0] + r * a.cos(), at[1] + r * a.sin()]
            })
        })
        .filter(|&[x, y]| (0.0..=size).contains(&x) && (0.0..=size).contains(&y))
        .find(|&p| clear(p))
}

/// Presses a key as a hotkey file writes it, letting go of it a frame
/// later.
pub(super) fn key(world: &mut World, chord: &str) -> Result<(), Refused> {
    let held = super::input::press(world, chord)?;
    let mut driver = world.resource_mut::<Driver>();
    driver.held = held;
    driver.settling = SETTLE_FRAMES;
    Ok(())
}

/// Hurries on the scripted scene playing, as Escape does, holding the
/// next request until it's ended.
pub(super) fn skip_cutscene(world: &mut World) -> Result<(), String> {
    if !cutscene(world) {
        return Err("no scripted scene is playing".into());
    }
    let orders = playing(world)?;
    if !orders.skipping() {
        barred(&orders, &Action::Skip(true))?;
        let scene = world.get_resource::<crate::campaigns::Playing>();
        if scene.is_some_and(|p| p.scene) {
            _ = world.run_system_cached(crate::leaving::leave_match);
        } else {
            playing(world)?.act(Action::Skip(true));
        }
    }
    let now = world.resource::<Time<Real>>().elapsed_secs_f64();
    world.resource_mut::<Driver>().scene_since = Some(now);
    Ok(())
}

/// Whether the match is playing a scripted scene.
pub(super) fn cutscene(world: &World) -> bool {
    world
        .get_resource::<crate::Sim>()
        .is_some_and(|s| s.0.triggers.cutscene)
}

/// The match's orders, which only a match under way carries out.
fn playing(world: &mut World) -> Result<Mut<'_, Orders>, String> {
    let screen = world.get_resource::<State<Screen>>();
    if screen.is_none_or(|s| *s.get() != Screen::Match) {
        return Err("only during a match".into());
    }
    world.get_resource_mut::<Orders>().ok_or("no match".into())
}

/// Pauses the match, or plays it on. During a scripted scene, a pause
/// waits for it to end.
pub(super) fn game_pause(world: &mut World, pause: bool) -> Result<(), String> {
    let due = pause && cutscene(world);
    let mut orders = playing(world)?;
    barred(&orders, &Action::Pause(pause))?;
    if !due {
        orders.act(Action::Pause(pause));
    }
    world.resource_mut::<Driver>().pause_due = due;
    if pause && let Some(mut display) = world.get_resource_mut::<crate::displays::Displays>() {
        display.keep_paused();
    }
    Ok(())
}

/// Has the match play as near `speed` times as fast as the speed keys
/// step to, answering with the speed.
pub(super) fn game_speed(world: &mut World, speed: f32) -> Result<f32, String> {
    if !(speed.is_finite() && speed > 0.0) {
        return Err(format!("can't play {speed} times as fast"));
    }
    playing(world)?;
    let speeds = world.resource::<crate::Loaded>().game.game_speeds();
    let to = crate::clock::stepped(speed.log2(), 0.0, &speeds).exp2();
    let mut orders = playing(world)?;
    barred(&orders, &Action::Speed(to))?;
    orders.act(Action::Speed(to));
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_on_a_thing_out_of_sight_is_refused_apart_from_one_something_is_in_the_way_of() {
        use crate::fog::{Fog, Look};
        let mut world = World::new();
        // The HQ, 51, is building 0.
        world.insert_resource(crate::Sim(crate::orders::testing::with_hq(1)));
        world.insert_resource(crate::Local(Some(1)));
        // What the cursor names, out of sight, leaves it over nothing.
        world.insert_resource(crate::Focus::Nothing);
        world.insert_resource(Fog::of(sim::Seen::Explored, Look::Remembered));
        world.init_resource::<Driver>();
        let click = |on| Click {
            button: MouseButton::Left,
            keys: Vec::new(),
            lands: Lands::On(on),
        };
        assert_eq!(
            click(51).press(&mut world).map_err(|e| e.to_string()),
            Err("51 can't be clicked: it's out of sight".into())
        );
        // One in sight is kept from the cursor by something else, which is
        // named only if the player can see it.
        let in_the_way = |by| Err(Refused::InTheWay { thing: 1, by });
        assert_eq!(click(1).press(&mut world), in_the_way(None));
        world.insert_resource(crate::Focus::Building(0));
        assert_eq!(click(1).press(&mut world), in_the_way(None));
        world.insert_resource(Fog::default());
        assert_eq!(click(1).press(&mut world), in_the_way(Some(51)));
        world.remove_resource::<crate::Sim>();
        assert_eq!(click(1).press(&mut world), Err(Refused::NotInMatch));
    }

    #[test]
    fn a_click_on_a_remembered_building_says_nothing_of_whether_it_still_stands() {
        use crate::fog::{Fog, Look};
        for state in [
            sim::State::Standing,
            sim::State::Destroyed(0.0),
            sim::State::Sold(0.0),
        ] {
            let mut world = World::new();
            // Player 1's HQ, 51, as player 3 remembers it.
            let mut sim = crate::orders::testing::with_hq(1);
            sim.buildings[0].fighter.targetable = true;
            sim.buildings[0].state = state;
            let at = sim.buildings[0].position;
            let fog = Fog::of(sim::Seen::Explored, Look::Remembered);
            world.insert_resource(crate::Sim(sim));
            world.insert_resource(crate::Local(Some(3)));
            world.insert_resource(fog);
            world.init_resource::<Driver>();
            let click = Click {
                button: MouseButton::Left,
                keys: Vec::new(),
                lands: Lands::On(51),
            };
            assert_eq!(
                aim(&mut world, click),
                Err(Refused::OutOfSight { thing: 51 })
            );
            assert_eq!(super::super::look::remembered(&world, 51), Some(at));
            // A team command is given on it all the same.
            world.insert_resource(crate::actions::Page::Flaring(
                0,
                crate::actions::Target::All,
            ));
            world.init_resource::<crate::pointing::Placed>();
            world.init_resource::<crate::pointing::Named>();
            world.init_resource::<super::super::input::OnMinimap>();
            let click = Click {
                button: MouseButton::Left,
                keys: Vec::new(),
                lands: Lands::On(51),
            };
            assert_eq!(aim(&mut world, click), Ok(()));
            let named = world.resource::<crate::pointing::Named>().0;
            assert_eq!(named, Some(crate::Focus::Building(0)));
        }
    }

    #[test]
    fn beside_keeps_clear_of_a_remembered_building_that_has_gone() {
        use crate::fog::{Fog, Look};
        let fog = Fog::of(sim::Seen::Explored, Look::Remembered);
        let found = |state| {
            let mut sim = crate::orders::testing::with_hq(1);
            sim.buildings[0].state = state;
            let [x, y] = sim.buildings[0].position;
            // The first ring out from here reaches the building.
            beside(&sim, Some(&fog), 100.0, [x - 3.0, y])
        };
        let standing = found(sim::State::Standing);
        assert!(standing.is_some());
        assert_eq!(found(sim::State::Destroyed(0.0)), standing);
    }

    #[test]
    fn a_click_during_a_scripted_scene_is_refused_as_that() {
        let mut world = World::new();
        let mut sim = crate::orders::testing::fresh();
        sim.triggers.cutscene = true;
        world.insert_resource(crate::Sim(sim));
        world.insert_resource(crate::Local(Some(1)));
        world.insert_resource(crate::Focus::Nothing);
        world.init_resource::<Time<Fixed>>();
        world.init_resource::<Driver>();
        for lands in [Lands::On(1), Lands::Ground([10.0, 20.0])] {
            let click = Click {
                button: MouseButton::Left,
                keys: Vec::new(),
                lands,
            };
            assert_eq!(click.press(&mut world), Err(Refused::Scene));
        }
    }

    #[test]
    fn a_click_on_the_ground_lands_whatever_stands_there() {
        let mut world = World::new();
        world.insert_resource(crate::Sim(crate::orders::testing::fresh()));
        world.insert_resource(crate::Local(Some(1)));
        world.insert_resource(crate::Focus::Nothing);
        world.init_resource::<Driver>();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<ButtonInput<KeyCode>>();
        let click = Click {
            button: MouseButton::Left,
            keys: Vec::new(),
            lands: Lands::Ground([10.0, 20.0]),
        };
        assert_eq!(click.press(&mut world), Ok(()));
    }

    #[test]
    fn beside_is_the_nearest_ground_on_the_map_nothing_stands_on() {
        let sim = crate::orders::testing::fresh();
        // A soldier stands at 10 10, so the first try east is too near it.
        let [x, y] = beside(&sim, None, 100.0, [8.0, 10.0]).unwrap();
        let away = 3.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!((x - (8.0 + away)).abs() < 1e-4 && (y - (10.0 + away)).abs() < 1e-4);
        // Nor off the map's edge.
        assert_eq!(beside(&sim, None, 100.0, [99.0, 50.0]), Some([99.0, 53.0]));
    }

    #[test]
    fn a_click_a_panel_would_take_is_refused() {
        let mut world = World::new();
        world.insert_resource(crate::Sim(crate::orders::testing::fresh()));
        world.insert_resource(crate::Local(Some(1)));
        world.insert_resource(crate::Focus::Nothing);
        world.init_resource::<Driver>();
        world.spawn((
            crate::ui::Blocks,
            bevy::ui::RelativeCursorPosition {
                cursor_over: true,
                normalized: Some(Vec2::ZERO),
            },
            InheritedVisibility::VISIBLE,
            bevy::ui::ComputedStackIndex(1),
        ));
        for lands in [Lands::Ground([10.0, 20.0]), Lands::On(1)] {
            let click = Click {
                button: MouseButton::Left,
                keys: Vec::new(),
                lands,
            };
            assert_eq!(
                click.press(&mut world),
                Err(Refused::Covered {
                    panel: None,
                    buttons: Vec::new()
                })
            );
        }
        // As does a question, wherever its box is, saying how to answer it.
        let words = crate::confirm::Words::default();
        let nothing = crate::confirm::nothing;
        let mut commands = world.commands();
        let asked = crate::confirm::confirm(&mut commands, &words, Screen::Match, "Sure?", nothing);
        // Which isn't by what's typed in it.
        crate::confirm::text_box(&mut commands, asked, "confirm.name", "", 10);
        let asked = asked.root();
        world.flush();
        let click = Click {
            button: MouseButton::Left,
            keys: Vec::new(),
            lands: Lands::Ground([10.0, 20.0]),
        };
        let refused = click.press(&mut world).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "a message box is open; press one of confirm.ok, confirm.cancel first"
        );
        assert_eq!(
            serde_json::to_value(&refused).unwrap(),
            serde_json::json!({"error": "covered", "panel": "a message box",
                               "buttons": ["confirm.ok", "confirm.cancel"]})
        );
        world.despawn(asked);
        // A display panel that's up keeps every click off the map.
        let log = crate::displays::Displays::showing(crate::displays::Panel::MessageLog);
        world.insert_resource(log);
        let click = Click {
            button: MouseButton::Left,
            keys: Vec::new(),
            lands: Lands::Ground([10.0, 20.0]),
        };
        let refused = click.press(&mut world).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "panel.messages is open over the map; close it first"
        );
    }
}
