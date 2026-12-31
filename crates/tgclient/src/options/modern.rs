//! The options as our own interface draws them: the tab's settings in
//! columns under their groups' titles, and the tabs down the right as the
//! menus have their buttons.

use bevy::ecs::system::EntityCommands;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use super::{
    Does, Group, InList, Kind, NicknameBox, Open, Options, Pending, Pick, Setting, Shows, Tab,
    Undrawn,
};
use crate::components::{Control, Level};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::fields::{Field, field};
use crate::ui::{
    CHECKBOX_PAD, Card, Dropdown, Font, Hint, Ink, Shown, Surface, button, checkbox, label, slider,
    text, toggle,
};
use crate::{Nickname, menu};

/// How wide the names of options are, the gap after them, the lists of
/// choices, and a slider, which leaves room beside it for its level.
const NAME_WIDTH: f32 = 160.0;
const NAME_GAP: f32 = 12.0;
const LIST_WIDTH: f32 = 240.0;
const SLIDER_WIDTH: f32 = 180.0;

/// How far in a switch that matters only while another's on is set.
const INDENT: f32 = 24.0;

/// Where the list a control opens is drawn.
#[derive(Component)]
pub(super) struct Holder(Entity);

/// A setting's control, as it's drawn from.
type Offered = (Entity, &'static Setting, Option<&'static Level>);

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    pages: Query<(Entity, &Pending), Undrawn>,
    tab: Res<Tab>,
    options: Res<Options>,
    nickname: Res<Nickname>,
    settings: Query<Offered>,
    tabs: Query<(Entity, &Control), With<Shows>>,
    buttons: Query<(Entity, &Control), With<Does>>,
) {
    let Ok((page, pending)) = pages.single() else {
        return;
    };
    commands.entity(page).insert(Drawn);
    let whole = Node {
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let picture = commands
        .spawn((Picture, whole, Surface::Solid, ChildOf(page)))
        .id();
    let main = Node {
        flex_grow: 1.0,
        flex_direction: FlexDirection::Column,
        padding: UiRect::all(px(32)),
        row_gap: px(24),
        ..default()
    };
    let main = commands.spawn((ChildOf(picture), main)).id();
    commands.spawn((text("Options", Font::Title), ChildOf(main)));
    let body = commands.spawn((stacked(24.0), ChildOf(main))).id();
    let columns = match *tab {
        // Two, as there are too many for one to fit a small window; they
        // stack again where both don't fit across.
        Tab::Game => columns(&mut commands, body),
        _ => [body, body],
    };
    for group in Group::ALL.into_iter().filter(|g| g.tab() == *tab) {
        let within = group.settings(&options);
        if within.is_empty() {
            continue;
        }
        let column = columns[usize::from(matches!(group, Group::Notifications | Group::Extras))];
        let section = commands.spawn((stacked(8.0), ChildOf(column))).id();
        commands.spawn((text(options.title(group), Font::Heading), ChildOf(section)));
        for setting in within {
            let Some(offered) = settings.iter().find(|(_, s, ..)| **s == setting) else {
                continue;
            };
            draw_setting(
                &mut commands,
                section,
                offered,
                &options,
                pending.nickname(&nickname),
            );
        }
    }
    let side = commands.spawn((ChildOf(picture), menu::side())).id();
    for (tab, control) in &tabs {
        let button = (toggle(&control.words, Font::Large), ChildOf(side));
        drawn::draws(&mut commands.spawn(button), tab);
    }
    commands.spawn((menu::spacer(), ChildOf(side)));
    for (does, control) in &buttons {
        let button = (button(&control.words, Font::Large), ChildOf(side));
        drawn::draws(&mut commands.spawn(button), does);
    }
}

/// A column with `gap` between what's in it.
fn stacked(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    }
}

/// Two columns side by side in `body`.
fn columns(commands: &mut Commands, body: Entity) -> [Entity; 2] {
    let row = Node {
        flex_wrap: FlexWrap::Wrap,
        column_gap: px(48),
        row_gap: px(24),
        ..default()
    };
    let row = commands.spawn((ChildOf(body), row)).id();
    [(); 2].map(|_| commands.spawn((stacked(24.0), ChildOf(row))).id())
}

