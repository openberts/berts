//! Companies designed from K2's own data come out as designed and are saved
//! and loaded so. Runs with the game in `K2_INSTALL`; without it, it passes
//! having checked nothing.

use std::path::Path;

use tgck::map::MapFile;
use tgdata::{GameData, Id};
use tghost::Setup;
use tghost::save::Saving;

fn templates(w: &tgsim::World, r: usize) -> Vec<String> {
    let units = w.organizations[r].units.iter();
    units.map(|&u| w.units[u].template.to_string()).collect()
}

#[test]
fn a_designed_company_is_saved_and_loaded_with_its_own_units() {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return;
    };
    let mut game = GameData::open(Path::new(&install)).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for depot in ["k2", "common"] {
        game.add_depot(&data.join(depot)).unwrap();
    }
    let setup = Setup {
        map: game.find_map("(1v1)Battleground").unwrap(),
        ..Setup::default()
    };
    let mut started = tghost::start(&game, &setup, |_| {}, || {}).unwrap();
    let w = &mut started.world;
    let (settlement, player) = (w.settlements.iter().enumerate())
        .find(|(_, s)| s.owner != 0)
        .map(|(i, s)| (i, s.owner))
        .expect("a side's settlement");
    w.set_stockpile(player, 1000.0);
    let recruit = |template: &Id, units: &[Option<Id>]| tgsim::Command::Recruit {
        settlement,
        template: template.clone(),
        design: Some(units.to_vec()),
        hero: None,
    };
    // Every company a kind of settlement lists is a design it can have, but
    // for heroes, which come from a side's pool.
    let rules = w.rules();
    for (settlement, units) in &rules.settlement_units {
        for template in &rules.recruit_lists[settlement] {
            let blueprint = &rules.blueprints[template];
            assert!(blueprint.complete(blueprint.units()), "{template}");
            for (unit, kind) in blueprint.units().iter().zip(blueprint.kinds()) {
                let Some(unit) = unit else { continue };
                if rules.heroes.iter().any(|h| h.id == *unit) {
                    continue;
                }
                let fits = rules.kinds[unit].properties.contains(kind);
                assert!(units.contains(unit) && fits, "{template}: {unit} as {kind}");
            }
        }
    }
    // A company it can recruit now, with flankers the template has none of.
    let mut units: Vec<Id> = (w.rules().settlement_units)[&w.settlements[settlement].template]
        .iter()
        .cloned()
        .collect();
    units.sort();
    let (order, template, design) = (w.company_list(settlement).iter())
        .find_map(|template| {
            let blueprint = w.rules().blueprints.get(template)?;
            let flank = (blueprint.kinds().iter()).position(|k| k.as_str() == "flank")?;
            units.iter().find_map(|unit| {
                let mut design = blueprint.units().to_vec();
                if design[flank].replace(unit.clone()).is_some() {
                    return None;
                }
                let order = recruit(template, &design);
                (w.check(player, &order).is_ok()).then(|| (order, template.clone(), design))
            })
        })
        .expect("a design with flankers");
    let before = w.organizations.len();
    w.apply(player, order).unwrap();
    assert_eq!(w.organizations.len(), before + 1);
    let want = templates(w, before);
    let own = w.rules().raisable[&template].members.len();
    assert!(want.len() > own, "{template} as {design:?}: {want:?}");
    let id = w.organizations[before].id;

    let saving = Saving {
        game: &game,
        setup: &setup,
        map: &started.map,
        raising: &started.raising,
        world: &started.world,
        computers: &started.computers,
        person: Some((player, "Player")),
        campaign: None,
        at: std::time::SystemTime::now(),
        title: "Designed",
    };
    let folder = std::env::temp_dir().join(format!("company-designs-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("designed.RCG");
    std::fs::write(&path, saving.to_bytes().unwrap()).unwrap();
    let record = MapFile::open(&path).unwrap();
    let thing = record.things.iter().find(|t| t.head.id == id).unwrap();
    let slots = &thing.organization().unwrap().slots;
    let setup = Setup {
        map: path.display().to_string(),
        saved: Some(path.clone()),
        ..Setup::default()
    };
    let loaded = tghost::start(&game, &setup, |_| {}, || {});
    std::fs::remove_dir_all(&folder).unwrap();
    let named = |u: &Option<Id>| u.as_ref().map(Id::to_string).unwrap_or_default();
    assert_eq!(*slots, design.iter().map(named).collect::<Vec<_>>());
    println!("{template} as {want:?}");
    let w = loaded.unwrap().world;
    let r = w.organizations.iter().position(|o| o.id == id).unwrap();
    assert_eq!(templates(&w, r), want);
    assert_eq!(w.organizations[r].design, Some(design));
}

#[test]
fn every_settlement_starts_with_favourites_it_could_recruit() {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return;
    };
    let game = GameData::open(Path::new(&install)).unwrap();
    let recruits = game.settlement_recruits();
    let favourites = game.default_favourites();
    let most = game.favourite_slots();
    assert!(!favourites.is_empty());
    for (settlement, list) in &favourites {
        assert!(!list.is_empty() && list.len() <= most, "{settlement}");
        assert!(list.iter().all(|c| recruits[settlement].contains(c)));
        println!("{settlement}: {list:?}");
    }
    let glyphs = game.role_glyphs();
    assert!(glyphs.contains_key(&Id::from("role_archer")));
    for path in glyphs.values() {
        assert!(game.read(path).is_some(), "{path}");
    }
}

