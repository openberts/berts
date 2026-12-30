//! The box Give Resources and Request Resources ask their amount in
//! ([team-commands#resource-amount-dialog]): a number to type or step,
//! sent to the ally on Ok.
//!
//! [team-commands#resource-amount-dialog]: ../../../docs/spec/team-commands.toml

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::actions::Page;
use crate::components::{Control, ControlOf, Part};
use crate::confirm;
use crate::drawn::{self, Draws};
use crate::fields::{Field, Focused, field};
use crate::ui::{self, Font};
use crate::{Orders, Screen, Sim};

/// The most characters the amount takes.
const LONGEST: usize = 10;

/// What the box says, and what its buttons step the amount by.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(Default))]
pub(crate) struct Words {
    title: String,
    step: u32,
}

impl Words {
    pub(crate) fn of(game: &tgdata::GameData) -> Self {
        let strings = game.strings();
        Words {
            title: ui::said(&strings)("resource_transfer_dialog_name", "Resource Amount"),
            step: game.transfer_step(),
        }
    }
}

/// Whether the box gives the amount or asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Give,
    Request,
}

/// The box's amount field, as the interface that's up draws it.
#[derive(Component)]
pub(crate) struct Amount;

/// The control for the amount, which says what's typed.
#[derive(Component)]
pub(crate) struct AmountControl;

/// A question's number box, for either interface to draw: the controls
/// for its amount, and for stepping that up and down.
#[derive(Component, Clone, Copy)]
pub(crate) struct NumberBox {
    /// Whose stockpile the amount can't go past.
    capped_by: u32,
    pub amount: Entity,
    pub more: Entity,
    pub less: Entity,
}

/// The field a number box's amount is typed in, holding `text`.
pub(crate) fn typing(text: &str) -> Field {
    Field {
        digits: true,
        ..Field::new(text, LONGEST)
    }
}

/// Has `field` be where the amount `control` says is typed, and gives it
/// the keyboard.
pub(crate) fn takes(field: &mut EntityCommands, control: Entity) {
    field.insert((Amount, Draws(control)));
    let id = field.id();
    field.commands().insert_resource(Focused(Some(id)));
}

/// Puts the box up for `player` to give `ally` money or ask it for some.
pub(crate) fn open(
    commands: &mut Commands,
    words: &Words,
    confirm: &confirm::Words,
    (player, ally): (u32, u32),
    way: Way,
) {
    let asked = confirm::ask(commands, Screen::Match, words.title.clone());
    let capped_by = match way {
        Way::Give => player,
        Way::Request => ally,
    };
    let amount = commands
        .spawn((
            Control::new("transfer.amount", "0"),
            AmountControl,
            ControlOf(asked.root()),
        ))
        .observe(press_amount)
        .id();
    let step = words.step as i64;
    let [more, less] = [(step, "transfer.more"), (-step, "transfer.less")].map(|(by, id)| {
        let step =
            move |_: On<Activate>, mut fields: Query<&mut Field, With<Amount>>, sim: Res<Sim>| {
                for mut field in &mut fields {
                    let cap = cap_of(&sim, capped_by);
                    field.text = stepped(&field.text, by, cap).to_string();
                    field.selected = false;
                }
            };
        commands
            .spawn((Control::new(id, format!("{by:+}")), ControlOf(asked.root())))
            .observe(step)
            .id()
    });
    (commands.entity(asked.root())).insert(NumberBox {
        capped_by,
        amount,
        more,
        less,
    });
    let ok = move |_: On<Activate>,
                   fields: Query<&Field, With<Amount>>,
                   mut orders: ResMut<Orders>,
                   sim: Res<Sim>,
                   mut page: ResMut<Page>| {
        let Some(amount) = fields.iter().next().map(|f| typed(&f.text)) else {
            return;
        };
        // team-commands#back-after-use: nothing above 0 leaves the menu up.
        if amount <= 0 {
            return;
        }
        let (to, amount) = (ally, amount as f32);
        let command = match way {
            Way::Give => tgsim::Command::GiveResources { to, amount },
            Way::Request => tgsim::Command::RequestResources { to, amount },
        };
        if let Err(e) = orders.give(&sim.0, player, command) {
            debug!("can't send {amount} to {to}: {e:?}");
        }
        *page = Page::Orders;
    };
    let ok = confirm::offer(commands, asked, confirm.ok.clone(), "transfer.ok", ok);
    confirm::accepts(commands, ok);
    let cancel = confirm::offer(
        commands,
        asked,
        confirm.cancel(),
        "transfer.cancel",
        confirm::nothing,
    );
    confirm::cancels(commands, cancel);
}

