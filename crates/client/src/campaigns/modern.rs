//! The campaign screen as our own interface draws it: the campaigns down
//! the left, the missions over the menus'
//! [`background`](crate::background), and the buttons at the right.

use bevy::prelude::*;

use super::{
    BackButton, CampaignChoice, CampaignScreen, DifficultyChoice, DifficultyOpen, DifficultyOpener,
    InList, LoadButton, MissionChoice, NameColour, Offered, Pictured, PlayButton, Plays, Undrawn,
};
use crate::Data;
use crate::background::Background;
use crate::components::{Control, Described};
use crate::drawn::{self, Drawn, Draws, Picture, Reads};
use crate::ui::{self, Chosen, Dropdown, Font, Ink, Surface, coloured, label, panel, toggle};

/// How wide the difficulty's list is.
const DIFFICULTY_WIDTH: f32 = 200.0;

/// Where the missions are listed.
#[derive(Component)]
pub(super) struct Missions;

/// Where the dropdown of difficulties goes.
#[derive(Component)]
pub(super) struct Difficulty;

/// The screen's buttons.
type AButton = Or<(With<PlayButton>, With<LoadButton>, With<BackButton>)>;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    screen: Query<Entity, Undrawn>,
    described: Described,
    campaigns: Query<&Pictured, With<CampaignChoice>>,
    buttons: Query<Has<PlayButton>, AButton>,
    background: Res<Background>,
    data: Res<Data>,
    mut images: ResMut<Assets<Image>>,
    formats: Option<Res<bevy::image::CompressedImageFormatSupport>>,
) {
    let Ok(screen) = screen.single() else {
        return;
    };
    commands.entity(screen).insert(Drawn);
    let controls = described.controls(screen);
    let game = &data.0;
    let formats = formats.map(|f| f.0).unwrap_or_default();
    let root = commands
        .spawn((
            Picture,
            ChildOf(screen),
            Node {
                width: percent(100),
                height: percent(100),
                padding: UiRect::all(px(16)),
                column_gap: px(16),
                ..default()
            },
        ))
        .id();
    let column = |commands: &mut Commands, width: Option<f32>| {
        let node = Node {
            width: width.map_or(auto(), px),
            flex_grow: if width.is_some() { 0.0 } else { 1.0 },
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(12)),
            row_gap: px(8),
            ..default()
        };
        commands
            .spawn((ChildOf(root), panel(Surface::Panel, node)))
            .id()
    };

    let left = column(&mut commands, Some(320.0));
    for part in &controls {
        let Ok(pictured) = campaigns.get(part.entity) else {
            continue;
        };
        let words = &part.control.words;
        let mut entry = commands.spawn((toggle(words, Font::Large), ChildOf(left)));
        drawn::draws(&mut entry, part.entity);
        let entry = entry.id();
        let image = (pictured.0.as_deref()).and_then(|p| ui::read_image(game, p, formats));
        if let Some(image) = image {
            // A clear picture still sets the button's height, so it matches
            // the others, but takes no width, so the name stays centred.
            let shown = !ui::clear(&image);
            let picture = commands
                .spawn(Node {
                    width: px(if shown { 48 } else { 0 }),
                    height: px(48),
                    margin: UiRect::right(px(if shown { 8 } else { 0 })),
                    ..default()
                })
                .id();
            if shown {
                (commands.entity(picture)).insert(ImageNode::new(images.add(image)));
            }
            commands
                .entity(entry)
                .insert_children(0, &[picture])
                .insert(ui::card(ui::padded()));
        }
    }

    let middle = column(&mut commands, None);
    let well = commands
        .spawn((
            ChildOf(middle),
            ui::well(Node {
                flex_grow: 1.0,
                overflow: Overflow::clip(),
                ..default()
            }),
        ))
        .id();
    if let Some(video) = &background.0 {
        // Covering the list's whole box at its own shape, cut to it, and
        // darkened for the names over it to be read.
        let cover = Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            overflow: Overflow::clip(),
            ..default()
        };
        let picture = Node {
            min_width: percent(100),
            min_height: percent(100),
            flex_shrink: 0.0,
            ..default()
        };
        let image = ImageNode::new(video.clone());
        let dim = Node {
            position_type: PositionType::Absolute,
            width: percent(100),
            height: percent(100),
            ..default()
        };
        commands.spawn((
            ChildOf(well),
            cover,
            Pickable::IGNORE,
            children![
                (picture, image, crate::video::Shaped, Pickable::IGNORE),
                (dim, Surface::Scrim, Pickable::IGNORE)
            ],
        ));
    }
    commands.spawn((
        Missions,
        ChildOf(well),
        Node {
            flex_grow: 1.0,
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(4)),
            row_gap: px(2),
            overflow: Overflow::scroll_y(),
            ..default()
        },
        ScrollPosition::default(),
    ));
    // The label beside the list, at the right, as the original has it.
    let row = Node {
        justify_content: JustifyContent::End,
        align_items: AlignItems::Center,
        column_gap: px(12),
        ..default()
    };
    let row = commands.spawn((ChildOf(middle), row)).id();
    let strings = game.strings();
    let difficulty = ui::said(&strings)("choose_campaign_Child_text", "Difficulty");
    commands.spawn((label(difficulty, Font::Body, Ink::Body), ChildOf(row)));
    commands.spawn((Difficulty, Node::default(), ChildOf(row)));

    let right = commands
        .spawn((
            ChildOf(root),
            Node {
                width: px(240),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::End,
                row_gap: px(12),
                ..default()
            },
        ))
        .id();
    for part in &controls {
        let Ok(plays) = buttons.get(part.entity) else {
            continue;
        };
        let words = (
            ui::text(&part.control.words, Font::Large),
            Reads::Words(part.entity),
        );
        let mut button = commands.spawn((
            ui::clickable(ui::card(ui::padded())),
            ui::Card,
            children![words],
            ChildOf(right),
        ));
        if plays {
            button.insert(Plays(None));
        }
        drawn::draws(&mut button, part.entity);
    }
}

