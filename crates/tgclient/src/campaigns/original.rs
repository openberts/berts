//! The campaign screen as the original interface draws it, from its layout,
//! fitted to the window at the layouts' 4:3 shape, over the menus'
//! [`background`](crate::background). `docs/spec/campaigns.toml` says how
//! under "The campaign screen".

use bevy::picking::events::PointerPress;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use tgdata::widgets::{Rect, ViewElement, Widget};

use super::{
    BackButton, CampaignChoice, CampaignScreen, DifficultyChoice, DifficultyOpen, DifficultyOpener,
    InList, LoadButton, MissionChoice, NameColour, Offered, Pictured, PlayButton, Plays, Undrawn,
};
use crate::background::Background;
use crate::components::{Control, Described};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::hud::original::Drawing;
use crate::hud::original::laid::{self, Kit, Laid, Stage};
use crate::hud::original::list_box::ListBox;
use crate::hud::original::widgets::{self, Opened};
use crate::ui::Chosen;
use crate::video::Looping;

const FILE: &str = "UI/Menus/choose_campaign.tgi";
const SCREEN: &str = "ChooseCampaign";
const GLOBE: &str = "ChooseCampaignGlobeBink";
/// A campaign's button, what goes on it, and where the buttons go.
const CAMPAIGN: &str = "CampaignButton";
const CAMPAIGN_ON: &str = "CampaignButtonDecalLabel";
const CAMPAIGNS: &str = "CampaignButtonsViewport";
/// The missions' panel, and the panels in it for their list and for the
/// difficulty.
const MISSIONS: &str = "MissionPanel";
const LIST_PANEL: &str = "MissionListboxPanel";
const LIST: &str = "MissionListbox";
const DIFFICULTY_PANEL: &str = "DifficultyPanel";
const DIFFICULTY: &str = "DifficultyDropdown";
const PLAY: &str = "PlayButton";
const REPLAY: &str = "ReplayButton";
const LOAD: &str = "LoadGameButton";
const BACK: &str = "ExitButton";

/// Where the missions' list box, as laid out, is drawn, and what it's
/// placed within.
#[derive(Component)]
pub(super) struct Missions {
    list: Widget,
    within: Rect,
}

/// On what opens the list of difficulties, to draw that under it.
#[derive(Component)]
pub(super) struct Opens {
    stage: Entity,
    dropdown: Widget,
    at: Rect,
}

/// The list of difficulties, as drawn.
#[derive(Component)]
pub(super) struct List;

/// What's on a campaign's button, which goes `held` over while it's chosen.
#[derive(Component)]
pub(super) struct Contents {
    rest: Laid,
    held: Laid,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    screen: Query<Entity, Undrawn>,
    described: Described,
    campaigns: Query<(&Pictured, &Chosen), With<CampaignChoice>>,
    opener: Single<Entity, With<DifficultyOpener>>,
    play: Single<Entity, With<PlayButton>>,
    load: Query<Entity, With<LoadButton>>,
    back: Single<Entity, With<BackButton>>,
    background: Res<Background>,
    mut drawing: Drawing,
) {
    let Ok(screen) = screen.single() else {
        return;
    };
    commands.entity(screen).insert(Drawn);
    let whole = Node {
        width: percent(100),
        height: percent(100),
        ..default()
    };
    let window = (
        Picture,
        whole,
        BackgroundColor(Color::BLACK),
        ChildOf(screen),
    );
    let window = commands.spawn(window).id();
    let clipped = Node {
        position_type: PositionType::Absolute,
        overflow: Overflow::clip(),
        ..default()
    };
    let stage = commands.spawn((Stage, clipped, ChildOf(window))).id();
    if let Some(background) = &background.0 {
        commands.spawn((
            Laid::over(Rect::SCREEN, Vec2::ZERO),
            Node::default(),
            ImageNode::new(background.clone()).with_mode(NodeImageMode::Stretch),
            Pickable::IGNORE,
            ChildOf(stage),
        ));
    }
    drawing.draw(|kit| {
        let widgets = kit.game().menu_widgets(FILE);
        let widget = |name: &str| widgets.iter().find(|w| w.name == name);
        if let Some(view) = widget(SCREEN).and_then(|s| s.view.as_ref()) {
            laid::elements(&mut commands, stage, view, Rect::SCREEN, kit);
        }
        if let Some(globe) = widget(GLOBE).filter(|_| kit.game().campaign_globe()) {
            let videos = Looping::new(globe.videos.clone(), 0, kit.pictures.images());
            commands.spawn((
                Laid::over(globe.bounds(Rect::SCREEN), Vec2::ZERO),
                Node::default(),
                ImageNode::new(videos.image.clone()).with_mode(NodeImageMode::Stretch),
                videos,
                Pickable::IGNORE,
                ChildOf(stage),
            ));
        }
        if let (Some(column), Some(look)) = (widget(CAMPAIGNS), widget(SCREEN)) {
            let campaigns: Vec<_> = (described.controls(screen).into_iter())
                .filter_map(|part| {
                    let (pictured, chosen) = campaigns.get(part.entity).ok()?;
                    Some((part.entity, part.control, pictured, chosen))
                })
                .collect();
            draw_campaigns(&mut commands, stage, column, look, &campaigns, kit);
        }
        if let Some(panel) = widget(MISSIONS) {
            draw_missions(&mut commands, stage, panel, *opener, kit);
        }
        let mut buttons = vec![
            (PLAY, *play, Some(Plays(Some(false)))),
            (REPLAY, *play, Some(Plays(Some(true)))),
            (BACK, *back, None),
        ];
        buttons.extend(load.iter().map(|load| (LOAD, load, None)));
        for (name, control, plays) in buttons {
            let Some(button) = widget(name) else {
                continue;
            };
            let placed = (button, Rect::SCREEN);
            let mut drawn = laid::button(&mut commands, stage, placed, "", false, kit);
            if let Some(plays) = plays {
                drawn.insert(plays);
            }
            drawn::draws(&mut drawn, control);
        }
    });
}

