//! The order what blends is drawn in on the map: far to near by each
//! thing's own origin
//! ([models](../../../docs/spec/models.toml#sort-point)), where Bevy goes
//! by the middle of its bounds. In a view of its own a model is sorted by
//! those ([models](../../../docs/spec/models.toml#view-sort-point)).

use bevy::camera::visibility::RenderLayers;
use bevy::core_pipeline::core_3d::{Transparent3d, TransparentSortingInfo3d};
use bevy::math::Affine3A;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_phase::{SortedRenderPhase, ViewRangefinder3d, ViewSortedRenderPhases};
use bevy::render::sync_world::MainEntity;
use bevy::render::view::{ExtractedView, RetainedViewEntity};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};

/// How many slices the depth a camera sees is cut into.
const SLICES: f32 = 1024.0;

/// The depth a camera sees, which what blends is sorted by slices of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Slices {
    near: f32,
    far: f32,
}

impl Slices {
    /// `None` for a camera that doesn't see in perspective.
    pub(crate) fn of(projection: &Projection) -> Option<Slices> {
        match projection {
            Projection::Perspective(p) => Some(Slices {
                near: p.near,
                far: p.far,
            }),
            _ => None,
        }
    }

    /// The depth all that's in the same slice as `depth` is sorted at:
    /// anything out of sight is in the slice at that end.
    pub(crate) fn sorted_at(self, depth: f32) -> f32 {
        let deep = (self.far - self.near) / SLICES;
        let slice = ((depth - self.near) / deep).floor();
        self.near + slice.clamp(0.0, SLICES - 1.0) * deep
    }
}

/// On a mesh that blends: its shape's own origin, in the mesh's space.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Origin(pub Vec3);

/// What [`sort`] needs of the main world.
#[derive(Resource, Default)]
struct Sorted {
    /// Where the origin of each mesh in sight that blends is in the world.
    origins: HashMap<MainEntity, Vec3>,
    /// The cameras that see the map.
    cameras: HashMap<MainEntity, Slices>,
}

/// Where each mesh came in the order each view last drew them in.
#[derive(Resource, Default)]
struct Order(HashMap<RetainedViewEntity, HashMap<MainEntity, usize>>);

pub(crate) fn plugin(app: &mut App) {
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render
            .init_resource::<Sorted>()
            .init_resource::<Order>()
            .add_systems(ExtractSchedule, extract)
            .add_systems(
                Render,
                (
                    // Before Bevy puts them in order.
                    sort.after(RenderSystems::Queue)
                        .before(RenderSystems::PhaseSort),
                    remember.after(RenderSystems::PhaseSort),
                ),
            );
    }
}

type Meshes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Origin,
        &'static GlobalTransform,
        &'static ViewVisibility,
        Option<&'static RenderLayers>,
    ),
>;
type Cameras<'w, 's> =
    Query<'w, 's, (Entity, &'static Projection, Option<&'static RenderLayers>), With<Camera3d>>;

fn extract(mut sorted: ResMut<Sorted>, meshes: Extract<Meshes>, cameras: Extract<Cameras>) {
    let on_map = |layers: Option<&RenderLayers>| {
        layers.is_none_or(|l| l.intersects(&RenderLayers::default()))
    };
    let Sorted {
        origins,
        cameras: seeing,
    } = &mut *sorted;
    origins.clear();
    origins.extend(
        (meshes.iter())
            .filter(|(_, _, _, seen, layers)| seen.get() && on_map(*layers))
            .map(|(e, origin, placed, ..)| (e.into(), placed.transform_point(origin.0))),
    );
    seeing.clear();
    seeing.extend(
        (cameras.iter())
            .filter(|(_, _, layers)| on_map(*layers))
            .filter_map(|(e, projection, _)| Some((e.into(), Slices::of(projection)?))),
    );
}

fn sort(
    (sorted, order): (Res<Sorted>, Res<Order>),
    views: Query<&ExtractedView>,
    mut phases: ResMut<ViewSortedRenderPhases<Transparent3d>>,
) {
    for view in &views {
        let seen = view.retained_view_entity;
        let Some(&slices) = sorted.cameras.get(&seen.main_entity) else {
            continue;
        };
        let Some(phase) = phases.get_mut(&seen) else {
            continue;
        };
        if let Some(last) = order.0.get(&seen) {
            as_last_drawn(phase, last);
        }
        let eye = view.world_from_view.affine();
        by_origin(phase, &sorted.origins, eye, slices);
    }
}