/// Lists the missions afresh as those offered change.
pub(super) fn missions(
    mut commands: Commands,
    screen: Single<(Entity, Ref<Offered>)>,
    lists: Query<(Entity, Ref<Missions>)>,
    described: Described,
    missions: Query<(&NameColour, &Chosen), With<MissionChoice>>,
) {
    let (screen, offered) = screen.into_inner();
    for (list, added) in &lists {
        if !offered.is_changed() && !added.is_added() {
            continue;
        }
        commands.entity(list).despawn_children();
        for part in described.controls(screen) {
            let Ok((colour, chosen)) = missions.get(part.entity) else {
                continue;
            };
            let node = Node {
                padding: UiRect::axes(px(8), px(4)),
                flex_shrink: 0.0,
                ..default()
            };
            let mut row = commands.spawn((
                ui::list_item(node),
                ChildOf(list),
                children![coloured(part.control.words.clone(), Font::Body, colour.0)],
            ));
            row.insert(Chosen(chosen.0));
            drawn::draws(&mut row, part.entity);
        }
    }
}

/// Draws the dropdown of difficulties afresh as its list opens or closes,
/// or another's chosen.
pub(super) fn difficulty(
    mut commands: Commands,
    open: Res<DifficultyOpen>,
    holders: Query<(Entity, Ref<Difficulty>)>,
    opener: Single<(Entity, Ref<Control>), With<DifficultyOpener>>,
    screen: Single<Entity, With<CampaignScreen>>,
    described: Described,
    choices: Query<&DifficultyChoice>,
) {
    let (opener, control) = opener.into_inner();
    for (holder, added) in &holders {
        if !open.is_changed() && !control.is_changed() && !added.is_added() {
            continue;
        }
        commands.entity(holder).despawn_children();
        let dropdown = Dropdown {
            id: control.id.clone(),
            row: holder,
            width: px(DIFFICULTY_WIDTH),
            label: control.words.as_str().into(),
            open: open.0,
        };
        let choices = described.controls(*screen).into_iter().filter_map(|part| {
            let id = choices.get(part.entity).ok()?.0.to_string();
            let words = part.control.words.clone();
            Some((id, (Draws(part.entity), InList), words))
        });
        let list = dropdown.spawn(
            &mut commands,
            (Draws(opener), InList),
            drawn::presses,
            choices,
            drawn::presses,
        );
        // It's at the foot of the screen.
        if let Some(list) = list {
            ui::rise(&mut commands, list);
        }
    }
}