fn draw_setting(
    commands: &mut Commands,
    section: Entity,
    (control, &setting, level): (Entity, &Setting, Option<&Level>),
    options: &Options,
    nickname: &str,
) {
    let caption = options.caption(setting);
    match setting.kind() {
        Kind::Switch => {
            let under = match setting {
                Setting::Notification(i) => options.notifications[i].under.is_some(),
                _ => false,
            };
            let indent = if under { INDENT } else { 0.0 };
            // Its box under the options' names, which its hover reaches out
            // past.
            let node = Node {
                margin: UiRect::left(px(indent - CHECKBOX_PAD)),
                ..default()
            };
            let switch = (checkbox(node, caption, Font::Body), ChildOf(section));
            drawn::draws(&mut commands.spawn(switch), control);
        }
        Kind::Slider => {
            let Some(level) = level else {
                return;
            };
            let holder = named(commands, section, caption).id();
            let ends = setting.ends(options);
            draw_slider(commands, holder, (control, setting), level, &ends);
        }
        Kind::List => {
            let mut holder = named(commands, section, caption);
            holder.insert(Holder(control));
            if let Some(hint) = setting.hint() {
                holder.insert((Hint(hint.into()), Hovered::default()));
            }
        }
        Kind::Text => {
            let holder = named(commands, section, caption).id();
            let typed = Field::new(nickname, tghost::NAME_LONGEST);
            commands.spawn((
                NicknameBox(nickname.to_string()),
                field(typed, px(LIST_WIDTH)),
                Card,
                Draws(control),
                ChildOf(holder),
            ));
        }
    }
}

/// A setting's `name` in a `section`. Gives the node beside it for what
/// it's set by.
fn named<'a>(commands: &'a mut Commands, section: Entity, name: &str) -> EntityCommands<'a> {
    let row = Node {
        align_items: AlignItems::Center,
        column_gap: px(NAME_GAP),
        ..default()
    };
    let row = commands.spawn((ChildOf(section), row)).id();
    let width = Node {
        width: px(NAME_WIDTH),
        ..default()
    };
    commands.spawn((
        ChildOf(row),
        width,
        children![label(name, Font::Body, Ink::Muted)],
    ));
    commands.spawn((ChildOf(row), Node::default()))
}

/// A slider, between what its ends are called where they say more than
/// what it's at does, and what it's at where that says more than its ends.
fn draw_slider(
    commands: &mut Commands,
    holder: Entity,
    (control, setting): (Entity, Setting),
    level: &Level,
    [low, high]: &[String; 2],
) {
    let (ends, says) = match setting {
        Setting::GameSpeed => (true, true),
        Setting::ScrollSpeed | Setting::Zoom => (true, false),
        _ => (false, true),
    };
    let row = Node {
        width: px(LIST_WIDTH),
        align_items: AlignItems::Center,
        column_gap: px(NAME_GAP),
        ..default()
    };
    let row = commands.spawn((row, ChildOf(holder))).id();
    let end = |commands: &mut Commands, words: &str| {
        if ends {
            commands.spawn((text(words, Font::Body), ChildOf(row)));
        }
    };
    end(commands, low);
    let node = Node {
        width: px(SLIDER_WIDTH),
        ..default()
    };
    let slider = (slider(node, level.share), ChildOf(row));
    drawn::slides(&mut commands.spawn(slider), control);
    end(commands, high);
    if says {
        let words = text(&level.words, Font::Body);
        commands.spawn((words, Reads::Level(control), ChildOf(row)));
    }
}

/// Draws each list as it stands, with its choices under it while it's
/// open.
pub(super) fn lists(
    mut commands: Commands,
    open: Res<Open>,
    holders: Query<(Entity, Ref<Holder>)>,
    controls: Query<(&Setting, Ref<Control>, Has<InteractionDisabled>)>,
    picks: Query<(Entity, &Control), With<Pick>>,
) {
    for (row, holder) in &holders {
        let control = holder.0;
        let Ok((setting, shown, greyed)) = controls.get(control) else {
            continue;
        };
        if !open.is_changed() && !shown.is_changed() && !holder.is_added() {
            continue;
        }
        commands.entity(row).despawn_children();
        let opened = open.0 == Some(*setting);
        let list = Dropdown {
            id: shown.id.clone(),
            row,
            width: px(LIST_WIDTH),
            label: Shown {
                ink: greyed.then_some(Ink::Muted),
                ..shown.words.as_str().into()
            },
            open: opened,
        };
        let choices = picks.iter().filter(|_| opened).map(|(pick, control)| {
            let key = control.id.rsplit('.').next().unwrap_or_default();
            let drawn = (Draws(pick), InList);
            (key.to_string(), drawn, control.words.clone())
        });
        list.spawn(
            &mut commands,
            (Draws(control), InList),
            drawn::presses,
            choices,
            drawn::presses,
        );
    }
}
