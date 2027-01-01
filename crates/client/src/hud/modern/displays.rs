//! Our buttons on the minimap's rim: those that open the display panels,
//! the pause button and the chat button.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, RelativeCursorPosition};
use bevy::ui_widgets::Button;

use super::minimap;
use crate::Loaded;
use crate::button_flashes::{Flashing, Sends};
use crate::displays::{Icon, Panel, icon};
use crate::hud::controls::{HudControl, draws};
use crate::keys::{Bindings, Named};
use crate::ui::Blocks;
use crate::ui::{Chosen, Click, Edge, Hint, Ink, Surface, Theme};

/// A glyph's size on its button.
pub const GLYPH_SIZE: f32 = 22.0;

/// The quarters of the minimap's rim, between the diamond's corners, that
/// hold buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Quadrant {
    TopLeft,
    BottomLeft,
    BottomRight,
    TopRight,
}

impl Quadrant {
    /// Its first spot for a round button, the clockwise one of its pair.
    pub const fn first(self) -> Rim {
        Rim {
            quadrant: self,
            second: false,
        }
    }

    /// Its second spot for a round button, anticlockwise of the first.
    pub const fn second(self) -> Rim {
        Rim {
            quadrant: self,
            second: true,
        }
    }

    /// The angle of its middle, anticlockwise from the disc's right.
    fn middle(self) -> f32 {
        let degrees: f32 = match self {
            Quadrant::TopLeft => 135.0,
            Quadrant::BottomLeft => 225.0,
            Quadrant::BottomRight => 315.0,
            Quadrant::TopRight => 45.0,
        };
        degrees.to_radians()
    }
}

/// Where on the minimap's rim a round button sits: one of the pair of
/// spots either side of a quadrant's middle.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rim {
    quadrant: Quadrant,
    second: bool,
}

/// The angle between the two buttons in a quadrant, a little more than
/// their width at the rim.
const RIM_STEP: f32 = 20.0;

impl Rim {
    /// Its centre from the disc's, y up.
    pub fn centre(self) -> Vec2 {
        let side = if self.second { 0.5 } else { -0.5 };
        let angle = self.quadrant.middle() + side * RIM_STEP.to_radians();
        Vec2::from_angle(angle) * minimap::DISC / 2.0
    }

    /// A round button's node, placed here.
    fn node(self) -> Node {
        let corner = crate::ui_scale::MARGIN + minimap::DISC / 2.0 - minimap::RIM_BUTTON / 2.0;
        let at = corner + self.centre();
        Node {
            position_type: PositionType::Absolute,
            left: px(at.x),
            bottom: px(at.y),
            width: px(minimap::RIM_BUTTON),
            height: px(minimap::RIM_BUTTON),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::MAX,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        }
    }
}

/// The glyph on a [`rim_button`].
#[derive(Component)]
pub struct Glyph;

/// Each button on the rim: what it's for, where it is, its icon and what
/// it sounds.
const BUTTONS: [(HudControl, Rim, &str, Click); 7] = [
    (
        HudControl::Panel(Panel::Objectives),
        Quadrant::BottomLeft.first(),
        "objectives",
        Click::PUSH,
    ),
    (
        HudControl::Panel(Panel::Technologies),
        Quadrant::BottomRight.second(),
        "technologies",
        Click::PUSH,
    ),
    (
        HudControl::Panel(Panel::MessageLog),
        Quadrant::TopLeft.second(),
        "message-log",
        Click::PUSH,
    ),
    (
        HudControl::Panel(Panel::Politics),
        Quadrant::BottomLeft.second(),
        "politics",
        Click::PUSH,
    ),
    (
        HudControl::Panel(Panel::Settlements),
        Quadrant::TopRight.second(),
        "settlements",
        Click::TOGGLE,
    ),
    (
        HudControl::Pause,
        Quadrant::BottomRight.first(),
        "pause",
        Click::TOGGLE,
    ),
    (
        HudControl::Chat,
        Quadrant::TopLeft.first(),
        "chat",
        Click::TOGGLE,
    ),
];

/// Spawns our interface's buttons on the minimap's rim.
pub fn spawn_buttons(mut commands: Commands, loaded: Res<Loaded>, bindings: Res<Bindings>) {
    let strings = loaded.game.strings();
    for (control, rim, glyph, click) in BUTTONS {
        if !control.offered(&loaded.game) {
            continue;
        }
        let (name, help) = control.said(&strings);
        let asks = control.asks();
        let mut button = commands.spawn((
            rim_button(rim, icon(glyph), click),
            Named::new(&bindings, asks.as_str(), name),
            Hint(help),
            Sends(crate::heard::runs(&asks).to_string()),
        ));
        // Its page sounds as it opens and closes instead.
        if matches!(control, HudControl::Panel(panel) if panel.sounds(&loaded.game)) {
            button.remove::<Click>();
        }
        draws(&mut button, control);
    }
}

