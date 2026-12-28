//! The favourites bar in our interface, in the object display's place.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui_widgets::Button;

use super::actions::{GAP, PAD};
use super::object_display::SIZE;
use crate::actions::Shown;
use crate::company_editor;
use crate::favourites::{self, Bar, Favourite, FavouriteButton, Looks, Picture};
use crate::intent::{Asks, LeftOnly};
use crate::ui::{self, Blocks, Edge, Shade, Surface};

/// A button's border, and the size of the small pictures on it.
const BORDER: f32 = 2.0;
const ROLE: Vec2 = Vec2::new(17.0, 15.0);

/// Spawns the bar at the middle of the window's lower edge, where the data
/// has favourites.
pub fn spawn(mut commands: Commands, looks: Option<Res<Looks>>) {
    let Some(looks) = looks.filter(|l| l.slots() > 0) else {
        return;
    };
    let tracks = |n: usize| RepeatedGridTrack::flex(n as u16, 1.0);
    let bar = (
        Bar,
        Blocks,
        RelativeCursorPosition::default(),
        ui::shelf(
            Surface::Hud,
            Node {
                display: Display::Grid,
                width: px(SIZE.x),
                height: px(SIZE.y),
                grid_template_columns: tracks(looks.columns()),
                grid_template_rows: tracks(looks.rows),
                column_gap: px(GAP),
                row_gap: px(GAP),
                padding: UiRect::all(px(PAD)),
                ..default()
            },
        ),
    );
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                left: px(0),
                right: px(0),
                bottom: px(0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Pickable::IGNORE,
            GlobalZIndex(ui::layer::HUD),
            DespawnOnExit(super::DRAWN),
        ))
        .with_children(|root| {
            root.spawn(bar).with_children(|bar| {
                for slot in 0..looks.slots() {
                    button(bar, &looks, slot);
                }
            });
        });
}

/// The button for the favourite in `slot`: its icon over the small ones.
fn button(bar: &mut ChildSpawnerCommands, looks: &Looks, slot: usize) {
    let ([_, _], [columns, _]) = looks.corner(0);
    bar.spawn((
        FavouriteButton(slot),
        Asks::new(favourites::asks(slot)),
        LeftOnly,
        Button,
        Hovered::default(),
        Node {
            flex_direction: FlexDirection::Column,
            justify_content: JustifyContent::SpaceBetween,
            border: UiRect::all(px(BORDER)),
            min_width: px(0),
            min_height: px(0),
            ..default()
        },
        Surface::Slot,
        Edge::Clear,
    ))
    .with_children(|button| {
        button.spawn((
            Picture { slot, role: None },
            Shade::Full,
            Node {
                width: percent(100),
                aspect_ratio: Some(1.0),
                ..default()
            },
        ));
        button
            .spawn((
                Node {
                    display: Display::Grid,
                    grid_template_columns: RepeatedGridTrack::flex(columns as u16, 1.0),
                    justify_items: JustifyItems::Center,
                    row_gap: px(BORDER),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .with_children(|roles| {
                for n in 0..looks.roles() {
                    roles.spawn((
                        Picture {
                            slot,
                            role: Some(n),
                        },
                        Shade::Full,
                        Node {
                            width: px(ROLE.x),
                            height: px(ROLE.y),
                            ..default()
                        },
                    ));
                }
            });
    });
}

/// Lights the button under the cursor, where pressing it does something,
/// and flashes them all while the company editor waits for one.
pub(crate) fn light(
    shown: Res<Shown>,
    editor: Res<company_editor::Editor>,
    looks: Option<Res<company_editor::Looks>>,
    time: Res<Time<Real>>,
    mut buttons: Query<(&FavouriteButton, &Hovered, &mut Edge)>,
) {
    let flash = company_editor::bar_lit(&editor, looks.as_deref(), time.elapsed_secs());
    for (button, hovered, mut edge) in &mut buttons {
        let offered = shown.favourite(button.0).is_some_and(Favourite::offered);
        let works = offered || editor.0.is_some();
        edge.set_if_neq(Edge::lit(flash, hovered.get() && works, Edge::Clear));
    }
}