/// Draws `number` in our look under `dialog`, its controls among `parts`.
pub(crate) fn draw(commands: &mut Commands, dialog: Entity, number: NumberBox, parts: &[Part]) {
    let said = |control: Entity| {
        let part = parts.iter().find(|part| part.entity == control);
        part.map(|part| part.control.words.clone())
            .unwrap_or_default()
    };
    let column = commands
        .spawn((
            ChildOf(dialog),
            Node {
                width: percent(100),
                flex_direction: FlexDirection::Column,
                row_gap: px(8),
                ..default()
            },
        ))
        .id();
    let typed = field(typing(&said(number.amount)), percent(100));
    takes(&mut commands.spawn((ChildOf(column), typed)), number.amount);
    let row = commands
        .spawn((
            ChildOf(column),
            Node {
                width: percent(100),
                column_gap: px(16),
                ..default()
            },
        ))
        .id();
    for control in [number.more, number.less] {
        let node = Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            ..ui::padded()
        };
        let button = ui::shaped_button(said(control), Font::Large, node);
        drawn::draws(&mut commands.spawn((ChildOf(row), button)), control);
    }
}

/// Gives the keyboard to the amount, as pressing it does.
fn press_amount(_: On<Activate>, mut commands: Commands, amounts: Query<Entity, With<Amount>>) {
    for entity in &amounts {
        commands.trigger(Activate { entity });
    }
}

/// Keeps the most that can be typed to what's in the stockpile that caps
/// it.
pub(crate) fn cap(
    boxes: Query<&NumberBox>,
    mut amounts: Query<(&Draws, &mut Field), With<Amount>>,
    sim: Res<Sim>,
) {
    for (draws, mut field) in &mut amounts {
        let number = boxes.iter().find(|number| number.amount == draws.0);
        let most = number.map(|number| cap_of(&sim, number.capped_by));
        if field.most != most {
            field.most = most;
        }
    }
}

/// The most of `player`'s that can be given.
fn cap_of(sim: &Sim, player: u32) -> i64 {
    sim.0.stockpile(player).floor() as i64
}

/// Has the amount's control say what's typed.
pub(crate) fn follow_typing(
    amounts: Query<&Field, (With<Amount>, Changed<Field>)>,
    mut controls: Query<&mut Control, With<AmountControl>>,
) {
    for field in &amounts {
        for mut control in &mut controls {
            control.words.clone_from(&field.text);
        }
    }
}

/// The amount typed: digits alone, too few to overflow.
fn typed(text: &str) -> i64 {
    text.parse().unwrap_or(0)
}

/// `text`'s amount stepped `by`, never below 0, nor up past `cap`.
fn stepped(text: &str, by: i64, cap: i64) -> i64 {
    let next = typed(text) + by;
    match by > 0 {
        true => next.min(cap),
        false => next.max(0),
    }
}

#[cfg(test)]
mod tests {
    use bevy::state::app::StatesPlugin;
    use tgsim::Action;

    use super::*;
    use crate::actions::Target;

