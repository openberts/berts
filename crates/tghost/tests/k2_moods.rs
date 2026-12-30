//! What K2's own moods and templates give its computer players. Runs with
//! the game in `K2_INSTALL`; without it, it passes having checked nothing.

use std::path::Path;

use tgdata::{GameData, Id, ResourceRole};
use tghost::Setup;

#[test]
fn stock_moods_value_settlements_walls_and_plenty() {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return;
    };
    let mut game = GameData::open(Path::new(&install)).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for depot in ["k2", "common"] {
        game.add_depot(&data.join(depot)).unwrap();
    }
    let ids: Vec<Id> = game.sais().into_iter().map(|s| s.id).collect();
    let profiles = game.profiles(&ids);
    let moods: Vec<_> = profiles.iter().flat_map(|p| &p.moods).collect();
    assert!(!moods.is_empty());
    for mood in moods {
        let engine = &mood.goal_engine;
        let walls = &engine.combat.wall_strength;
        // computer-players#wall-strength
        assert_eq!(
            [0, 1, 2, 3].map(|l| walls.at(l)),
            [60.0, 100.0, 140.0, 180.0]
        );
        // computer-players#economic-excess
        let excess: Vec<_> = (engine.economic_excess.iter())
            .map(|e| (e.quantity, e.bonus))
            .collect();
        assert_eq!(excess, [(5.0, 10.0), (10.0, 20.0), (15.0, 50.0)]);
        // computer-players#component-values
        let values: Vec<_> = (engine.actor_value.component_value.iter())
            .map(|v| (v.component_ids.clone().unwrap(), v.value))
            .collect();
        assert!(values.contains(&("SETTLEMENT".into(), 200.0)), "{values:?}");
        assert!(values.contains(&("BUILDER".into(), 40.0)), "{values:?}");
        assert!(!engine.recruiting.recruit_preference.is_empty());
        // computer-players#kohan-ii-differences
        assert_eq!(engine.combat.attack_camps_only_priority_multiplier, 1.0);
    }
    let setup = Setup {
        map: game.find_map("(1v1)Battleground").unwrap(),
        ..Setup::default()
    };
    let started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
    let rules = started.world.rules();
    let has = |t: &str, c: &str| rules.components[&Id::from(t)].contains(&Id::from(c));
    assert!(has("drauga_center_village", "denizen"));
    let builders = (rules.components.iter()).filter(|(_, c)| c.contains(&Id::from("builder")));
    assert!(builders.count() > 0);
    assert!(!has("worker", "builder"));
    let upkeep: Vec<&str> = (rules.economy.resources.iter())
        .filter(|r| r.role == ResourceRole::Upkeep)
        .map(|r| r.id.as_str())
        .collect();
    for resource in ["stone", "wood", "iron", "mana", "unit_limit_provided"] {
        assert!(upkeep.contains(&resource), "{upkeep:?}");
    }
    assert_eq!(upkeep.len(), 5, "{upkeep:?}");
}