/// Draws the campaigns' buttons one under another from the top left of
/// `column`, scrolling if they don't fit it
/// ([campaigns#campaign-button-places]).
///
/// [campaigns#campaign-button-places]: ../../../../docs/spec/campaigns.toml
fn draw_campaigns(
    commands: &mut Commands,
    stage: Entity,
    column: &Widget,
    look: &Widget,
    campaigns: &[(Entity, &Control, &Pictured, &Chosen)],
    kit: &mut Kit,
) {
    let Some(button) = look.child(CAMPAIGN) else {
        return;
    };
    let at = column.bounds(Rect::SCREEN);
    let bar = laid::scroll_bar(column).map(|b| (b, b.bounds(at)));
    let shown = Rect {
        right: bar.map_or(at.right, |(_, bar)| bar.left),
        ..at
    };
    let content = laid::scroller(commands, stage, shown, bar, None, kit.pictures);
    let corner = Rect {
        left: 0.0,
        top: 0.0,
        ..Rect::SCREEN
    };
    let size = button.bounds(corner);
    for &(control, said, pictured, chosen) in campaigns {
        // Stacked by the column, the button filling its place in it.
        let place = Laid {
            width: Some(size.width()),
            height: Some(size.height()),
            ..default()
        };
        let node = Node {
            flex_shrink: 0.0,
            ..default()
        };
        let place = (commands.spawn((place, node, Pickable::IGNORE, ChildOf(content)))).id();
        let own = Rect {
            left: 0.0,
            top: 0.0,
            right: size.width(),
            bottom: size.height(),
        };
        let mut drawn = widgets::switch(commands, place, (button, own), None, kit);
        drawn
            .insert((Draws(control), Chosen(chosen.0)))
            .observe(press);
        let drawn = drawn.id();
        let rest = Laid::over(own, Vec2::ZERO);
        // Only a button with a client moves what's on it
        // ([campaigns#campaign-button-states]).
        let by = |key: &str| match button.child("Client") {
            Some(_) => button.fields.number(key).unwrap_or(0.0),
            None => 0.0,
        };
        let by = Vec2::new(by("pressed_client_L"), by("pressed_client_T"));
        let held = Laid::over(own, -by);
        let clipped = Node {
            overflow: Overflow::clip(),
            ..default()
        };
        let contents = commands
            .spawn((
                if chosen.0 { held } else { rest },
                Contents { rest, held },
                clipped,
                Pickable::IGNORE,
                ChildOf(drawn),
            ))
            .id();
        if let Some(on) = look.child(CAMPAIGN_ON) {
            draw_contents(commands, contents, on, own, (said, pictured), kit);
        }
    }
}

/// Draws a campaign's picture and name over its button, `at` its place
/// ([campaigns#campaign-button-contents]).
///
/// [campaigns#campaign-button-contents]: ../../../../docs/spec/campaigns.toml
fn draw_contents(
    commands: &mut Commands,
    contents: Entity,
    on: &Widget,
    at: Rect,
    (said, pictured): (&Control, &Pictured),
    kit: &mut Kit,
) {
    if let Some(decal) = on.child("Decal")
        && let Some(part) = decal.parts.first()
        && pictured.0.is_some()
    {
        let picture = ViewElement {
            texture: pictured.0.clone(),
            ..part.clone()
        };
        laid::elements(commands, contents, &picture, decal.bounds(at), kit);
    }
    if let Some(label) = on.child("Label")
        && let Some(part) = label.label_part()
    {
        let at = part.bounds.place(label.bounds(at));
        laid::one_line(commands, contents, at, part, &said.words, kit);
    }
}

/// Chooses a campaign as the left button goes down on it
/// ([campaigns#campaign-button-states]).
///
/// [campaigns#campaign-button-states]: ../../../../docs/spec/campaigns.toml
fn press(press: On<PointerPress>, mut commands: Commands, drawn: Query<&Draws>) {
    if press.button == PointerButton::Primary
        && let Ok(&Draws(entity)) = drawn.get(press.entity)
    {
        commands.trigger(Activate { entity });
    }
}

