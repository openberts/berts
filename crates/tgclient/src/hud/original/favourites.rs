//! The favourites bar, drawn from the original's layouts in the object
//! display's place ([recruiting#favourite-slots]).
//!
//! [recruiting#favourite-slots]: ../../../../../docs/spec/recruiting.toml

use bevy::ecs::hierarchy::ChildSpawnerCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;
use bevy::ui_widgets::Button;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::{Drawer, Step, holding, moved, object, on_screen, placed_in, reach};
use crate::actions::Shown;
use crate::company_editor;
use crate::favourites::{self, Bar, FavouriteButton, Looks, Picture};
use crate::intent::{Asks, LeftOnly};
use crate::ui::Blocks;

/// The bar, ready to spawn: its place on the layouts' screen, and its
/// buttons', each drawn alike.
pub(super) struct Built {
    at: Rect,
    buttons: Vec<Rect>,
    /// Its highlight's picture, for slicing into nine, and its border.
    highlight: Option<(Handle<Image>, f32)>,
    /// A button's frame, each picture with where it goes from the button's
    /// corner and when it's drawn.
    frame: Vec<(Rect, ViewElement, Handle<Image>)>,
    icon: Rect,
    roles: Vec<Rect>,
    /// How far what's on a button moves while it's held down, as shares of
    /// its size.
    pressed: Vec2,
}

impl Built {
    /// Reads the `widget` that `within` leads to, as `looks` has it.
    pub(super) fn new(
        widget: &Widget,
        within: &[Step],
        looks: &Looks,
        drawer: &mut Drawer,
    ) -> Option<Built> {
        let at = reach(&drawer.own(widget, within)?);
        let button = widget.find("FavoriteButton")?;
        let size = button.bounds(Rect::SCREEN);
        let size = Vec2::new(size.width(), size.height());
        let own = Rect {
            left: 0.0,
            top: 0.0,
            right: size.x,
            bottom: size.y,
        };
        let panel = button.child("DecalPanel")?;
        let face = panel.bounds(own);
        let frame = (panel.view.iter())
            .flat_map(|v| &v.children)
            .filter_map(|e| {
                let image = drawer.pictures.get(e.texture.as_deref()?)?;
                Some((e.bounds.place(face), e.clone(), image))
            })
            .collect();
        let icon = panel.child("FavoriteDecal")?.bounds(face);
        let panel = button.child("RolePanel")?;
        let (corners, role) = (panel.bounds(own), panel.child("RoleDecal")?.bounds(own));
        let roles = (0..looks.roles()).map(|n| {
            let ([column, row], [columns, rows]) = looks.corner(n);
            let apart = |n: usize, of: usize, room: f32| match of {
                0 | 1 => 0.0,
                _ => room * n as f32 / (of - 1) as f32,
            };
            let left = corners.left + apart(column, columns, corners.width() - role.width());
            let top = corners.top + apart(row, rows, corners.height() - role.height());
            Rect {
                left,
                top,
                right: left + role.width(),
                bottom: top + role.height(),
            }
        });
        // Each in the middle of its cell.
        let columns = looks.columns().max(1);
        let cell = Vec2::new(
            at.width() / columns as f32,
            at.height() / looks.rows.max(1) as f32,
        );
        let gap = (cell - size) / 2.0;
        let buttons = (0..looks.slots()).map(|slot| {
            let left = at.left + (slot % columns) as f32 * cell.x + gap.x;
            let top = at.top + (slot / columns) as f32 * cell.y + gap.y;
            moved(own, left, top)
        });
        let highlight = (widget.view.iter().flat_map(|v| &v.children))
            .filter(|e| e.when.iter().any(|w| w == "TARGETED"))
            .find_map(|e| super::tips::framed(&mut drawer.pictures, e.tiles.as_ref()?));
        let by = |key: &str| button.fields.number::<f32>(key).unwrap_or(0.0);
        Some(Built {
            at,
            buttons: buttons.collect(),
            highlight,
            frame,
            icon,
            roles: roles.collect(),
            pressed: Vec2::new(by("pressed_client_L"), by("pressed_client_T")) / size,
        })
    }

