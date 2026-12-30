//! What leading a side gives K2's factions. Runs with the game in
//! `K2_INSTALL`; without it, it passes having checked nothing.

use std::path::Path;
use std::time::Duration;

use tgdata::{GameData, Id};
use tghost::save::Saving;
use tghost::{Clock, Host, Local, Setup, Started};
use tgsim::{Notice, Researchable, World};

fn game() -> Option<GameData> {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return None;
    };
    let mut game = GameData::open(Path::new(&install)).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for depot in ["k2", "common"] {
        game.add_depot(&data.join(depot)).unwrap();
    }
    Some(game)
}

/// A match between two sides of `nation`, led by `factions`, and which
/// sides they are.
fn started(game: &GameData, nation: &str, factions: [&str; 2]) -> (Setup, Started, [u32; 2]) {
    let map = game.find_map("(1v1)Battleground").unwrap();
    let brief = tgmap::Brief::load(game, &map).unwrap();
    let sides: Vec<u32> = brief.sides().map(|p| p.id).collect();
    let sides: [u32; 2] = sides.try_into().unwrap();
    let setup = Setup {
        map,
        nations: sides.map(|p| (p, Id::from(nation))).into(),
        factions: sides.into_iter().zip(factions.map(Id::from)).collect(),
        computers: sides.map(|p| (p, None)).into(),
        ..Setup::default()
    };
    let started = tghost::start(game, &setup, |_| {}, || {}).unwrap();
    // A nation is led only by its own.
    assert_eq!(
        sides.map(|p| started.factions[&p].id.clone()),
        factions.map(Id::from)
    );
    (setup, started, sides)
}

/// The technologies the `template` building offers `player`.
fn offers(world: &mut World, player: u32, template: &str) -> Vec<Id> {
    let b = (world.buildings.iter().position(|b| b.owner == player)).unwrap();
    let own = std::mem::replace(&mut world.buildings[b].template, template.into());
    let offered = (world.research_list(b).iter())
        .zip(world.researchables(player, b))
        .filter(|(_, r)| *r != Researchable::Hidden)
        .map(|(item, _)| item.technology.clone())
        .collect();
    world.buildings[b].template = own;
    offered
}

#[test]
fn what_asks_for_a_faction_is_offered_to_its_sides_alone() {
    let Some(game) = game() else { return };
    let (_, mut started, [nationalist, royalist]) =
        started(&game, "drauga", ["nationalist", "royalist"]);
    let world = &mut started.world;
    // players#faction-technology
    for (side, own) in [
        (nationalist, "faction_nationalist"),
        (royalist, "faction_royalist"),
    ] {
        let held: Vec<&Id> = world.technologies_of(side).collect();
        assert_eq!(held, [&Id::from(own)]);
        let told = |n: &Notice| matches!(n, Notice::Gained { player, technology } if *player == side && *technology == own);
        assert_eq!(world.notices().iter().filter(|n| told(n)).count(), 1);
    }
    // research#gaining-technologies
    let theirs = offers(world, nationalist, "drauga_temple");
    let others = offers(world, royalist, "drauga_temple");
    let [both, speed, life] = ["proselytize", "blessing_speed", "blessing_life"].map(Id::from);
    assert!(theirs.contains(&both) && others.contains(&both));
    assert!(theirs.contains(&speed) && !others.contains(&speed));
    assert!(!theirs.contains(&life) && others.contains(&life));
    // recruiting#required-properties
    let lacks = |side: u32, unit: &str| {
        let centre = (world.settlements.iter())
            .position(|s| s.owner == side)
            .and_then(|s| world.centre_there(s))
            .unwrap();
        world.unit_offered(side, centre, &unit.into()).0.properties
    };
    assert_eq!(lacks(nationalist, "zealot"), Vec::<Id>::new());
    assert_eq!(lacks(royalist, "zealot"), [Id::from("faction_nationalist")]);
}

#[test]
fn a_factions_technology_is_called_by_its_name() {
    let Some(game) = game() else { return };
    let fallen = Id::from("faction_fallen");
    // Its property isn't flagged as a technology.
    assert_eq!(game.technologies()[&fallen].name, "Faction Fallen");
    // The Technology Panel lists what has an icon.
    assert!(game.property_looks().contains_key(&fallen));
}

#[test]
fn a_factions_modifiers_reach_its_companies_and_a_save_gives_them_once() {
    let Some(game) = game() else { return };
    let (setup, started, sides) = started(&game, "Undead", ["fallen", "ceyah"]);
    let mut host = Host::<Local>::new(setup.clone(), started.world);
    host.computers_from(started.profiles);
    let clock = Clock::stopped();
    host.clock(clock.clone());
    // The most health and the health of each member of a side's companies,
    // as shares of its kind's.
    let healths = |world: &World, side: u32| -> Vec<(String, f32, f32)> {
        (world.units.iter().enumerate())
            .filter(|(_, u)| world.organizations[u.organization].owner == side && u.alive())
            .filter_map(|(u, unit)| {
                let own = unit.fighter.as_ref()?.health;
                let name = unit.template.to_string();
                Some((name, world.max_health(u) / own, unit.health / own))
            })
            .collect()
    };
    let [fallen, ceyah] = sides;
    let tick = |host: &mut Host<Local>| {
        clock.pass(Duration::from_secs_f32(tgsim::TICK));
        host.tick();
    };
    // Until each has a company out.
    while sides.iter().any(|&s| healths(host.world(), s).is_empty()) {
        assert!(host.world().time < 60.0, "no companies");
        tick(&mut host);
    }
    // What a side holds reaches a new company as the next tick begins.
    tick(&mut host);
    tick(&mut host);
    let world = host.world();
    for (name, most, now) in healths(world, fallen) {
        // Unhurt, by the greater health it can have.
        assert!((most - 1.1).abs() < 1e-4, "{name}: {most}");
        assert!((now - 1.1).abs() < 1e-4, "{name}: {now}");
    }
    for (name, most, now) in healths(world, ceyah) {
        assert_eq!((most, now), (1.0, 1.0), "{name}");
    }

    let saving = Saving {
        game: &game,
        setup: &setup,
        map: &started.map,
        raising: &started.raising,
        world,
        computers: &started.computers,
        person: None,
        campaign: None,
        at: std::time::UNIX_EPOCH,
        title: "factions",
    };
    let path = std::env::temp_dir().join(format!("k2-factions-{}.tgw", std::process::id()));
    std::fs::write(&path, saving.to_bytes().unwrap()).unwrap();
    let again = Setup {
        map: path.display().to_string(),
        saved: Some(path.clone()),
        computers: sides.map(|p| (p, None)).into(),
        ..Setup::default()
    };
    let loaded = tghost::start(&game, &again, |_| {}, || {});
    std::fs::remove_file(&path).unwrap();
    let loaded = loaded.unwrap();
    for side in sides {
        assert_eq!(world.technologies[&side].len(), 1);
        assert_eq!(loaded.world.technologies[&side].len(), 1);
        assert!(
            loaded
                .world
                .technologies_of(side)
                .eq(world.technologies_of(side))
        );
    }
}