/// Moves what's on each campaign's button as it's chosen.
pub(super) fn settle(
    buttons: Query<&Chosen>,
    mut contents: Query<(&Contents, &ChildOf, &mut Laid)>,
) {
    for (contents, button, mut laid) in &mut contents {
        let chosen = buttons.get(button.parent()).is_ok_and(|c| c.0);
        laid.set_if_neq(if chosen { contents.held } else { contents.rest });
    }
}

/// Draws the missions' panel, their list box to be filled in, and the
/// dropdown of difficulties.
///
/// [interface#cut-to-parent]: ../../../../docs/spec/interface.toml
fn draw_missions(
    commands: &mut Commands,
    stage: Entity,
    panel: &Widget,
    opener: Entity,
    kit: &mut Kit,
) {
    // Each cut to what it's in ([interface#cut-to-parent]).
    let at = panel.bounds(Rect::SCREEN).cut(Rect::SCREEN);
    if let Some(view) = &panel.view {
        laid::elements(commands, stage, view, Rect::SCREEN, kit);
    }
    if let Some(inner) = panel.child(LIST_PANEL) {
        if let Some(view) = &inner.view {
            laid::elements(commands, stage, view, at, kit);
        }
        if let Some(list) = inner.child(LIST) {
            commands.spawn((
                Missions {
                    list: list.clone(),
                    within: inner.bounds(at).cut(at),
                },
                Laid::over(Rect::SCREEN, Vec2::ZERO),
                Node::default(),
                Pickable::IGNORE,
                ChildOf(stage),
            ));
        }
    }
    if let Some(inner) = panel.child(DIFFICULTY_PANEL) {
        if let Some(view) = &inner.view {
            laid::elements(commands, stage, view, at, kit);
        }
        if let Some(dropdown) = inner.child(DIFFICULTY) {
            let within = inner.bounds(at).cut(at);
            let at = dropdown.bounds(within).cut(within);
            let (drawn, words) = widgets::dropdown(commands, stage, (dropdown, at), kit);
            if let Some([_, text]) = words {
                commands.entity(text).insert(Reads::Words(opener));
            }
            let opens = Opens {
                stage,
                dropdown: dropdown.clone(),
                at,
            };
            let mut drawn = commands.entity(drawn);
            drawn.insert((InList, opens));
            drawn::draws(&mut drawn, opener);
        }
    }
}

/// Lists the missions afresh as those offered change.
pub(super) fn missions(
    mut commands: Commands,
    screen: Single<(Entity, Ref<Offered>)>,
    lists: Query<(Entity, Ref<Missions>)>,
    described: Described,
    missions: Query<(&NameColour, &Chosen), With<MissionChoice>>,
    mut drawing: Drawing,
) {
    let (screen, offered) = screen.into_inner();
    for (stage, missions_at) in &lists {
        if !offered.is_changed() && !missions_at.is_added() {
            continue;
        }
        commands.entity(stage).despawn_children();
        drawing.draw(|kit| {
            let missions: Vec<_> = (described.controls(screen).into_iter())
                .filter_map(|part| Some((part, missions.get(part.entity).ok()?)))
                .collect();
            let selected = missions.iter().position(|(_, (_, chosen))| chosen.0);
            let size = (missions.len(), selected);
            let placed = (&missions_at.list, missions_at.within);
            let list = ListBox::draw(&mut commands, stage, placed, size, kit);
            for (part, (colour, chosen)) in missions {
                let words = &part.control.words;
                let mut row = list.row(&mut commands, words, colour.0, kit);
                row.insert(Chosen(chosen.0));
                drawn::draws(&mut row, part.entity);
            }
        });
    }
}

/// Draws the list of difficulties under its dropdown while it's open.
#[allow(clippy::too_many_arguments)]
pub(super) fn difficulties(
    mut commands: Commands,
    open: Res<DifficultyOpen>,
    mut openers: Query<(Ref<Opens>, &mut Opened)>,
    screen: Single<Entity, With<CampaignScreen>>,
    described: Described,
    choices: Query<(), With<DifficultyChoice>>,
    drawn: Query<Entity, With<List>>,
    mut drawing: Drawing,
) {
    if !open.is_changed() && !openers.iter().any(|(opens, _)| opens.is_added()) {
        return;
    }
    for list in &drawn {
        commands.entity(list).despawn();
    }
    for (opens, mut opened) in &mut openers {
        opened.set_if_neq(Opened(open.0));
        if !open.0 {
            continue;
        }
        let choices: Vec<_> = (described.controls(*screen).into_iter())
            .filter(|part| choices.contains(part.entity))
            .map(|part| (part.entity, part.control.words.as_str()))
            .collect();
        let under = (&opens.dropdown, opens.at);
        let list = drawing
            .draw(|kit| widgets::list(&mut commands, opens.stage, under, &choices, InList, kit));
        if let Some(list) = list.flatten() {
            commands.entity(list).insert(List);
        }
    }
}
