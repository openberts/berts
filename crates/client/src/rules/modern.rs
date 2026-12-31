//! The world rules as our own interface draws them, a name and what sets it
//! to each, in a panel of the dialog's.

use bevy::prelude::*;
use data::RuleKind;

use super::{InList, Pick, RuleChoices, Sets, WorldRules, number_box};
use crate::components::{Control, Level};
use crate::drawn::{self, Draws, Reads};
use crate::fields::field;
use crate::ui::{self, Dropdown, Font, Hint, Ink, Surface, label, layer, text};

/// How wide a rule's name is, and what sets it.
const NAME_WIDTH: f32 = 180.0;
const WIDTH: f32 = 200.0;
const SLIDER_WIDTH: f32 = 160.0;

/// Where the rules are drawn, after the dialog they're drawn in.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw;

/// Where the world rules are set, and how many a line of it holds.
#[derive(Component)]
pub(crate) struct Panel {
    per_line: u16,
}

/// Where the list a control opens is drawn.
#[derive(Component)]
pub(crate) struct Holder(Entity);

/// The panel a dialog's world rules are laid out in, `per_line` to a line,
/// as `node` places it.
pub(crate) fn panel(per_line: u16, node: Node) -> impl Bundle {
    (
        Panel { per_line },
        ui::panel(Surface::Panel, node),
        // Its lists open over what's under it.
        GlobalZIndex(layer::DIALOG + 1),
    )
}

/// Lays the rules out in a dialog's panel as they're described.
pub(super) fn draw(
    mut commands: Commands,
    choices: Single<(Entity, &RuleChoices)>,
    panel: Single<(Entity, &Panel)>,
    world_rules: Res<WorldRules>,
    controls: Query<(Entity, &Sets, &Control, Option<&Level>)>,
    mut drawn: Local<Option<(Entity, u32)>>,
) {
    let (panel, &Panel { per_line }) = *panel;
    let now = Some((panel, choices.1.started()));
    if *drawn == now {
        return;
    }
    *drawn = now;
    commands.entity(panel).despawn_children();
    for rule in &world_rules.0 {
        let Some((control, _, said, level)) = controls.iter().find(|(_, s, ..)| s.0 == rule.id)
        else {
            continue;
        };
        let row = Node {
            width: percent(100.0 / f32::from(per_line.max(1))),
            column_gap: px(16),
            align_items: AlignItems::Center,
            ..default()
        };
        let name = Node {
            width: px(NAME_WIDTH),
            ..default()
        };
        let name = (label(rule.name.clone(), Font::Body, Ink::Muted), name);
        let mut row = commands.spawn((ChildOf(panel), row, children![name]));
        if let Some(said) = &rule.description {
            row.insert(Hint(said.clone()));
        }
        let row = row.id();
        match rule.kind {
            RuleKind::Choice(_) => {
                commands.spawn((ChildOf(row), Holder(control), Node::default()));
            }
            RuleKind::Typed { max } => {
                let typing = field(number_box(&said.words, max), px(WIDTH));
                commands.spawn((ChildOf(row), typing, Draws(control)));
            }
            RuleKind::Slid { .. } => {
                let node = Node {
                    width: px(SLIDER_WIDTH),
                    ..default()
                };
                let share = level.map_or(0.0, |l| l.share);
                let mut slider = commands.spawn((ChildOf(row), ui::slider(node, share)));
                drawn::slides(&mut slider, control);
                let words = text(said.words.clone(), Font::Body);
                commands.spawn((ChildOf(row), Reads::Level(control), words));
            }
        }
    }
}

/// Draws each rule of choices as it's set, with its list under it while
/// that's open.
pub(super) fn lists(
    mut commands: Commands,
    choices: Single<Ref<RuleChoices>>,
    holders: Query<(Entity, Ref<Holder>)>,
    controls: Query<(&Sets, &Control)>,
    picks: Query<(Entity, &Control), With<Pick>>,
) {
    for (row, holder) in &holders {
        if !choices.is_changed() && !holder.is_added() {
            continue;
        }
        let control = holder.0;
        let Ok((Sets(rule), said)) = controls.get(control) else {
            continue;
        };
        commands.entity(row).despawn_children();
        let open = choices.open() == Some(rule);
        let list = Dropdown {
            id: said.id.clone(),
            row,
            width: px(WIDTH),
            label: said.words.as_str().into(),
            open,
        };
        let offered = picks.iter().filter(|_| open).map(|(pick, control)| {
            let key = control.id.rsplit('.').next().unwrap_or_default();
            let drawn = (Draws(pick), InList);
            (key.to_string(), drawn, control.words.clone())
        });
        list.spawn(
            &mut commands,
            (Draws(control), InList),
            drawn::presses,
            offered,
            drawn::presses,
        );
    }
}
