//! Resolve activity station records onto their original paired TDB platforms.

use std::collections::HashMap;

use openrailsrs_formats::{ActivityFile, TrItemKind, TrackDbFile, TrackNodeKind};
use openrailsrs_route::path::edge_path_ignoring_switches;
use openrailsrs_scenarios::model::{RouteSection, StopDef, SwitchDef, SwitchPositionDef};
use openrailsrs_track::{NodeKind, SwitchPosition, TrackGraph};

use crate::MstsError;

pub(crate) fn apply(
    activity: &ActivityFile,
    tdb: &TrackDbFile,
    graph: &TrackGraph,
    route: &mut RouteSection,
) -> Result<(), MstsError> {
    let mut graph = graph.clone();
    for switch in &route.switches {
        let position = match switch.position {
            SwitchPositionDef::Straight => SwitchPosition::Straight,
            SwitchPositionDef::Diverging => SwitchPosition::Diverging,
        };
        graph
            .set_switch(&switch.node, position)
            .map_err(|e| MstsError::msg(e.to_string()))?;
    }
    let mut edges = if let Some(leg) = route.legs.first() {
        Ok(leg.edges.clone())
    } else if route.waypoints.len() >= 2 {
        route
            .waypoints
            .windows(2)
            .try_fold(Vec::new(), |mut path, nodes| {
                path.extend(edge_path_ignoring_switches(&graph, &nodes[0], &nodes[1])?);
                Ok::<_, openrailsrs_route::RouteError>(path)
            })
    } else {
        edge_path_ignoring_switches(&graph, &route.start, &route.destination)
    }
    .map_err(|e| {
        MstsError::msg(format!(
            "Native timetable path {} to {} ({} waypoints, {} legs): {e}",
            route.start,
            route.destination,
            route.waypoints.len(),
            route.legs.len()
        ))
    })?;
    let items: HashMap<_, _> = tdb.items.iter().map(|item| (item.id, item)).collect();
    let mut hosts = HashMap::new();
    for node in &tdb.nodes {
        if let TrackNodeKind::Vector { item_ids, .. } = &node.kind {
            for id in item_ids {
                if hosts.insert(*id, node.id).is_some() {
                    return Err(MstsError::msg(format!(
                        "Ambiguous native platform host for item {id}"
                    )));
                }
            }
        }
    }
    let mut stops = Vec::new();
    let mut boarded = 0u32;
    let mut previous_chainage = -1.0;
    let start_chainage = route.start_offset_m.unwrap_or(0.0);
    for (index, record) in activity.player_stops.iter().enumerate() {
        let id = record.platform_start_id;
        let Some(item) = items.get(&id) else {
            eprintln!(
                "Native activity warning: PlatformStartID {id} is absent; omitted as in OR 1.6.1"
            );
            continue;
        };
        let TrItemKind::Platform {
            pair_id,
            station,
            name,
            passengers_waiting,
        } = &item.kind
        else {
            // OR Activity.cs logs and skips obsolete references. Do not guess
            // a neighbouring platform or rewrite the author's timetable.
            eprintln!(
                "Native activity warning: PlatformStartID {id} is not a platform; omitted as in OR 1.6.1"
            );
            continue;
        };
        let pair = items
            .get(pair_id)
            .ok_or_else(|| MstsError::msg(format!("Missing native platform pair {pair_id}")))?;
        let Some(host) = hosts.get(&id) else {
            return Err(MstsError::msg(format!(
                "Native platform {id} has no host vector"
            )));
        };
        if !matches!(&pair.kind, TrItemKind::Platform { pair_id: back, station: other, name: other_name, .. }
            if *back == id && station == other && name == other_name)
            || station.is_empty()
            || hosts.get(pair_id) != Some(host)
        {
            return Err(MstsError::msg(format!(
                "Invalid native platform pair {id}/{pair_id}"
            )));
        }
        let forward = format!("e{host}");
        let reverse = format!("e{host}_r");
        if !edges
            .iter()
            .any(|edge| edge == &forward || edge == &reverse)
        {
            // A PAT ending inside a long station vector can snap to its near
            // junction. Extend only that final, directly adjacent native vector,
            // never find an unrelated path to a timetable station.
            let candidate = [&forward, &reverse]
                .into_iter()
                .filter_map(|id| graph.edge(id))
                .find(|edge| edge.from.0 == route.destination);
            let Some(edge) = candidate.filter(|_| index + 1 == activity.player_stops.len()) else {
                return Err(MstsError::msg(format!(
                    "Native station {station} is outside the player path"
                )));
            };
            let before: f64 = edges
                .iter()
                .filter_map(|id| graph.edge(id))
                .map(|edge| edge.length_m)
                .sum();
            let position = if edge.id.0.ends_with("_r") {
                edge.length_m - item.distance_m.min(pair.distance_m)
            } else {
                item.distance_m.max(pair.distance_m)
            };
            if (before + position - record.distance_down_path_m).abs() > 12.0 {
                return Err(MstsError::msg(format!(
                    "Native station {station} does not match the PAT distance"
                )));
            }
            if route.waypoints.is_empty() {
                route.waypoints.push(route.start.clone());
                for id in &edges {
                    route.waypoints.push(graph.edge(id).unwrap().to.0.clone());
                }
            }
            route.destination.clone_from(&edge.to.0);
            route.waypoints.push(edge.to.0.clone());
            edges.push(edge.id.0.clone());
        }
        let edge_index = edges
            .iter()
            .position(|edge| edge == &forward || edge == &reverse)
            .unwrap();
        let edge = graph.edge(&edges[edge_index]).unwrap();
        if [item.distance_m, pair.distance_m]
            .iter()
            .any(|distance| !distance.is_finite() || *distance < 0.0 || *distance > edge.length_m)
        {
            return Err(MstsError::msg(format!(
                "Native platform {id} lies outside its track vector"
            )));
        }
        let before: f64 = edges[..edge_index]
            .iter()
            .filter_map(|id| graph.edge(id))
            .map(|edge| edge.length_m)
            .sum();
        let (entry, exit) = if edge.id.0.ends_with("_r") {
            (
                edge.length_m - item.distance_m.max(pair.distance_m),
                edge.length_m - item.distance_m.min(pair.distance_m),
            )
        } else {
            (
                item.distance_m.min(pair.distance_m),
                item.distance_m.max(pair.distance_m),
            )
        };
        let mut chainage = before + exit;
        // Native activities may begin with boarding already in progress. Keep
        // that exact parked head while it is inside the original platform.
        if index == 0
            && record.arrival_time_s <= activity.start_time_s
            && start_chainage >= before + entry
            && start_chainage <= chainage
        {
            chainage = start_chainage;
        }
        if chainage <= previous_chainage || chainage < start_chainage {
            return Err(MstsError::msg(format!(
                "Native station {station} is out of player path order"
            )));
        }
        let arrive_s = elapsed_time(record.arrival_time_s, activity.start_time_s);
        let mut depart_s = elapsed_time(record.departure_time_s, activity.start_time_s);
        if depart_s < arrive_s {
            depart_s += 86400.0;
        }
        let terminal = index + 1 == activity.player_stops.len() && edge.to.0 == route.destination;
        let passengers_on = if terminal { 0 } else { *passengers_waiting };
        stops.push(StopDef {
            node: edge.to.0.clone(),
            name: Some(station.clone()),
            offset_m: chainage - before - edge.length_m,
            arrive_s,
            depart_s,
            dwell_s: depart_s - arrive_s,
            passengers_on,
            passengers_off: if terminal { boarded } else { 0 },
        });
        boarded = boarded.saturating_add(passengers_on);
        previous_chainage = chainage;
    }
    // Native TrackPDP world coordinates define this corridor. Align both
    // facing and trailing traversals to it instead of an unrelated BFS route.
    for pair in edges.windows(2) {
        let incoming = graph.edge(&pair[0]).unwrap();
        let Some(node) = graph.node(&incoming.to.0) else {
            continue;
        };
        let NodeKind::Switch {
            stem_edge,
            diverging_edge,
        } = &node.kind
        else {
            continue;
        };
        let reverse = if let Some(base) = pair[0].strip_suffix("_r") {
            base.to_owned()
        } else {
            format!("{}_r", pair[0])
        };
        let position = if pair[1] == stem_edge.0 || reverse == stem_edge.0 {
            SwitchPositionDef::Straight
        } else if pair[1] == diverging_edge.0 || reverse == diverging_edge.0 {
            SwitchPositionDef::Diverging
        } else {
            return Err(MstsError::msg(format!(
                "Native path has no connected branch at {}",
                node.id.0
            )));
        };
        route.switches.retain(|switch| switch.node != node.id.0);
        route.switches.push(SwitchDef {
            node: node.id.0.clone(),
            position,
        });
    }
    route.stops = stops;
    Ok(())
}