#[test]
fn a_front_line_unit_picks_the_template_of_a_design() {
    let Some(install) = std::env::var_os("K2_INSTALL") else {
        eprintln!("skipped: set K2_INSTALL");
        return;
    };
    let mut game = GameData::open(Path::new(&install)).unwrap();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    for depot in ["k2", "common"] {
        game.add_depot(&data.join(depot)).unwrap();
    }
    let setup = Setup {
        map: game.find_map("(1v1)Battleground").unwrap(),
        ..Setup::default()
    };
    let w = tghost::start(&game, &setup, |_| {}, || {}).unwrap().world;
    let mut placed = 0;
    for (settlement, s) in w.settlements.iter().enumerate() {
        let player = s.owner;
        if player == 0 {
            continue;
        }
        let blank = w.blank_design(settlement).expect("a layout to start from");
        assert!(blank.units.iter().all(Option::is_none));
        assert!(!w.design_ready(player, settlement, &blank));
        let layout = w.design_layout(settlement, &blank).unwrap();
        let front = layout.front().expect("a front line");
        let flank = (layout.kinds.iter())
            .position(|k| k.as_str() == "flank")
            .expect("flankers");
        let flanker = &w.candidates(player, settlement, &layout.kinds[flank])[0];
        let flanked = (w.place(player, settlement, &blank, flank, flanker)).unwrap();
        assert_eq!(flanked.template, None, "only the front line picks one");
        for unit in w.candidates(player, settlement, &layout.kinds[front]) {
            let Some(design) = w.place(player, settlement, &flanked, front, &unit) else {
                continue;
            };
            let template = design.template.as_ref().expect("a template");
            let theirs = w.design_layout(settlement, &design).unwrap();
            assert_eq!(design.units.len(), theirs.kinds.len(), "{template}");
            let front = theirs.front().unwrap();
            assert_eq!(design.units[front].as_ref(), Some(&unit), "{template}");
            // The flankers stay wherever the template has a place for them.
            let kept = (theirs.kinds.iter().zip(&theirs.locked).zip(&design.units))
                .find(|((k, locked), _)| k.as_str() == "flank" && !**locked);
            if let Some((_, unit)) = kept {
                assert_eq!(unit.as_ref(), Some(flanker), "{template}");
            }
            assert_eq!(w.place(player, settlement, &design, front, &unit), None);
            placed += 1;
        }
    }
    assert!(placed > 0);
}
