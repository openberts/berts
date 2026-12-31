//! The world rules a dialog of the lobby's sets: the scenario map
//! dialog's, or the random map dialog's. Each is a control of the dialog's,
//! and [`modern`] or [`original`] draws them.

use bevy::ecs::system::If;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, ValueChange};
use data::{Id, LobbyRule, RuleKind, RuleValues};

use crate::components::{Control, ControlOf, Level};
use crate::drawn::Draws;
use crate::fields::Field;
use crate::hud::Hud;
use crate::ui::{Chosen, slug};
use crate::{Data, Screen, confirm};

pub(crate) mod modern;
pub(crate) mod original;

/// The world rules a dialog sets, on the dialog.
#[derive(Component)]
pub(crate) struct RuleChoices {
    /// What the world rules are set to, those typed in aside.
    values: RuleValues,
    /// What's been typed for those a number is typed in for.
    typed: RuleValues,
    /// The rules not offered.
    fixed: Vec<Id>,
    /// The world rule whose list of choices is open.
    open: Option<Id>,
    /// What the controls' ids start with, e.g. `scenario`.
    prefix: &'static str,
    /// Counts each time the rules start again, for their controls to be
    /// described afresh only then, so as not to take a slider or a box
    /// from under the person using it.
    started: u32,
}

impl RuleChoices {
    /// The rules at `values`, but for those `fixed`, whose controls' ids
    /// start with `prefix`.
    pub(crate) fn new(prefix: &'static str, values: RuleValues, fixed: Vec<Id>) -> Self {
        RuleChoices {
            values,
            typed: RuleValues::new(),
            fixed,
            open: None,
            prefix,
            started: 0,
        }
    }

    /// Starts again at `values`, but for those `fixed`.
    pub(crate) fn start(&mut self, values: RuleValues, fixed: Vec<Id>) {
        self.values = values;
        self.typed.clear();
        self.fixed = fixed;
        self.open = None;
        self.started += 1;
    }

    /// How many times they've started again.
    pub(crate) fn started(&self) -> u32 {
        self.started
    }

    /// The rule whose list of choices is open.
    pub(crate) fn open(&self) -> Option<&Id> {
        self.open.as_ref()
    }

    /// The rules as they're set, less those not offered.
    pub(crate) fn settled(&self, world_rules: &WorldRules) -> RuleValues {
        let mut rules = self.values.clone();
        for (id, typed) in &self.typed {
            let Some(rule) = world_rules.find(id) else {
                continue;
            };
            let max = match rule.kind {
                RuleKind::Typed { max } => max,
                _ => u32::MAX,
            };
            // Left empty, it's 0 ([scenario-map-dialog#rules-typing]).
            //
            // [scenario-map-dialog#rules-typing]: ../../../docs/spec/scenario-map-dialog.toml
            let typed = data::number(typed).unwrap_or(0);
            rules.insert(id.clone(), typed.min(max).to_string());
        }
        // What the map fixes is played as it has it.
        for id in &self.fixed {
            rules.remove(id);
        }
        rules
    }
}

/// The world rules a dialog offers, in the order the data has them.
#[derive(Resource)]
pub(crate) struct WorldRules(Vec<LobbyRule>);

impl WorldRules {
    /// What each rule is called and what it's set to in `values`.
    pub(crate) fn shown(&self, values: &RuleValues) -> Vec<(String, String)> {
        (self.0.iter())
            .map(|rule| (rule.name.clone(), rule.shown(values)))
            .collect()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &LobbyRule> {
        self.0.iter()
    }

    pub(crate) fn find(&self, id: &Id) -> Option<&LobbyRule> {
        self.0.iter().find(|r| r.id == *id)
    }
}

/// On a control, the world rule it sets.
#[derive(Component, Clone, PartialEq, Debug)]
pub(crate) struct Sets(pub(crate) Id);

/// On a control, the choice it makes for the rule whose list is open.
#[derive(Component)]
pub(crate) struct Pick(Id);

/// On what's drawn of a list or opens one, for a press anywhere else to
/// close it.
#[derive(Component, Clone)]
pub(crate) struct InList;

/// Where the rules' controls are described, for them to be drawn after.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Describe;

/// Where the rules are drawn, after the dialog they're drawn in.
#[derive(SystemSet, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Draw;

pub struct RulesPlugin;

impl Plugin for RulesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(Screen::Lobby), read_rules)
            .add_systems(
                PreUpdate,
                escape_list
                    .after(bevy::input::InputSystems)
                    .before(confirm::Answers),
            )
            .add_systems(
                Update,
                (
                    (
                        close_list,
                        typed.after(crate::fields::type_in),
                        offer,
                        offer_choices,
                        tell,
                    )
                        .chain()
                        .in_set(Describe),
                    (
                        (modern::draw, modern::lists)
                            .chain()
                            .run_if(resource_exists_and_equals(Hud::Modern)),
                        (original::draw, original::lists)
                            .chain()
                            .run_if(resource_exists_and_equals(Hud::Original)),
                    )
                        .in_set(Draw)
                        .after(Describe),
                )
                    .run_if(in_state(Screen::Lobby)),
            );
    }
}