fn elapsed_time(time: f64, start: f64) -> f64 {
    let delta = time - start;
    if delta < -43200.0 {
        delta + 86400.0
    } else {
        delta.max(0.0)
    }
}

/// Resolve repeated visits in itinerary order, retaining each native platform.
pub(crate) fn apply_legs(
    activity: &ActivityFile,
    tdb: &TrackDbFile,
    graph: &TrackGraph,
    route: &mut RouteSection,
) -> Result<(), MstsError> {
    apply_legs_with_policy(activity, tdb, graph, route, false)
}

/// OR Train.BuildStationList repairs signed TRF clocks and logs stations which
/// no longer occur on an AI subpath. The train and its original PAT are retained.
pub(crate) fn apply_traffic(
    activity: &ActivityFile,
    tdb: &TrackDbFile,
    graph: &TrackGraph,
    route: &mut RouteSection,
) -> Result<(), MstsError> {
    let mut traffic = activity.clone();
    for record in &mut traffic.player_stops {
        if record.arrival_time_s < 0. {
            record.arrival_time_s = if record.departure_time_s < 0. {
                traffic.start_time_s
            } else {
                record.departure_time_s.min(traffic.start_time_s)
            };
        }
        if record.departure_time_s < 0. {
            record.departure_time_s = record.arrival_time_s.max(traffic.start_time_s);
        }
    }
    if route.legs.is_empty() {
        apply(&traffic, tdb, graph, route)
    } else {
        apply_legs_with_policy(&traffic, tdb, graph, route, true)
    }
}

