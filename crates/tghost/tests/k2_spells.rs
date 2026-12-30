//! K2's casters and the spells they share. Runs with the game in
//! `K2_INSTALL`; without it, it passes having checked nothing.

use std::path::Path;

use tgdata::{Does, GameData, Id, Weapon};
use tghost::Setup;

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

#[test]
fn everything_a_spell_summons_can_be_put_on_the_map() {
    let Some(game) = game() else { return };
    let map = game.find_map("(1v1)Battleground").unwrap();
    let setup = Setup {
        map,
        ..Setup::default()
    };
    let started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
    let rules = started.world.rules();
    let mut templates = Vec::new();
    for f in game.fighters().values() {
        for w in f.weapons.iter().chain(&f.on_death) {
            for s in &w.summons {
                let t = &s.summon.template;
                let ready = rules.raisable.contains_key(t) || rules.drops.contains_key(t);
                assert!(ready, "{t}");
                assert!(s.summon.one_at_a_time && !s.summon.controllable, "{t}");
                templates.push((t.to_string(), s.summon.property.clone()));
            }
        }
    }
    let summoned = Some(Id::from("summoned"));
    assert!(templates.contains(&("company_skeleton_summoned".into(), summoned)));
    // Abaddon's rift is a building, and stays.
    assert!(templates.contains(&("lair_dark_rift".into(), None)));
    assert_eq!(rules.bound_to_fights, [Id::from("summoned")].into());
    // Two companies at once, for a lich of any but the lowest levels, and
    // one as a bone golem dies.
    let fighters = game.fighters();
    let twice = |w: &Weapon| w.summons.len() == 2;
    assert!(fighters[&Id::from("lich")].weapons.iter().any(twice));
    let golem = fighters[&Id::from("bone_golem")].on_death.as_ref().unwrap();
    assert!(golem.summons[0].on_user);
}

#[test]
fn casters_use_each_spell_they_have_in_a_fight() {
    let Some(game) = game() else { return };
    let map = game.find_map("(1v1)Battleground").unwrap();
    let setup = Setup {
        map,
        ..Setup::default()
    };
    let mut w = tghost::start(&game, &setup, |_| {}, || {}).unwrap().world;
    let sides: Vec<u32> = w.settlements.iter().map(|s| s.owner).collect();
    let [x, y] = (w.buildings.iter().find(|b| b.owner == sides[0]))
        .unwrap()
        .position;
    let raisable = w.rules().raisable.clone();
    for caster in ["moonwatcher", "healer", "elder", "warlock", "huntmaster"] {
        for r in 0..w.organizations.len() {
            w.destroy(r);
        }
        // In place of a bandit company's own, his fellows wounded and hard
        // to kill.
        let mut ours = raisable[&Id::from("militia_bandit2")].clone();
        let place = ours.members.pop().unwrap();
        for m in &mut ours.members {
            m.fighter.as_mut().unwrap().health = 900.0;
            m.health = 0.8;
        }
        ours.members.push(tgmap::Member {
            id: place.id,
            position: place.position,
            ..raisable[&Id::from(caster)].members[0].clone()
        });
        let mut theirs = raisable[&Id::from("company_mauler")].clone();
        (ours.owner, theirs.owner) = (sides[0], sides[1]);
        ours.place([x + 26.0, y], [0.0, 1.0]);
        theirs.place([x + 26.0, y + 16.0], [0.0, -1.0]);
        let r = w.add_new_organization(ours);
        w.add_new_organization(theirs);
        let u = *w.organizations[r].units.last().unwrap();
        assert_eq!(w.units[u].template, Id::from(caster));
        let mut cast = std::collections::HashSet::new();
        for _ in 0..40 * 16 {
            w.tick();
            cast.extend(w.units[u].shot.map(|(_, i)| i));
        }
        let weapons = &w.units[u].fighter.as_ref().unwrap().weapons;
        for (i, spell) in weapons.iter().enumerate().filter(|(_, s)| s.spell) {
            // At no experience.
            if spell.choice.levels[0].is_none_or(|l| l == 0) {
                assert!(cast.contains(&i), "{caster}: {:?}", spell.definition);
            }
        }
    }
}
