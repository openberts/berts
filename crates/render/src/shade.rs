//! Things dimmed whole by the fog of war: how brightly each shows goes with
//! its meshes to their shaders, so that things share materials however
//! they're shaded.

use bevy::mesh::MeshTag;
use bevy::prelude::*;

/// On a model's root, how brightly the fog of war lets it show, 255 for as
/// it is: its materials' own colours are multiplied by it
/// ([fog](../../../docs/spec/fog.toml#what-dims)).
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct Shade(pub u8);

impl Default for Shade {
    fn default() -> Self {
        Shade(255)
    }
}

impl Shade {
    /// What to multiply a colour by.
    pub(crate) fn factor(self) -> f32 {
        f32::from(self.0) / 255.0
    }

    /// As lighting.wesl reads it: what's taken off, so that a mesh with no
    /// tag shows as it is.
    fn tag(self) -> MeshTag {
        MeshTag::new(u32::from(255 - self.0))
    }
}

/// Takes each model's [`Shade`] to its meshes. What sets one in the frame
/// goes before it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Spread;

/// The shade of whatever `entity` is part of, itself included.
pub(crate) fn over(entity: Entity, shades: &Query<&Shade>, parents: &Query<&ChildOf>) -> Shade {
    std::iter::once(entity)
        .chain(parents.iter_ancestors(entity))
        .find_map(|e| shades.get(e).ok())
        .copied()
        .unwrap_or_default()
}

pub(crate) fn spread(
    mut commands: Commands,
    changed: Query<(Entity, &Shade), Changed<Shade>>,
    added: Query<Entity, Added<Mesh3d>>,
    shades: Query<&Shade>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut meshes: Query<Option<&mut MeshTag>, With<Mesh3d>>,
) {
    let mut give = |mesh: Entity, shade: Shade| {
        let Ok(tag) = meshes.get_mut(mesh) else {
            return;
        };
        match tag {
            Some(mut tag) => _ = tag.set_if_neq(shade.tag()),
            None if shade == Shade::default() => {}
            None => _ = commands.entity(mesh).insert(shade.tag()),
        }
    };
    for (root, &shade) in &changed {
        give(root, shade);
        for e in children.iter_descendants(root) {
            give(e, shade);
        }
    }
    for mesh in &added {
        give(mesh, over(mesh, &shades, &parents));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_things_shade_reaches_its_meshes_and_those_it_gains() {
        let mut app = App::new();
        app.add_systems(Update, spread);
        let world = app.world_mut();
        let root = world.spawn(Shade::default()).id();
        let node = world.spawn(ChildOf(root)).id();
        let mesh = world.spawn((Mesh3d::default(), ChildOf(node))).id();
        let apart = world.spawn(Mesh3d::default()).id();
        let tag = |app: &App, e| app.world().get::<MeshTag>(e).map(|t| t.value);
        app.update();
        assert_eq!(tag(&app, mesh), None);

        app.world_mut().entity_mut(root).insert(Shade(128));
        app.update();
        assert_eq!(tag(&app, mesh), Some(127));
        // One put on it since, as its wreck's are.
        let later = (app.world_mut())
            .spawn((Mesh3d::default(), ChildOf(root)))
            .id();
        app.update();
        assert_eq!(tag(&app, later), Some(127));

        app.world_mut().entity_mut(root).insert(Shade::default());
        app.update();
        assert_eq!([mesh, later].map(|e| tag(&app, e)), [Some(0); 2]);
        assert_eq!(tag(&app, apart), None);
    }
}