    pub(super) fn spawn(self, screen: &mut ChildSpawnerCommands) {
        let bar = (
            Bar,
            on_screen(self.at),
            Blocks,
            RelativeCursorPosition::default(),
        );
        screen.spawn(bar).with_children(|bar| {
            if let Some((image, border)) = &self.highlight {
                bar.spawn((
                    Highlight,
                    placed_in(self.at, self.at),
                    super::tips::sliced(image.clone(), *border),
                    Visibility::Hidden,
                    Pickable::IGNORE,
                ));
            }
            for (slot, &at) in self.buttons.iter().enumerate() {
                let own = moved(at, -at.left, -at.top);
                bar.spawn((
                    FavouriteButton(slot),
                    Asks::new(favourites::asks(slot)),
                    LeftOnly,
                    placed_in(at, self.at),
                    Button,
                    Hovered::default(),
                ))
                .with_children(|button| {
                    let held = Held {
                        slot,
                        by: self.pressed,
                    };
                    let face = (held, placed_in(own, own), Pickable::IGNORE);
                    button.spawn(face).with_children(|face| {
                        for (at, element, image) in &self.frame {
                            face.spawn((
                                Frame(slot, element.clone()),
                                placed_in(*at, own),
                                ImageNode::new(image.clone()).with_mode(NodeImageMode::Stretch),
                                Visibility::Hidden,
                                Pickable::IGNORE,
                            ));
                        }
                        let roles = self.roles.iter().enumerate();
                        let pictures = std::iter::once((None, &self.icon))
                            .chain(roles.map(|(n, at)| (Some(n), at)));
                        for (role, &at) in pictures {
                            face.spawn((
                                Picture { slot, role },
                                placed_in(at, own),
                                ImageNode::default().with_mode(NodeImageMode::Stretch),
                            ));
                        }
                    });
                });
            }
        });
    }
}

/// What's on the button in this slot, which moves while it's held down.
#[derive(Component)]
pub(super) struct Held {
    slot: usize,
    by: Vec2,
}

/// A picture of the frame of the button in this slot, with when it's drawn.
#[derive(Component)]
pub(super) struct Frame(usize, ViewElement);

/// The bar's highlight, which flashes while the company editor waits for a
/// slot to keep its design in.
#[derive(Component)]
pub(super) struct Highlight;

pub(super) fn flash(
    editor: Res<company_editor::Editor>,
    looks: Option<Res<company_editor::Looks>>,
    time: Res<Time<Real>>,
    mut highlights: Query<&mut Visibility, With<Highlight>>,
) {
    let lit = company_editor::bar_lit(&editor, looks.as_deref(), time.elapsed_secs());
    for mut highlight in &mut highlights {
        highlight.set_if_neq(crate::ui::visible(lit));
    }
}

/// Draws each button's frame for the state the mouse puts it in, and hides
/// the object display's content while the bar is in its place.
#[allow(clippy::type_complexity)]
pub(super) fn show(
    shown: Res<Shown>,
    buttons: Query<(&FavouriteButton, &Hovered, Has<bevy::ui::Pressed>)>,
    mut frames: Query<(&Frame, &mut Visibility), Without<object::Holder>>,
    mut faces: Query<(&Held, &mut Node)>,
    mut display: Query<&mut Visibility, With<object::Holder>>,
) {
    for mut display in &mut display {
        display.set_if_neq(crate::ui::visible(shown.favourites.is_none()));
    }
    if shown.favourites.is_none() {
        return;
    }
    let states: std::collections::HashMap<usize, (bool, bool)> = (buttons.iter())
        .map(|(button, hovered, pressed)| (button.0, (hovered.get(), pressed)))
        .collect();
    let state = |slot: usize| states.get(&slot).copied().unwrap_or_default();
    for (frame, mut visibility) in &mut frames {
        let (hovered, pressed) = state(frame.0);
        // One that isn't offered still lights up.
        let holding = holding(false, hovered, pressed, false);
        visibility.set_if_neq(crate::ui::visible(frame.1.shown(&holding)));
    }
    for (held, mut node) in &mut faces {
        let by = match state(held.slot) {
            (_, true) => 100.0 * held.by,
            (_, false) => Vec2::ZERO,
        };
        let at = Node {
            left: Val::Percent(by.x),
            top: Val::Percent(by.y),
            ..node.clone()
        };
        node.set_if_neq(at);
    }
}
