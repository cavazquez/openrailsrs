//! Shared train and infrastructure checks for the catalogue, picker and launch.
use openrailsrs_core::electrification::{ElectricPickup, ElectricSupply};
use openrailsrs_formats::{RouteFile, resolve_path_case_insensitive};
use openrailsrs_train::ConsistAudit;
use std::path::Path;

#[derive(Clone, Debug)]
pub(crate) struct RailwayInfo {
    pub clearance: Option<crate::clearance::InfrastructureEnvelope>,
    pub gauge_m: f64,
    pub supply: ElectricSupply,
    pub section_supplies: Vec<ElectricSupply>,
    pub missing: Vec<String>,
}
#[derive(Default, Debug)]
pub(crate) struct Availability {
    pub reasons: Vec<String>,
    pub warnings: Vec<String>,
}
impl Availability {
    pub fn can_run(&self) -> bool {
        self.reasons.is_empty()
    }
    pub fn group(&self) -> usize {
        usize::from(!self.can_run())
    }
}

pub(crate) fn route_status(
    audit: &ConsistAudit,
    rail: &RailwayInfo,
    pickups: &[openrailsrs_core::electrification::ElectricPickupOverride],
) -> Availability {
    let mut status = Availability::default();
    if let crate::clearance::Assessment::Incompatible(message) =
        crate::clearance::compare(audit, rail.clearance.as_ref())
    {
        status.reasons.push(message);
    }
    for vehicle in &audit.compatibility {
        if let Some(gauge) = vehicle.declared.curve.track_gauge_m
            && gauge.is_finite()
            && gauge > 0.
            && rail.gauge_m.is_finite()
            && rail.gauge_m > 0.
            && (gauge - rail.gauge_m).abs() > 0.025
        {
            status.reasons.push(format!(
                "Trocha incompatible: coche {} de {:.0} mm · vía de {:.0} mm",
                vehicle.vehicle,
                gauge * 1000.,
                rail.gauge_m * 1000.
            ));
            break;
        }
    }
    if rail.gauge_m <= 0.
        || !rail.gauge_m.is_finite()
        || audit.compatibility.len() != audit.vehicles
        || audit.compatibility.iter().any(|v| {
            v.declared
                .curve
                .track_gauge_m
                .is_none_or(|g| !g.is_finite() || g <= 0.)
        })
    {
        status
            .warnings
            .push("Trocha: faltan datos para confirmar la compatibilidad".into());
    }
    let engines: Vec<_> = audit
        .compatibility
        .iter()
        .filter(|v| v.declared.engine_type.is_some())
        .collect();
    // A mixed diesel/electric formation can move using its independent engines.
    // Never classify absent engine metadata as an electric-only formation.
    if !engines.is_empty()
        && engines.len() == audit.powered_vehicles
        && engines.iter().all(|v| v.declared.electric.is_some())
    {
        let supplies: Vec<_> = std::iter::once(&rail.supply)
            .chain(&rail.section_supplies)
            .collect();
        let pickup = |v: &openrailsrs_train::consist_audit::VehicleCompatibility| {
            pickups
                .iter()
                // Audit reports number cars from one; scenario overrides use
                // zero-based positions in the complete formation.
                .find(|p| p.vehicle.checked_add(1) == Some(v.vehicle))
                .map_or(v.declared.electric.as_ref().unwrap().pickup, |p| p.kind)
        };
        let matches = engines.iter().any(|v| {
            let engine = v.declared.electric.as_ref().unwrap();
            supplies.iter().any(|s| {
                s.kind == pickup(v)
                    && s.voltage_v.is_finite()
                    && s.voltage_v >= engine.minimum_voltage_v
                    && engine
                        .maximum_voltage_v
                        .is_none_or(|max| s.voltage_v <= max)
            })
        });
        let unknown_voltage = engines.iter().any(|v| {
            supplies
                .iter()
                .any(|s| s.kind == pickup(v) && (!s.voltage_v.is_finite() || s.voltage_v <= 0.))
        });
        if !matches && unknown_voltage {
            status.warnings.insert(
                0,
                "Alimentación: la ruta no declara una tensión comprobable".into(),
            );
        } else if !matches {
            status.reasons.push(format!(
                "Tren eléctrico sin alimentación compatible · ruta: {}",
                rail.supply.kind.label()
            ));
        } else if rail.supply.kind == ElectricPickup::None {
            status.warnings.insert(0, "Alimentación eléctrica sólo en algunos tramos; hay que gestionar los tramos sin corriente".into());
        }
    }
    status
}

pub(crate) fn railway_info(root: &Path, source: Option<&Path>) -> RailwayInfo {
    let native = RouteFile::from_route_dir(root).ok();
    let mut railway = RailwayInfo {
        clearance: crate::clearance::load(root),
        gauge_m: native.as_ref().map_or(0., |n| f64::from(n.cant.gauge_m)),
        supply: ElectricSupply {
            kind: if native.as_ref().is_some_and(|n| n.overhead_wire.electrified) {
                ElectricPickup::Overhead
            } else {
                ElectricPickup::None
            },
            voltage_v: if native.as_ref().is_some_and(|n| n.overhead_wire.electrified) {
                native.as_ref().map_or(0., |n| n.max_line_voltage_v)
            } else {
                0.0
            },
        },
        section_supplies: vec![],
        missing: vec![],
    };
    if let Some(scenario) = source.and_then(|p| openrailsrs_scenarios::load_scenario(p).ok())
        && let Some(supply) = scenario.route.electric_supply
    {
        railway.supply = supply.supply;
        railway.section_supplies = supply.sections.into_iter().map(|s| s.supply).collect();
    }
    for folder in ["WORLD", "TILES", "PATHS"]
        .into_iter()
        .filter(|_| native.is_some())
    {
        if !resolve_path_case_insensitive(&root.join(folder)).is_some_and(|p| p.is_dir()) {
            railway.missing.push(format!("Falta la carpeta {folder}"));
        }
    }
    railway
}
