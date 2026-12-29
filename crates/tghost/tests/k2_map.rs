//! One of K2's own maps, loaded and played by computer players: each side
//! starts with a settlement and a company, keeps them and recruits more.
//!
//! Needs K2 in the folder `K2_INSTALL` names; without it, it passes having
//! checked nothing.

use std::path::{Path, PathBuf};

use tgdata::GameData;
use tghost::{Host, Local, Setup};
use tgmap::Brief;
use tgsim::World;

/// Seconds of game time played: enough for each side to recruit, and too
/// few for either to be beaten.
const PLAYED: f32 = 120.0;

/// How many settlements and companies `player` has.
fn holdings(world: &World, player: u32) -> (usize, usize) {
    let settlements = world.settlements.iter().filter(|s| s.owner == player);
    let companies =
        (world.organizations.iter()).filter(|o| o.owner == player && !o.units.is_empty());
    (settlements.count(), companies.count())
}

#[test]
fn a_map_loads_and_its_sides_play() {
    let Some(install) = std::env::var_os("K2_INSTALL").map(PathBuf::from) else {
        eprintln!("skipped: set K2_INSTALL");
        return;
    };
    let mut game = GameData::open(&install).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for depot in ["k2", "common"] {
        game.add_depot(&data.join(depot)).unwrap();
    }
    let map = game.find_map("(1v1)Battleground").unwrap();
    let brief = Brief::load(&game, &map).unwrap();
    let sides: Vec<u32> = brief.sides().map(|p| p.id).collect();
    assert_eq!(sides.len(), 2);
    let setup = Setup {
        map,
        computers: sides.iter().map(|&p| (p, None)).collect(),
        ..Setup::default()
    };
    let started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
    assert_eq!(started.map.warnings, Vec::<String>::new());
    let mut host = Host::<Local>::new(setup, started.world);
    host.computers_from(started.profiles);

    // What the sides start with is raised within the first second.
    while host.world().time < 1.0 {
        host.tick();
    }
    for &side in &sides {
        assert_eq!(holdings(host.world(), side), (1, 1), "side {side}");
    }
    while host.world().time < PLAYED {
        host.tick();
    }
    for &side in &sides {
        let (settlements, companies) = holdings(host.world(), side);
        assert!(settlements >= 1, "side {side} lost its settlement");
        assert!(companies > 1, "side {side} recruited nothing");
    }
    assert_eq!(host.warnings(), Vec::<String>::new());
}
