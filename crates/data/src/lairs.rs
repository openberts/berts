//! Lairs: what they do left alone, and what killing one pays
//! ([settlements#lair-data](../../../docs/spec/settlements.toml)).

use std::collections::HashMap;

use crate::{GameData, Id};

/// What a lair does, from its template's lair component.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lair {
    /// The other lair it founds, if it does.
    pub spawns: Option<Id>,
    /// The most it founds in its life.
    pub spawn_max: u32,
    /// The nearest and farthest from it one goes.
    pub spawn_distance: [f32; 2],
    /// Seconds at its full strength before an event; 0 for a lair that has
    /// none.
    pub event_time: f32,
    /// The chance, 0 to 1, that anything comes of an event.
    pub event_chance: f32,
    /// The chance, 0 to 1, that what comes of it is marauders.
    pub marauder_chance: f32,
    /// The least and most its killer gets of what's stockpiled.
    pub reward: [f32; 2],
}

impl GameData {
    /// What each template that's a lair does, by template id.
    pub fn lairs(&self) -> HashMap<Id, Lair> {
        self.by_template(|t| {
            let l = t.lair_component.as_ref()?;
            Some(Lair {
                spawns: l.spawn_ids.clone(),
                spawn_max: l.spawn_max.unwrap_or(0),
                spawn_distance: l.spawn_distance.unwrap_or_default(),
                event_time: l.event_time.unwrap_or(0.0),
                event_chance: l.event_chance.unwrap_or(0.0),
                marauder_chance: l.marauder_chance.unwrap_or(0.0),
                reward: l.reward.unwrap_or_default(),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{empty, folder};

    #[test]
    fn a_lair_takes_the_components_defaults_where_it_sets_none() {
        let dir = folder(
            "lairs",
            &[
                ("index.lst", "Things/camp.tgi\n"),
                (
                    "Things/camp.tgi",
                    "[Thing]\n{\n\tIDS = camp\n\t[LairComponent]\n\t{\n\t\treward = 20, 35\n\t}\n}\n",
                ),
            ],
        );
        let mut game = empty();
        game.add_depot(&dir).unwrap();
        let camp = Lair {
            reward: [20.0, 35.0],
            ..Default::default()
        };
        assert_eq!(game.lairs(), HashMap::from([("camp".into(), camp)]));
        let _ = std::fs::remove_dir_all(dir);
    }
}
