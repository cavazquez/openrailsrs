//! Near-field lamps placed on original compatible scenery installations.
use crate::world_instancing::{WorldInstanceBuffer, WorldInstanceData, WorldInstancedGroup};
use bevy::{
    camera::primitives::{Aabb, MeshAabb},
    prelude::*,
};
// Nominal output in lumens. Fade only the emitted light, not the route's
// hardware or the player's chosen water quality.
pub(crate) const LAMP_LUMENS: f32 = 4800.0;

#[derive(Resource, Default)]
pub struct StationLighting {
    lights: Vec<Entity>,
    last_clock: Option<f64>,
    pub candidates: usize,
    pub active: usize,
    last_origin: Vec3,
    last_eye: Option<Vec3>,
    last_night: bool,
    last_brightness: f32,
    last_parts: usize,
}
#[derive(Component)]
pub struct StationLamp;
impl StationLighting {
    pub fn report(&self) -> serde_json::Value {
        serde_json::json!({"candidates":self.candidates,"active":self.active,"light_budget":24,"volumetric_budget":4,"shadow_maps":false})
    }
}
pub fn compatible(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let native = name.rsplit('/').next().is_some_and(|n| {
        n.starts_with("doc_")
            && (n.contains("lamp") || n.contains("light"))
            && !n.contains("disc")
            && !n.contains("disk")
            && !n.contains("signal")
    });
    native
        || [
            "lamppost",
            "lamp_post",
            "platformlight",
            "platform_light",
            "platform_lamp",
            "streetlight",
            "street_light",
            "stationlamp",
        ]
        .iter()
        .any(|k| name.contains(k))
}
fn instance_model(group: Mat4, placement: &WorldInstanceData) -> Mat4 {
    group
        * Mat4::from_cols_array_2d(&[
            placement.col0,
            placement.col1,
            placement.col2,
            placement.col3,
        ])
}