fn read_rules(mut commands: Commands, data: Res<Data>, rules: Option<Res<WorldRules>>) {
    if rules.is_none() {
        commands.insert_resource(WorldRules(data.0.lobby_rules()));
    }
}

/// Describes a control for each rule offered, in place of the last ones, as
/// the rules start again.
fn offer(
    mut commands: Commands,
    choices: Single<(Entity, &RuleChoices), Changed<RuleChoices>>,
    world_rules: Res<WorldRules>,
    controls: Query<Entity, With<Sets>>,
    mut offered: Local<Option<(Entity, u32)>>,
) {
    let (dialog, choices) = *choices;
    let now = Some((dialog, choices.started));
    if *offered == now {
        return;
    }
    *offered = now;
    for control in &controls {
        commands.entity(control).despawn();
    }
    let rules = world_rules.0.iter();
    for rule in rules.filter(|r| !choices.fixed.contains(&r.id)) {
        let id = format!("{}.{}", choices.prefix, slug(rule.id.as_str()));
        let words = match rule.kind {
            // One not set to a number is left empty.
            RuleKind::Typed { .. } => data::number(rule.value(&choices.values))
                .map_or_else(String::new, |n| n.to_string()),
            _ => rule.shown(&choices.values),
        };
        let mut control = commands.spawn((
            Control::new(id, words),
            Sets(rule.id.clone()),
            ControlOf(dialog),
        ));
        match rule.kind {
            RuleKind::Choice(_) => _ = control.observe(open_list),
            RuleKind::Typed { .. } => _ = control.observe(take_keyboard),
            RuleKind::Slid { .. } => {
                _ = control.insert(level(rule, &choices.values)).observe(slide);
            }
        }
    }
}

/// How far along `rule`'s slider is with it set as in `values`, and what it
/// says there.
fn level(rule: &LobbyRule, values: &RuleValues) -> Level {
    let share = match rule.kind {
        RuleKind::Slid { min, max, .. } if max > min => {
            let at = data::number(rule.value(values)).unwrap_or(min);
            (at.clamp(min, max) - min) as f32 / (max - min) as f32
        }
        _ => 0.0,
    };
    Level {
        share,
        words: rule.shown(values),
    }
}

/// Opens a rule's list of choices, or closes it if it's the one open.
fn open_list(
    activate: On<Activate>,
    controls: Query<&Sets>,
    mut choices: Single<&mut RuleChoices>,
) {
    if let Ok(Sets(rule)) = controls.get(activate.entity) {
        choices.open = (choices.open.as_ref() != Some(rule)).then(|| rule.clone());
    }
}

/// Describes the open list's choices, in place of the last one's.
fn offer_choices(
    mut commands: Commands,
    choices: Single<(Entity, &RuleChoices), Changed<RuleChoices>>,
    world_rules: Res<WorldRules>,
    picks: Query<Entity, With<Pick>>,
) {
    for pick in &picks {
        commands.entity(pick).despawn();
    }
    let (dialog, choices) = *choices;
    let Some(rule) = choices.open.as_ref().and_then(|id| world_rules.find(id)) else {
        return;
    };
    let RuleKind::Choice(offered) = &rule.kind else {
        return;
    };
    let set = Id::from(rule.value(&choices.values));
    for choice in offered {
        let id = format!(
            "{}.{}.{}",
            choices.prefix,
            slug(rule.id.as_str()),
            slug(choice.id.as_str())
        );
        commands
            .spawn((
                Control::new(id, &choice.name),
                Chosen(choice.id == set),
                Pick(choice.id.clone()),
                ControlOf(dialog),
            ))
            .observe(choose);
    }
}

/// Makes a choice from the open list, which closes it.
fn choose(activate: On<Activate>, picks: Query<&Pick>, mut choices: Single<&mut RuleChoices>) {
    if let Ok(Pick(choice)) = picks.get(activate.entity)
        && let Some(rule) = choices.open.take()
    {
        choices.values.insert(rule, choice.to_string());
    }
}