/// Puts `phase` back in the order it was `last` drawn in, new meshes last:
/// taking one out moves another into its place, so those level with each
/// other would swap.
fn as_last_drawn(phase: &mut SortedRenderPhase<Transparent3d>, last: &HashMap<MainEntity, usize>) {
    let came = |e: &MainEntity| last.get(e).copied().unwrap_or(usize::MAX);
    phase.items.sort_by_key(|(_, e), _| came(e));
}

/// Keeps the order each view's meshes are drawn in, for [`sort`].
fn remember(phases: Res<ViewSortedRenderPhases<Transparent3d>>, mut order: ResMut<Order>) {
    order.0.retain(|view, _| phases.contains_key(view));
    for (view, phase) in phases.iter() {
        let last = order.0.entry(*view).or_default();
        last.clear();
        last.extend(phase.items.keys().enumerate().map(|(i, (_, e))| (*e, i)));
    }
}

/// Has Bevy sort each mesh in `phase` at the depth its origin's slice is
/// from `eye`, leaving those in the same slice in the order they were in.
fn by_origin(
    phase: &mut SortedRenderPhase<Transparent3d>,
    origins: &HashMap<MainEntity, Vec3>,
    eye: Affine3A,
    slices: Slices,
) {
    let finder = ViewRangefinder3d::from_world_from_view(&eye);
    for item in phase.items.values_mut() {
        let Some(origin) = origins.get(&item.entity.1) else {
            continue;
        };
        item.sorting_info = TransparentSortingInfo3d::Sorted {
            // The same for all, so that those in one slice come out exactly
            // level, however the distance is rounded.
            mesh_center: eye.translation.into(),
            depth_bias: -slices.sorted_at(-finder.distance(origin)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::render::render_phase::{DrawFunctionId, PhaseItemExtraIndex};
    use bevy::render::render_resource::CachedRenderPipelineId;

    #[test]
    fn meshes_sort_by_their_origins_not_their_middles() {
        let mut world = World::new();
        let mut phase = SortedRenderPhase::default();
        let mut origins = HashMap::default();
        // Each one's middle, then its own origin, by how deep they are.
        let meshes = [(50.0, 20.1), (10.0, 90.0), (30.0, 20.4)].map(|(middle, origin)| {
            let entity = MainEntity::from(world.spawn_empty().id());
            origins.insert(entity, Vec3::new(400.0, 0.0, 100.0 - origin));
            phase.add_retained(Transparent3d {
                sorting_info: TransparentSortingInfo3d::Sorted {
                    mesh_center: Vec3::new(400.0, 0.0, 100.0 - middle),
                    depth_bias: 0.0,
                },
                distance: 0.0,
                pipeline: CachedRenderPipelineId::INVALID,
                entity: (Entity::PLACEHOLDER, entity),
                draw_function: DrawFunctionId(0),
                batch_range: 0..1,
                extra_index: PhaseItemExtraIndex::None,
                indexed: true,
            });
            entity
        });
        let eye = Affine3A::from_translation(Vec3::new(400.0, 0.0, 100.0));
        let slices = Slices {
            near: 1.0,
            far: 513.0,
        };
        by_origin(&mut phase, &origins, eye, slices);
        let finder = ViewRangefinder3d::from_world_from_view(&eye);
        for item in phase.items.values_mut() {
            item.distance = item.sorting_info.sort_distance(&finder);
        }
        phase.sort();
        let order: Vec<MainEntity> = phase.items.values().map(|i| i.entity.1).collect();
        // The other two are in one slice, so stay as they were.
        assert_eq!(order, [meshes[1], meshes[0], meshes[2]]);

        // Taking the first out and putting it back moves the last into its
        // place, but not once they're as they were last drawn.
        let last = order.iter().copied().zip(0..).collect();
        let key = (Entity::PLACEHOLDER, meshes[1]);
        let item = phase.items.swap_remove(&key).unwrap();
        phase.add_retained(item);
        assert_eq!(phase.items.get_index(0).unwrap().0.1, meshes[2]);
        as_last_drawn(&mut phase, &last);
        let again: Vec<MainEntity> = phase.items.keys().map(|k| k.1).collect();
        assert_eq!(again, order);
    }

    #[test]
    fn depths_in_the_same_slice_sort_level() {
        let slices = Slices {
            near: 1.0,
            far: 513.0,
        };
        // Slices are half a unit deep.
        let at = |depth| slices.sorted_at(depth);
        assert_eq!(at(20.1), at(20.4));
        assert!(at(20.4) < at(20.6));
        // Out of sight, either way.
        assert_eq!(at(-300.0), at(1.2));
        assert_eq!(at(9000.0), at(512.9));
    }
}