fn apply_legs_with_policy(
    activity: &ActivityFile,
    tdb: &TrackDbFile,
    graph: &TrackGraph,
    route: &mut RouteSection,
    skip_unmatched: bool,
) -> Result<(), MstsError> {
    let mut previous = -1.0;
    let mut boarded = 0u32;
    for record in &activity.player_stops {
        if !tdb.items.iter().any(|i| {
            i.id == record.platform_start_id && matches!(i.kind, TrItemKind::Platform { .. })
        }) {
            eprintln!(
                "Native activity warning: obsolete PlatformStartID {}; omitted as in OR 1.6.1",
                record.platform_start_id
            );
            continue;
        }
        let mut prefix = 0.0;
        let mut candidates = Vec::new();
        for (index, leg) in route.legs.iter().enumerate() {
            let mut sub = route.clone();
            sub.legs = vec![leg.clone()];
            sub.start = leg.start.clone();
            sub.destination = leg.destination.clone();
            sub.start_offset_m = Some(leg.start_offset_m);
            sub.switches = leg.switches.clone();
            sub.waypoints.clear();
            sub.stops.clear();
            let mut one = activity.clone();
            one.player_stops = vec![record.clone()];
            if apply(&one, tdb, graph, &mut sub).is_ok()
                && let Some(stop) = sub.stops.first()
            {
                let mut distance = 0.0;
                for id in &leg.edges {
                    let edge = graph.edge(id).unwrap();
                    distance += edge.length_m;
                    if edge.to.0 == stop.node {
                        break;
                    }
                }
                distance += stop.offset_m;
                let global = prefix + distance - leg.start_offset_m;
                if global > previous + 0.01
                    && distance >= leg.start_offset_m - 0.01
                    && distance <= leg.end_chainage_m + 0.01
                {
                    candidates.push((global, index, stop.clone()));
                }
            }
            prefix += leg.end_chainage_m - leg.start_offset_m;
        }
        let candidate = candidates.into_iter().min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((distance, index, mut stop)) = candidate else {
            let message = format!(
                "Native platform {} is outside the ordered operational PAT",
                record.platform_start_id
            );
            if skip_unmatched {
                eprintln!(
                    "Native traffic warning: {message}; station omitted as in OR 1.6.1 Train.BuildStationList"
                );
                continue;
            }
            return Err(MstsError::msg(message));
        };
        let terminal =
            index + 1 == route.legs.len() && record == activity.player_stops.last().unwrap();
        if terminal {
            stop.passengers_off = boarded;
            stop.passengers_on = 0;
        } else {
            stop.passengers_off = 0;
            stop.passengers_on = tdb
                .items
                .iter()
                .find(|item| item.id == record.platform_start_id)
                .and_then(|item| {
                    if let TrItemKind::Platform {
                        passengers_waiting, ..
                    } = item.kind
                    {
                        Some(passengers_waiting)
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            boarded = boarded.saturating_add(stop.passengers_on);
        }
        route.legs[index].stops.push(stop);
        previous = distance;
    }
    route.stops = route.legs[0].stops.clone();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midnight_and_initial_boarding_use_activity_clock() {
        assert_eq!(elapsed_time(60.0, 86340.0), 120.0);
        assert_eq!(elapsed_time(33420.0, 34140.0), 0.0);
        assert_eq!(elapsed_time(34200.0, 34140.0), 60.0);
    }
}
