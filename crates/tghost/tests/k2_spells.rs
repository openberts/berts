//! K2's casters and the spells they share. Runs with the game in
//! `K2_INSTALL`; without it, it passes having checked nothing.

use std::path::Path;

use tgdata::{Does, GameData, Id, Weapon};

fn game() -> Option<GameData> {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return None;
    };
    Some(GameData::open(Path::new(&install)).unwrap())
}

#[test]
fn casters_have_the_shared_spells_they_name() {
    let Some(game) = game() else { return };
    let fighters = game.fighters();
    let spells = |unit: &str| -> Vec<&Weapon> {
        let fighter = &fighters[&Id::from(unit)];
        fighter.weapons.iter().filter(|w| w.spell).collect()
    };
    let named = |unit: &str| -> Vec<String> {
        let named = |w: &&Weapon| w.definition.as_ref().unwrap().to_string();
        spells(unit).iter().map(named).collect()
    };
    let wizard = ["lightning", "lightning2", "storm_shield", "storm_shield2"];
    assert_eq!(named("wizard"), wizard);
    // One of each pair at any level.
    let levels: Vec<_> = spells("wizard").iter().map(|w| w.choice.levels).collect();
    let [low, high] = [[Some(0), Some(2)], [Some(3), Some(3)]];
    assert_eq!(levels, [low, high, low, high]);
    // Whatever heals by a spell is chosen in a fight, not put to repairs.
    let healing = fighters
        .values()
        .flat_map(|f| &f.weapons)
        .filter(|w| w.healing);
    let mut healed = 0;
    for w in healing {
        healed += 1;
        assert!(w.targets.for_friends(), "{:?}", w.definition);
        assert!(
            w.hits
                .iter()
                .any(|h| matches!(h.does, Does::Heal(a) if a > 0.0))
        );
    }
    assert!(healed > 0);
}
