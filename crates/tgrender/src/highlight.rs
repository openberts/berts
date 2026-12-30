//! The highlights on shapes whose models ask for them
//! ([lighting](../../../docs/spec/lighting.toml#specular-highlight)),
//! which `lighting.wesl` works out.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;

use crate::glow::GlowMaterial;
use crate::lit::LitMaterial;
use crate::team::TeamMaterial;

/// How a material shines: black for one that doesn't.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Highlight {
    /// The material's specular colour (rgb) and glossiness (w).
    pub material: Vec4,
    /// The specular colour of the light on it (rgb).
    pub light: Vec4,
    /// Towards that light, in the world (xyz).
    pub towards: Vec4,
}

impl Highlight {
    /// What a shape of `material` shines with, before any light, where the
    /// specular property on it is `asked`; `None` if it doesn't.
    pub(crate) fn of(
        material: Option<&nif::Material>,
        asked: Option<&nif::Specular>,
    ) -> Option<Highlight> {
        let m = material.filter(|m| m.specular != [0.0; 3])?;
        asked.filter(|s| s.on())?;
        Some(Highlight {
            material: Vec3::from(m.specular).extend(m.glossiness),
            ..default()
        })
    }
}

/// On a directional light: its specular colour, which Bevy's lights have
/// no room for.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct SpecularColour(pub [f32; 3]);

/// On a mesh whose material, its alone, has a highlight.
#[derive(Component)]
pub(crate) struct Shines;

/// A material that can have a highlight.
pub(crate) trait Shiny: Material {
    fn highlight(&mut self) -> &mut Highlight;
    fn highlighted(&self) -> Highlight;
}

macro_rules! shiny {
    ($($material:ty),*) => {$(
        impl Shiny for $material {
            fn highlight(&mut self) -> &mut Highlight {
                &mut self.extension.highlight
            }
            fn highlighted(&self) -> Highlight {
                self.extension.highlight
            }
        }
    )*};
}
shiny!(LitMaterial, GlowMaterial, TeamMaterial);

/// Tells the materials that shine of the light on them: the first where
/// they're seen, as the map and each view have one that moves highlights.
pub(crate) fn shine<M: Shiny>(
    meshes: Query<(&MeshMaterial3d<M>, Option<&RenderLayers>), With<Shines>>,
    lights: Query<(&SpecularColour, &GlobalTransform, Option<&RenderLayers>)>,
    mut materials: ResMut<Assets<M>>,
) {
    for (material, layers) in &meshes {
        let layers = layers.unwrap_or_default();
        let light = (lights.iter()).find(|(.., l)| l.unwrap_or_default().intersects(layers));
        let (light, towards) = light.map_or((Vec4::ZERO, Vec4::ZERO), |(colour, placed, _)| {
            let towards: Vec3 = placed.back().into();
            (Vec3::from(colour.0).extend(0.0), towards.extend(0.0))
        });
        let Some(now) = materials.get(&material.0).map(M::highlighted) else {
            continue;
        };
        let lit = Highlight {
            light,
            towards,
            ..now
        };
        if lit != now
            && let Some(mut material) = materials.get_mut(&material.0)
        {
            *material.highlight() = lit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lit::Lit;
    use bevy::ecs::system::RunSystemOnce;

    #[test]
    fn only_a_material_with_the_property_on_shines() {
        let material = |specular| nif::Material {
            controller: None,
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            specular,
            emissive: [0.0; 3],
            glossiness: 10.0,
            alpha: 1.0,
        };
        let (white, black) = (material([0.9; 3]), material([0.0; 3]));
        let (on, off) = (nif::Specular { flags: 1 }, nif::Specular { flags: 0 });
        let shines = Highlight::of(Some(&white), Some(&on)).expect("shines");
        assert_eq!(shines.material, Vec4::new(0.9, 0.9, 0.9, 10.0));
        assert_eq!(Highlight::of(Some(&white), Some(&off)), None);
        assert_eq!(Highlight::of(Some(&white), None), None);
        assert_eq!(Highlight::of(Some(&black), Some(&on)), None);
        assert_eq!(Highlight::of(None, Some(&on)), None);
    }

    #[test]
    fn what_shines_takes_the_light_where_its_seen() {
        let mut world = World::new();
        let mut materials = Assets::<LitMaterial>::default();
        let handles = [(); 2].map(|()| {
            materials.add(LitMaterial {
                base: default(),
                extension: Lit::default(),
            })
        });
        world.insert_resource(materials);
        let light = |colour: f32, to: Vec3| {
            let facing = Transform::default().looking_to(to, Vec3::Z);
            (SpecularColour([colour; 3]), GlobalTransform::from(facing))
        };
        world.spawn((light(1.0, Vec3::NEG_X), RenderLayers::layer(3)));
        let sun = world.spawn(light(0.25, Vec3::NEG_Y)).id();
        world.spawn((MeshMaterial3d(handles[0].clone()), Shines));
        let apart = (Shines, RenderLayers::layer(3));
        world.spawn((MeshMaterial3d(handles[1].clone()), apart));

        let lit = |world: &mut World| {
            world.run_system_once(shine::<LitMaterial>).unwrap();
            let materials = world.resource::<Assets<LitMaterial>>();
            handles.each_ref().map(|h| {
                let h = materials.get(h).unwrap().highlighted();
                (h.light.x, h.towards.truncate().round())
            })
        };
        assert_eq!(lit(&mut world), [(0.25, Vec3::Y), (1.0, Vec3::X)]);
        // As the sun changes, so does what's under it.
        world.entity_mut(sun).insert(SpecularColour([0.1; 3]));
        assert_eq!(lit(&mut world), [(0.1, Vec3::Y), (1.0, Vec3::X)]);
    }
}