/// A round button at `rim` drawn with the icon at `glyph`, sounding
/// `click` when pressed.
pub fn rim_button(rim: Rim, glyph: String, click: Click) -> impl Bundle {
    (rim, round_button(rim.node(), glyph, GLYPH_SIZE, click))
}

/// A round button laid out as `node`, drawn with the icon at `glyph`
/// `size` across, sounding `click` when pressed.
pub fn round_button(node: Node, glyph: String, size: f32, click: Click) -> impl Bundle {
    (
        Blocks,
        Button,
        click,
        RelativeCursorPosition::default(),
        node,
        (Surface::Clear, Edge::Border, Chosen(false)),
        GlobalZIndex(crate::ui::layer::HUD_TOP),
        DespawnOnExit(super::DRAWN),
        children![(
            Glyph,
            Icon::new(glyph),
            Node {
                width: px(size),
                height: px(size),
                ..default()
            },
            Pickable::IGNORE,
        )],
    )
}

/// What [`light_buttons`] reads and sets on a [`rim_button`].
type RimLook = (
    &'static Chosen,
    Has<InteractionDisabled>,
    &'static Sends,
    &'static Hovered,
    Has<bevy::ui::Pressed>,
    &'static mut Edge,
    &'static mut Surface,
    &'static Children,
);

/// Lights each button's edge and glyph while what it's for is on, its edge
/// while it's hovered and its face while it's held down, and greys it
/// while it can't be pressed. A trigger's flash fills it.
pub fn light_buttons(
    theme: Res<Theme>,
    mut buttons: Query<RimLook, With<Rim>>,
    mut glyphs: Query<&mut ImageNode, With<Glyph>>,
    flashing: Flashing,
) {
    for (on, disabled, sends, hovered, pressed, mut edge, mut surface, children) in &mut buttons {
        let usable = !disabled;
        surface.set_if_neq(match (flashing.sends(&sends.0), pressed && usable) {
            (true, _) => Surface::Flash,
            (false, true) => Surface::Hovered,
            (false, false) => Surface::Clear,
        });
        edge.set_if_neq(Edge::lit(on.0, hovered.get() && usable, Edge::Border));
        let colour = match (on.0, usable) {
            (true, _) => theme.edge(Edge::Lit),
            (false, true) => theme.ink(Ink::Help),
            (false, false) => theme.ink(Ink::Muted),
        };
        for &child in children {
            if let Ok(mut glyph) = glyphs.get_mut(child)
                && glyph.color != colour
            {
                glyph.color = colour;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::button_flashes::ButtonFlashes;

    /// A button on the rim sending `command`, and its glyph.
    fn button(app: &mut App, command: &str) -> (Entity, Entity) {
        let world = app.world_mut();
        let glyph = world.spawn((Glyph, ImageNode::default())).id();
        let button = (
            Quadrant::TopLeft.first(),
            Sends(command.into()),
            Chosen(false),
            Hovered(false),
            Edge::Border,
            Surface::Clear,
        );
        (world.spawn(button).add_child(glyph).id(), glyph)
    }

    fn app() -> App {
        let mut app = App::new();
        app.init_resource::<Theme>()
            .init_resource::<Time<Real>>()
            .insert_resource(ButtonFlashes::sending("MessageLogToggle"))
            .add_systems(Update, light_buttons);
        app
    }

    #[test]
    fn a_trigger_flashes_the_message_log_button() {
        let mut app = app();
        let (log, _) = button(&mut app, "MessageLogToggle");
        let (objectives, _) = button(&mut app, "ButtonObjectives");
        app.update();
        let fill = |app: &App, e| *app.world().get::<Surface>(e).unwrap();
        assert_eq!(fill(&app, log), Surface::Flash);
        assert_eq!(fill(&app, objectives), Surface::Clear);
    }

    #[test]
    fn a_button_is_lit_while_its_on_and_greyed_while_it_cant_be_pressed() {
        let mut app = app();
        let (chat, glyph) = button(&mut app, "ChatActivate");
        let theme = app.world().resource::<Theme>();
        let (lit, idle, muted) = (
            theme.edge(Edge::Lit),
            theme.ink(Ink::Help),
            theme.ink(Ink::Muted),
        );
        let look = |app: &mut App| {
            app.update();
            let edge = *app.world().get::<Edge>(chat).unwrap();
            (edge, app.world().get::<ImageNode>(glyph).unwrap().color)
        };
        assert_eq!(look(&mut app), (Edge::Border, idle));
        app.world_mut().entity_mut(chat).insert(Chosen(true));
        assert_eq!(look(&mut app), (Edge::Lit, lit));
        let off = (Chosen(false), InteractionDisabled);
        app.world_mut().entity_mut(chat).insert(off);
        assert_eq!(look(&mut app), (Edge::Border, muted));
    }
}