/// Gives the keyboard to the box that draws the control pressed.
fn take_keyboard(
    activate: On<Activate>,
    mut commands: Commands,
    fields: Query<(Entity, &Draws), With<Field>>,
) {
    if let Some((entity, _)) = fields.iter().find(|(_, of)| of.0 == activate.entity) {
        commands.trigger(Activate { entity });
    }
}

/// Takes what's typed for a rule.
fn typed(
    fields: Query<(&Field, &Draws), Changed<Field>>,
    mut controls: Query<(&Sets, &mut Control)>,
    mut choices: Single<&mut RuleChoices>,
) {
    for (field, of) in &fields {
        let Ok((Sets(rule), mut control)) = controls.get_mut(of.0) else {
            continue;
        };
        if control.words != field.text {
            control.words.clone_from(&field.text);
            choices.typed.insert(rule.clone(), field.text.clone());
        }
    }
}

/// Sets the world rule a slider's moved for, in its steps.
fn slide(
    moved: On<ValueChange<f32>>,
    controls: Query<&Sets>,
    // Before any lobby there's no slider of its, nor rules.
    If(world_rules): If<Res<WorldRules>>,
    mut choices: Single<&mut RuleChoices>,
) {
    let Ok(Sets(id)) = controls.get(moved.source) else {
        return;
    };
    let Some(RuleKind::Slid { min, max, step }) = world_rules.find(id).map(|r| &r.kind) else {
        return;
    };
    let along = moved.value.clamp(0.0, 1.0) * max.saturating_sub(*min) as f32;
    let at = (min + (along / *step as f32).round() as u32 * step).min(*max);
    choices.values.insert(id.clone(), at.to_string());
}

/// Keeps each rule's control saying what it's set to.
fn tell(
    choices: Single<&RuleChoices, Changed<RuleChoices>>,
    world_rules: Res<WorldRules>,
    mut controls: Query<(&Sets, &mut Control, Option<&mut Level>)>,
) {
    for (Sets(id), mut control, at) in &mut controls {
        let Some(rule) = world_rules.find(id) else {
            continue;
        };
        if matches!(rule.kind, RuleKind::Typed { .. }) {
            continue;
        }
        let words = rule.shown(&choices.values);
        if control.words != words {
            control.words = words;
        }
        if let Some(mut at) = at {
            at.set_if_neq(level(rule, &choices.values));
        }
    }
}

/// Closes whichever list is open on a press anywhere but on it or on what
/// opens one.
fn close_list(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    mut choices: Single<&mut RuleChoices>,
    list: Query<&Hovered, With<InList>>,
) {
    let pressed = mouse.is_some_and(|m| m.just_pressed(MouseButton::Left));
    if pressed && choices.open.is_some() && !list.iter().any(|h| h.get()) {
        choices.open = None;
    }
}

/// Closes whichever list is open on the cancel key, which then does nothing
/// else ([interface#dropdown-choosing-closing]).
///
/// [interface#dropdown-choosing-closing]: ../../../docs/spec/interface.toml
fn escape_list(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    chords: Res<confirm::Keys>,
    mut choices: Single<&mut RuleChoices>,
) {
    if choices.open.is_some() && confirm::take_cancel(&mut keys, &chords) {
        choices.open = None;
    }
}

/// The box a rule's number is typed in, holding `words`.
pub(crate) fn number_box(words: &str, max: u32) -> Field {
    Field {
        digits: true,
        most: (max < u32::MAX).then_some(max.into()),
        ..Field::new(words, max.to_string().len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, kind: RuleKind) -> LobbyRule {
        LobbyRule {
            id: id.into(),
            name: id.into(),
            description: None,
            default: "500".into(),
            kind,
        }
    }

    #[test]
    fn a_number_left_empty_is_played_as_none_and_a_fixed_rule_as_the_map_has_it() {
        let world_rules = WorldRules(vec![
            rule("Money", RuleKind::Typed { max: 9999 }),
            rule("Experience", RuleKind::Typed { max: 100 }),
            rule("Fog", RuleKind::Typed { max: 9 }),
        ]);
        let values = RuleValues::from([("Money".into(), "1000".into())]);
        let mut choices = RuleChoices::new("scenario", values, vec!["Fog".into()]);
        for (id, typed) in [("Money", ""), ("Experience", "101"), ("Fog", "3")] {
            choices.typed.insert(id.into(), typed.into());
        }
        let settled = choices.settled(&world_rules);
        assert_eq!(
            settled,
            RuleValues::from([
                ("Money".into(), "0".into()),
                ("Experience".into(), "100".into()),
            ])
        );
        choices.start(RuleValues::new(), Vec::new());
        assert_eq!(choices.settled(&world_rules), RuleValues::new());
    }
}