    /// A match hosted here with the player, 1, allied to 2, holding 60
    /// money to the ally's 400, the team commands for 2 up and the box
    /// put up to `way`.
    fn app(way: Way) -> App {
        let mut world = crate::orders::testing::fresh();
        world.sides.players[0].relations = vec![tgmap::Relation::Ally; 2];
        world.set_stockpile(1, 60.5);
        world.set_stockpile(2, 400.0);
        let orders = Orders::hosting(Default::default(), world.clone(), Some(1), "Player");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, StatesPlugin, confirm::ConfirmPlugin))
            .insert_state(Screen::Match)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Focused>()
            .insert_resource(orders)
            .insert_resource(Sim(world))
            .insert_resource(Page::Team(Target::Side(2)))
            .add_systems(Update, (cap, follow_typing));
        let words = Words {
            title: "Resource Amount".into(),
            step: 25,
        };
        let world = app.world_mut();
        let mut commands = world.commands();
        open(
            &mut commands,
            &words,
            &confirm::Words::default(),
            (1, 2),
            way,
        );
        world.flush();
        app.update();
        app
    }

    fn press(app: &mut App, id: &str) {
        let world = app.world_mut();
        crate::components::activate(world, id).expect("no such control");
        app.update();
    }

    fn amount(app: &mut App) -> String {
        let world = app.world_mut();
        let mut fields = world.query_filtered::<&Field, With<Amount>>();
        fields.single(world).unwrap().text.clone()
    }

    fn asked(app: &mut App) -> Vec<Action> {
        let world = app.world_mut();
        let mut sim = world.remove_resource::<Sim>().unwrap();
        world.resource_mut::<Orders>().carry_out(&mut sim.0);
        world.insert_resource(sim);
        crate::orders::testing::asked(world.resource::<Orders>().record())
    }

    fn up(app: &mut App) -> bool {
        let world = app.world_mut();
        world.query::<&Amount>().iter(world).count() > 0
    }

    #[test]
    fn giving_steps_up_to_what_the_player_has_and_sends_it() {
        let mut app = app(Way::Give);
        assert_eq!(amount(&mut app), "0");
        press(&mut app, "transfer.more");
        press(&mut app, "transfer.more");
        press(&mut app, "transfer.more");
        assert_eq!(amount(&mut app), "60");
        press(&mut app, "transfer.less");
        assert_eq!(amount(&mut app), "35");
        app.update();
        let control = crate::components::read(app.world_mut(), "transfer.amount");
        assert_eq!(control.unwrap().words, "35");
        press(&mut app, "transfer.ok");
        let command = tgsim::Command::GiveResources {
            to: 2,
            amount: 35.0,
        };
        assert_eq!(asked(&mut app), [Action::Order { player: 1, command }]);
        assert_eq!(*app.world().resource::<Page>(), Page::Orders);
        assert!(!up(&mut app));
    }

    #[test]
    fn typing_is_capped_by_the_stockpile_as_it_stands() {
        let most = |app: &mut App| {
            app.update();
            let world = app.world_mut();
            let mut fields = world.query_filtered::<&Field, With<Amount>>();
            fields.single(world).unwrap().most
        };
        let mut giving = app(Way::Give);
        assert_eq!(most(&mut giving), Some(60));
        giving
            .world_mut()
            .resource_mut::<Sim>()
            .0
            .set_stockpile(1, 45.9);
        assert_eq!(most(&mut giving), Some(45));
        assert_eq!(most(&mut app(Way::Request)), Some(400));
    }

    #[test]
    fn requesting_steps_up_to_what_the_ally_has() {
        let mut app = app(Way::Request);
        for _ in 0..20 {
            press(&mut app, "transfer.more");
        }
        assert_eq!(amount(&mut app), "400");
        press(&mut app, "transfer.ok");
        let command = tgsim::Command::RequestResources {
            to: 2,
            amount: 400.0,
        };
        assert_eq!(asked(&mut app), [Action::Order { player: 1, command }]);
    }

    #[test]
    fn drawing_the_box_afresh_keeps_the_amount() {
        use bevy::ecs::system::RunSystemOnce;
        let mut app = app(Way::Give);
        press(&mut app, "transfer.more");
        app.update();
        app.world_mut().run_system_once(confirm::redraw).unwrap();
        assert!(!up(&mut app));
        app.update();
        assert_eq!(amount(&mut app), "25");
        let focused = app.world().resource::<Focused>().0.unwrap();
        assert!(app.world().get::<Amount>(focused).is_some());
        press(&mut app, "transfer.more");
        assert_eq!(amount(&mut app), "50");
    }

    #[test]
    fn nothing_or_cancel_sends_nothing_and_leaves_the_menu_up() {
        for answer in ["transfer.ok", "transfer.cancel"] {
            let mut app = app(Way::Give);
            press(&mut app, "transfer.more");
            if answer == "transfer.ok" {
                press(&mut app, "transfer.less");
            }
            press(&mut app, answer);
            assert!(asked(&mut app).is_empty(), "{answer}");
            assert_eq!(*app.world().resource::<Page>(), Page::Team(Target::Side(2)));
            assert!(!up(&mut app));
        }
    }

    #[test]
    fn the_steps_stop_at_nothing_and_at_the_stockpile() {
        assert_eq!(stepped("0", 25, 300), 25);
        assert_eq!(stepped("290", 25, 300), 300);
        assert_eq!(stepped("10", -25, 300), 0);
        assert_eq!(stepped("", -25, 300), 0);
        assert_eq!(stepped("", 25, 10), 10);
    }

    #[test]
    fn a_step_up_brings_what_was_typed_past_the_stockpile_down_to_it() {
        assert_eq!(stepped("500", 25, 300), 300);
        assert_eq!(stepped("500", -25, 300), 475);
    }

    #[test]
    fn any_amount_typed_is_sent_as_it_is() {
        assert_eq!(typed(""), 0);
        assert_eq!(typed("0040"), 40);
        assert_eq!(typed("9999999999"), 9_999_999_999);
    }
}