fn collect_lamps(
    points: &mut Vec<Vec3>,
    eye: Vec3,
    transform: Mat4,
    bounds: &Aabb,
    vertices: Option<&bevy::mesh::VertexAttributeValues>,
) {
    let top =
        transform.transform_point3(Vec3::from(bounds.center) + Vec3::Y * bounds.half_extents.y);
    if top.distance_squared(eye) > 180_f32.powi(2) {
        return;
    }
    let mut positions = Vec::new();
    if let Some(bevy::mesh::VertexAttributeValues::Float32x3(vertices)) = vertices {
        for v in vertices {
            let point = transform.transform_point3(Vec3::from_array(*v));
            if point.y >= top.y - 0.3
                && point.distance_squared(eye) <= 180_f32.powi(2)
                && positions
                    .iter()
                    .all(|p: &Vec3| p.xz().distance_squared(point.xz()) >= 1.)
            {
                positions.push(point);
                if positions.len() >= 64 {
                    break;
                }
            }
        }
    }
    if positions.is_empty() {
        positions.push(top);
    }
    for top in positions {
        if let Some(p) = points
            .iter_mut()
            .find(|p| p.xz().distance_squared(top.xz()) < 1.)
        {
            if top.y > p.y {
                *p = top;
            }
        } else {
            points.push(top);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update(
    mut commands: Commands,
    live: Res<crate::live::LiveDrive>,
    sun: Option<Res<crate::route_lighting::RouteSunState>>,
    origin: Res<crate::floating_origin::FloatingOrigin>,
    mut state: ResMut<StationLighting>,
    camera: Query<&GlobalTransform, (With<Camera3d>, Without<crate::mirrors::MirrorCamera>)>,
    parts: Query<(
        &crate::world::WorldSceneryLod,
        &GlobalTransform,
        &Aabb,
        &Mesh3d,
        &InheritedVisibility,
    )>,
    groups: Query<(
        &WorldInstancedGroup,
        &GlobalTransform,
        &WorldInstanceBuffer,
        &Mesh3d,
        &InheritedVisibility,
    )>,
    mut lamps: Query<(&mut Transform, &mut PointLight, &mut Visibility), With<StationLamp>>,
    quality: Option<Res<crate::adaptive_graphics::AdaptiveGraphics>>,
    budget: Option<Res<crate::render_budget::RenderBudget>>,
    meshes: Res<Assets<Mesh>>,
) {
    let clock = live.session.time_s();
    let darkness = sun
        .as_ref()
        .map_or(0., |s| ((0.075 - s.direction.y) / 0.12).clamp(0., 1.));
    let brightness = darkness * darkness * (3. - 2. * darkness);
    let night = brightness > 0.001;
    let Ok(camera) = camera.single() else {
        return;
    };
    let eye = camera.translation();
    state.lights.retain(|e| lamps.get(*e).is_ok());
    let part_count = parts.iter().len() + groups.iter().len();
    if state.last_parts == part_count
        && state.last_clock.is_some_and(|t| (t - clock).abs() < 0.5)
        && state
            .last_eye
            .is_some_and(|p| p.distance_squared(eye) < 64.)
        && state.last_origin == origin.shift
        && state.last_night == night
        && (state.last_brightness - brightness).abs() < 0.01
    {
        return;
    }
    state.last_parts = part_count;
    state.last_clock = Some(clock);
    state.last_eye = Some(eye);
    state.last_origin = origin.shift;
    state.last_night = night;
    state.last_brightness = brightness;
    let mut points: Vec<Vec3> = Vec::new();
    for (part, tf, bounds, mesh, visible) in &parts {
        if !visible.get() || !compatible(&part.shape_path.to_string_lossy()) {
            continue;
        }
        let vertices = meshes
            .get(&mesh.0)
            .and_then(|m| m.attribute(Mesh::ATTRIBUTE_POSITION));
        collect_lamps(&mut points, eye, tf.to_matrix(), bounds, vertices);
    }
    for (group, tf, instances, mesh, visible) in &groups {
        if !visible.get() || !compatible(&group.shape_path.to_string_lossy()) {
            continue;
        }
        let Some(mesh) = meshes.get(&mesh.0) else {
            continue;
        };
        // The group's AABB covers the whole tile. Use the model bounds at
        // each placement, keeping the group's floating-origin transform.
        let Some(bounds) = mesh.get_aabb() else {
            continue;
        };
        let vertices = mesh.attribute(Mesh::ATTRIBUTE_POSITION);
        let model = tf.to_matrix();
        for placement in instances.iter() {
            collect_lamps(
                &mut points,
                eye,
                instance_model(model, placement),
                &bounds,
                vertices,
            );
        }
    }
    state.candidates = points.len();
    points.sort_by(|a, b| a.distance_squared(eye).total_cmp(&b.distance_squared(eye)));
    let limit = quality
        .as_ref()
        .map_or(24, |q| if q.level >= 2 { 8 } else { 24 });
    points.truncate(
        budget
            .as_ref()
            .map_or(limit, |b| limit.min(b.station_lights)),
    );
    for i in state.lights.len()..points.len() {
        let id = commands
            .spawn((
                StationLamp,
                Name::new(format!("station-lamp-{i}")),
                PointLight {
                    color: Color::srgb(1., 0.88, 0.68),
                    intensity: LAMP_LUMENS,
                    range: 18.,
                    radius: 0.12,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::IDENTITY,
                Visibility::Hidden,
            ))
            .id();
        state.lights.push(id);
        // Commands spawn after this system. Allow placement on the next
        // frame even if a screenshot or the player has paused the clock.
        state.last_clock = None;
    }
    for (i, e) in state.lights.iter().enumerate() {
        if night && i < 4 && i < points.len() {
            commands.entity(*e).insert(bevy::light::VolumetricLight);
        } else {
            commands.entity(*e).remove::<bevy::light::VolumetricLight>();
        }
        if let Ok((mut tf, mut lamp, mut visible)) = lamps.get_mut(*e) {
            if let Some(point) = points.get(i) {
                tf.translation = *point - Vec3::Y * 0.1;
                lamp.intensity = LAMP_LUMENS * brightness;
                *visible = if night {
                    Visibility::Visible
                } else {
                    Visibility::Hidden
                };
            } else {
                *visible = Visibility::Hidden;
            }
        }
    }
    state.active = if night { points.len() } else { 0 };
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_lamps_keep_their_own_positions_across_origin_shifts() {
        let bounds = Aabb::from_min_max(Vec3::ZERO, Vec3::Y * 5.);
        let eye = Vec3::ZERO;
        let group = Mat4::from_translation(Vec3::X * -500.);
        let mut points = Vec::new();
        for x in [511., 553., 553., 710.] {
            let placement = WorldInstanceData::from_transform(Transform::from_xyz(x, 1., -3.));
            collect_lamps(
                &mut points,
                eye,
                instance_model(group, &placement),
                &bounds,
                None,
            );
        }
        assert_eq!(points, [Vec3::new(11., 6., -3.), Vec3::new(53., 6., -3.)]);
    }

    #[test]
    fn source_matching_does_not_turn_signals_windows_or_trees_into_station_lamps() {
        assert!(compatible("Chiltern/platformLight.s"));
        for n in ["signal.s", "WINDOW.s", "forest.s", "office.s"] {
            assert!(!compatible(n));
        }
    }
}
