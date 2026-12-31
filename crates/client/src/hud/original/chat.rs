//! The chat bar as the original draws it, from its layout's
//! `GameChatPanel`: the bar's picture, the filter dropdown showing who
//! it's for and the list it opens, the edit box and Send. What it shows
//! and does is the [`Chat`] both interfaces share; this only draws it.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::Button;
use data::widgets::{Rect, Widget};

use super::laid::{self, Kit, Laid};
use super::widgets::Opened;
use super::{Drawing, widgets, windows};
use crate::Loaded;
use crate::chat::{Chat, InList, Offered, Part};
use crate::drawn;

const WIDGET: &str = "GameChatPanel";
const FILTER: &str = "FilterDropdown";
const EDIT_BOX: &str = "ChatEditbox";
const EDIT_LABEL: &str = "Label";
const SEND: &str = "SendChatButton";

/// The bar, shown while the chat's open.
#[derive(Component)]
pub(super) struct Bar;

/// Where the bar names who it's for.
#[derive(Component)]
pub(super) struct Shown;

/// Where the bar shows what's typed.
#[derive(Component)]
pub(super) struct Typed;

/// How the filter's list is drawn, read from the layout, and what it was
/// last drawn offering.
#[derive(Resource)]
pub(super) struct FilterList {
    bar: Entity,
    /// The dropdown, on the screen, which the list opens below.
    at: Rect,
    dropdown: Widget,
    drawn: Option<Entity>,
}

/// The dropdown's control.
#[derive(Component)]
pub(super) struct Opener;

pub(super) fn spawn(mut commands: Commands, loaded: Res<Loaded>, mut drawing: Drawing) {
    let layout = loaded.game.game_widgets();
    let Some(widget) = layout.iter().find(|w| w.name == WIDGET) else {
        return;
    };
    drawing.draw(|kit| {
        let bar = (windows::window(&mut commands, widget, Display::None, kit))
            .insert((Bar, GlobalZIndex(crate::ui::layer::CHAT)))
            .id();
        let at = widget.bounds(Rect::SCREEN);
        for child in &widget.children {
            if child.name == FILTER {
                filter(&mut commands, bar, child, at, kit);
            } else if child.name == EDIT_BOX {
                let label = child.child(EDIT_LABEL);
                if let Some([line, _]) =
                    label.and_then(|l| widgets::line(&mut commands, bar, l, child.bounds(at), kit))
                {
                    commands.entity(line).insert(Typed);
                }
                let mut edit = commands.spawn((
                    Laid::over(child.bounds(at), Vec2::ZERO),
                    Node::default(),
                    Button,
                    Hovered::default(),
                    crate::ui::Blocks,
                    ChildOf(bar),
                ));
                drawn::draws_the(&mut edit, Part::Box);
            } else if child.name == SEND {
                let mut send = laid::button(&mut commands, bar, (child, at), "", false, kit);
                drawn::draws_the(&mut send, Part::Send);
            }
            // Its buddy list button is left out: the list was the online
            // service's, which this project doesn't offer.
        }
    });
}

/// The filter dropdown: who the bar's for, and the list of who it can be
/// for.
fn filter(commands: &mut Commands, bar: Entity, dropdown: &Widget, within: Rect, kit: &mut Kit) {
    let at = dropdown.bounds(within);
    let (opener, shown) = widgets::dropdown(commands, bar, (dropdown, at), kit);
    if let Some([line, _]) = shown {
        commands.entity(line).insert(Shown);
    }
    let mut opener = commands.entity(opener);
    opener.insert((InList, Opener));
    drawn::draws_the(&mut opener, Part::Filter);
    commands.insert_resource(FilterList {
        bar,
        at,
        dropdown: dropdown.clone(),
        drawn: None,
    });
}

/// Draws the filter's list while it's open, afresh as what it offers
/// changes, and takes it down as it closes.
pub(super) fn list(
    mut commands: Commands,
    offered: Res<Offered>,
    list: Option<ResMut<FilterList>>,
    mut drawing: Drawing,
) {
    let Some(mut list) = list else {
        return;
    };
    if !offered.is_changed() && !list.is_added() {
        return;
    }
    if let Some(drawn) = list.drawn.take() {
        commands.entity(drawn).try_despawn();
    }
    let Some(offered) = &offered.list else {
        return;
    };
    let choices: Vec<_> = (offered.iter())
        .map(|offer| (offer.control, offer.name.as_str().into()))
        .collect();
    let FilterList {
        bar, at, dropdown, ..
    } = &*list;
    let frame = drawing.draw(|kit| {
        let dropdown = (dropdown, *at);
        widgets::list(&mut commands, *bar, dropdown, (&choices, 0), InList, kit)
    });
    list.drawn = frame.flatten();
}

/// Takes down what [`filter`] read.
pub(super) fn leave(mut commands: Commands) {
    commands.remove_resource::<FilterList>();
}

/// Shows the bar while the chat's open, naming who it's for and what's
/// typed, lit while highlighted.
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    chat: Res<Chat>,
    offered: Res<Offered>,
    mut bars: Query<(&mut Node, Ref<Bar>)>,
    shown: Query<&Children, With<Shown>>,
    typed: Query<&Children, With<Typed>>,
    mut texts: Query<&mut Text>,
    mut backs: Query<&mut TextBackgroundColor>,
    mut openers: Query<&mut Opened, With<Opener>>,
) {
    let added = bars.iter().any(|(_, bar)| bar.is_added());
    if !chat.is_changed() && !offered.is_changed() && !added {
        return;
    }
    for mut open in &mut openers {
        open.set_if_neq(Opened(chat.is_listing()));
    }
    for (mut node, _) in &mut bars {
        let display = crate::ui::display(chat.is_open());
        if node.display != display {
            node.display = display;
        }
    }
    let mut fill = |holders: Vec<&Children>, words: String| {
        for &text in holders.into_iter().flatten() {
            if let Ok(mut text) = texts.get_mut(text)
                && text.0 != words
            {
                text.0 = words.clone();
            }
        }
    };
    fill(shown.iter().collect(), offered.shown.clone());
    fill(typed.iter().collect(), chat.typed());
    let lit = match chat.is_lit() {
        true => crate::fields::ORIGINAL_LIT,
        false => Color::NONE,
    };
    for &text in typed.iter().flatten() {
        if let Ok(mut back) = backs.get_mut(text) {
            back.set_if_neq(TextBackgroundColor(lit));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_shows_while_open_naming_who_its_for_and_whats_typed() {
        let mut app = App::new();
        app.insert_resource(Chat::default())
            .insert_resource(Offered {
                shown: "All".into(),
                list: None,
            })
            .add_systems(Update, show);
        let world = app.world_mut();
        let bar = world.spawn((Bar, Node::default())).id();
        let shown = world.spawn(Shown).id();
        let shown_text = world.spawn((Text::default(), ChildOf(shown))).id();
        let typed = world.spawn(Typed).id();
        let typed_text = world.spawn((Text::default(), ChildOf(typed))).id();
        app.update();
        let display = |app: &App| app.world().get::<Node>(bar).unwrap().display;
        assert_eq!(display(&app), Display::None);
        app.insert_resource(Chat::opened());
        app.update();
        assert_eq!(display(&app), Display::Flex);
        let text = |app: &App, e| app.world().get::<Text>(e).unwrap().0.clone();
        assert_eq!(text(&app, shown_text), "All");
        assert_eq!(text(&app, typed_text), "_");
    }
}
