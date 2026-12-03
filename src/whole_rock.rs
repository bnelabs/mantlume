//! Sample a fixed-bulk, reference-computed metamorphic equilibrium grid.

use crate::data::Body;
use crate::experiment::{field, fields, label, number, observations};
use crate::json::{self, Value};
use crate::metamorphic;
use crate::packs::Pack;
use std::sync::OnceLock;

pub(crate) const FORMAT: &str = "mantlume-whole-rock-path/1";
pub(crate) const RESULT_FORMAT: &str = "mantlume-whole-rock-path-result/1";
pub(crate) const EXAMPLE: &str = include_str!("../examples/glen-roy-whole-rock-path.json");
const MAGIC: &[u8] = b"MTLPT001\n";
const MAGIC_VOLUME: &[u8] = b"MTLPT002\n";
const COMPONENT_COUNT: usize = 11;
const ENTRY: usize = 1 + 4 * COMPONENT_COUNT;
const BALANCE_TOLERANCE: f64 = 2e-6;

pub(crate) struct Axis {
    pub(crate) start: f64,
    pub(crate) step: f64,
    pub(crate) count: usize,
}

impl Axis {
    pub(crate) fn read(input: &Value) -> Result<Self, String> {
        let count = number(input, "count")?;
        let step = number(input, "step")?;
        if !(1.0..=1024.0).contains(&count) || count.fract() != 0.0 || step <= 0.0 {
            return Err("Invalid equilibrium grid axis.".into());
        }
        let axis = Self {
            start: number(input, "start")?,
            step,
            count: count as usize,
        };
        let end = axis.point(axis.count - 1);
        if !end.is_finite() || (1..axis.count).any(|i| axis.point(i - 1) >= axis.point(i)) {
            return Err("Equilibrium grid coordinates must be finite and distinct.".into());
        }
        Ok(axis)
    }

    fn point(&self, index: usize) -> f64 {
        self.start + index as f64 * self.step
    }

    fn locate(&self, point: f64) -> Option<(usize, f64)> {
        let limit = (self.count - 1) as f64;
        let coordinate = (point - self.start) / self.step;
        if !(-1e-8..=limit + 1e-8).contains(&coordinate) {
            return None;
        }
        if self.count == 1 {
            return Some((0, 0.0));
        }
        let snapped = coordinate.round();
        let coordinate = if (coordinate - snapped).abs() <= 1e-8 {
            snapped
        } else {
            coordinate
        };
        let left = (coordinate.floor() as usize).min(self.count - 2);
        Some((left, coordinate - left as f64))
    }
}

#[derive(Clone)]
struct Phase {
    id: usize,
    components: [f64; COMPONENT_COUNT],
    volume_cm3_per_kg: Option<f64>,
}

struct Support {
    axial_indices: [usize; 2],
    weight: f64,
    phases: Vec<Phase>,
}

struct Equilibrium {
    mode: &'static str,
    phases: Option<Vec<Phase>>,
    support: Value,
}

pub(crate) struct Grid {
    pub(crate) manifest: Value,
    pressure: Axis,
    temperature: Axis,
    oxides: [String; COMPONENT_COUNT],
    fractions: [f64; COMPONENT_COUNT],
    names: Vec<String>,
    offsets: Vec<usize>,
    data: Box<[u8]>,
    has_volumes: bool,
}

impl Grid {
    pub(crate) fn load_reference<'a>(
        cache: &'a OnceLock<Self>,
        manifest: &crate::reference_data::Asset,
        table: &crate::reference_data::Asset,
    ) -> Result<&'a Self, String> {
        if let Some(grid) = cache.get() {
            return Ok(grid);
        }
        let grid = Self::read(&manifest.text()?, &table.read()?)?;
        Ok(cache.get_or_init(|| grid))
    }

    pub(crate) fn read(manifest: &str, table: &[u8]) -> Result<Self, String> {
        let manifest = json::parse(manifest)?;
        let grid = field(&manifest, "grid")?;
        let pressure = Axis::read(field(grid, "pressure_gpa")?)?;
        let temperature = Axis::read(field(grid, "temperature_c")?)?;
        let names = crate::experiment::list(
            field(field(&manifest, "engine")?, "components")?,
            "equilibrium components",
            COMPONENT_COUNT,
            COMPONENT_COUNT,
        )?;
        let mut oxides = std::array::from_fn(|_| String::new());
        for (key, value) in oxides.iter_mut().zip(names) {
            *key = value
                .text()
                .ok_or("Invalid equilibrium component index.")?
                .to_owned();
        }
        let fractions = bulk_fractions(&manifest, &oxides)?;
        let invalid = "Invalid bundled whole-rock grid.";
        let has_volumes = table.starts_with(MAGIC_VOLUME);
        let entry = ENTRY + 4 * usize::from(has_volumes);
        let payload = table
            .strip_prefix(if has_volumes { MAGIC_VOLUME } else { MAGIC })
            .ok_or(invalid)?;
        let (&size, mut payload) = payload.split_first().ok_or(invalid)?;
        let mut names: Vec<String> = Vec::with_capacity(usize::from(size));
        for _ in 0..size {
            let (&length, remainder) = payload.split_first().ok_or(invalid)?;
            let (code, next) = remainder
                .split_at_checked(usize::from(length))
                .ok_or(invalid)?;
            let code = std::str::from_utf8(code).map_err(|_| invalid)?;
            if code.is_empty()
                || names
                    .last()
                    .is_some_and(|previous| previous.as_str() >= code)
            {
                return Err(invalid.into());
            }
            names.push(code.to_owned());
            payload = next;
        }
        let (index, data) = payload
            .split_at_checked(4 * (pressure.count * temperature.count + 1))
            .ok_or(invalid)?;
        let offsets: Vec<_> = index
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| u32::from_le_bytes(*bytes) as usize)
            .collect();
        if offsets.first() != Some(&0)
            || offsets.last() != Some(&data.len())
            || offsets
                .windows(2)
                .any(|row| row[1] <= row[0] || (row[1] - row[0]) % entry != 0)
        {
            return Err(invalid.into());
        }
        Ok(Self {
            manifest,
            pressure,
            temperature,
            oxides,
            fractions,
            names,
            offsets,
            data: data.into(),
            has_volumes,
        })
    }

    fn node(&self, pressure: usize, temperature: usize) -> Result<Vec<Phase>, String> {
        let index = temperature * self.pressure.count + pressure;
        let raw = &self.data[self.offsets[index]..self.offsets[index + 1]];
        let entry = ENTRY + 4 * usize::from(self.has_volumes);
        let mut phases = Vec::with_capacity(raw.len() / entry);
        for row in raw.chunks_exact(entry) {
            let id = usize::from(row[0]);
            let mut components = [0.0; COMPONENT_COUNT];
            for (mass, bytes) in components.iter_mut().zip(row[1..ENTRY].as_chunks::<4>().0) {
                *mass = f64::from(f32::from_le_bytes(*bytes));
            }
            let volume_cm3_per_kg = row[ENTRY..]
                .as_chunks::<4>()
                .0
                .first()
                .map(|bytes| f64::from(f32::from_le_bytes(*bytes)));
            if id >= self.names.len()
                || phases.last().is_some_and(|last: &Phase| id <= last.id)
                || components.iter().any(|mass| !mass.is_finite())
                || components.iter().sum::<f64>() <= 0.0
                || volume_cm3_per_kg.is_some_and(|value| !value.is_finite() || value <= 0.0)
            {
                return Err("Invalid phase at a whole-rock reference grid point.".into());
            }
            phases.push(Phase {
                id,
                components,
                volume_cm3_per_kg,
            });
        }
        if self.residual(&phases) > BALANCE_TOLERANCE {
            return Err("The whole-rock reference grid point fails the bulk oxide balance.".into());
        }
        Ok(phases)
    }

    fn residual(&self, phases: &[Phase]) -> f64 {
        self.fractions
            .iter()
            .enumerate()
            .map(|(index, total)| {
                let actual: f64 = phases.iter().map(|phase| phase.components[index]).sum();
                (actual - total).abs()
            })
            .fold(0.0, f64::max)
    }

    fn sample(&self, p: f64, t: f64) -> Result<Equilibrium, String> {
        let (Some((ip, x)), Some((it, y))) = (self.pressure.locate(p), self.temperature.locate(t))
        else {
            return Err(format!(
                "{p:.4} GPa and {t:.2} °C are outside this bulk grid. Use {:.2}–{:.2} GPa and {:.0}–{:.0} °C.",
                self.pressure.start,
                self.pressure.point(self.pressure.count - 1),
                self.temperature.start,
                self.temperature.point(self.temperature.count - 1),
            ));
        };
        let mut support = Vec::with_capacity(4);
        for (dp, dx) in [x, 1.0 - x].into_iter().enumerate() {
            for (dt, dy) in [y, 1.0 - y].into_iter().enumerate() {
                let weight = (1.0 - dx) * (1.0 - dy);
                if weight > 0.0 {
                    support.push(Support {
                        axial_indices: [ip + dp, it + dt],
                        weight,
                        phases: self.node(ip + dp, it + dt)?,
                    });
                }
            }
        }
        let first = &support[0];
        let same = support.iter().all(|corner| {
            corner
                .phases
                .iter()
                .map(|phase| phase.id)
                .eq(first.phases.iter().map(|phase| phase.id))
        });
        let (mode, phases) = if support.len() == 1 {
            ("reference-node", Some(first.phases.clone()))
        } else if !same {
            ("phase-boundary", None)
        } else {
            let mut phases: Vec<_> = first
                .phases
                .iter()
                .map(|phase| Phase {
                    id: phase.id,
                    components: [0.0; COMPONENT_COUNT],
                    volume_cm3_per_kg: self.has_volumes.then_some(0.0),
                })
                .collect();
            for corner in &support {
                for (target, source) in phases.iter_mut().zip(&corner.phases) {
                    for (total, mass) in target.components.iter_mut().zip(source.components) {
                        *total += corner.weight * mass;
                    }
                    if let (Some(total), Some(volume)) =
                        (&mut target.volume_cm3_per_kg, source.volume_cm3_per_kg)
                    {
                        *total += corner.weight * volume;
                    }
                }
            }
            ("interpolated", Some(phases))
        };
        let support = Value::Array(
            support
                .iter()
                .map(|corner| {
                    let [p, t] = corner.axial_indices;
                    Value::object([
                        ("pressure_gpa", self.pressure.point(p).into()),
                        ("temperature_c", self.temperature.point(t).into()),
                        (
                            "weight",
                            if same {
                                corner.weight.into()
                            } else {
                                Value::Null
                            },
                        ),
                        ("phases", self.codes(&corner.phases)),
                        (
                            "phase_wt_percent",
                            if same {
                                Value::Null
                            } else {
                                Value::object(corner.phases.iter().map(|phase| {
                                    (
                                        self.names[phase.id].as_str(),
                                        (100.0 * phase.components.iter().sum::<f64>()).into(),
                                    )
                                }))
                            },
                        ),
                    ])
                })
                .collect(),
        );
        Ok(Equilibrium {
            mode,
            phases,
            support,
        })
    }

    fn codes(&self, phases: &[Phase]) -> Value {
        Value::Array(
            phases
                .iter()
                .map(|phase| self.names[phase.id].as_str().into())
                .collect(),
        )
    }

    fn amounts(&self, phases: &[Phase]) -> Value {
        let volume_total: f64 = phases
            .iter()
            .filter_map(|phase| phase.volume_cm3_per_kg)
            .sum();
        Value::Array(
            phases
                .iter()
                .map(|phase| {
                    let code = self.names[phase.id].as_str();
                    let grams = phase.components.iter().sum::<f64>() * 100.0;
                    let components = self
                        .oxides
                        .iter()
                        .zip(phase.components)
                        .map(|(name, value)| (name.as_str(), (100.0 * value).into()));
                    let mut report = [
                        ("code", code.into()),
                        ("name", phase_name(code).into()),
                        ("wt_percent", grams.into()),
                        ("component_mass_g_per_100g_bulk", Value::object(components)),
                    ]
                    .to_vec();
                    if let Some(volume) = phase.volume_cm3_per_kg {
                        report.push(("vol_percent", (100.0 * volume / volume_total).into()));
                        report.push(("volume_cm3_per_kg_bulk", volume.into()));
                        report.push((
                            "phase_composition_wt_percent",
                            Value::object(
                                self.oxides
                                    .iter()
                                    .zip(phase.components)
                                    .map(|(name, mass)| {
                                        (name.as_str(), (1e4 * mass / grams).into())
                                    }),
                            ),
                        ));
                    }
                    Value::object(report)
                })
                .collect(),
        )
    }

    pub(crate) fn sampled_fields(
        &self,
        pressure: f64,
        temperature: f64,
    ) -> Result<[(&'static str, Value); 5], String> {
        let state = self.sample(pressure, temperature)?;
        let (assemblage, amounts, residual) =
            state
                .phases
                .as_ref()
                .map_or((Value::Null, Value::Null, Value::Null), |phases| {
                    (
                        self.codes(phases),
                        self.amounts(phases),
                        (100.0 * self.residual(phases)).into(),
                    )
                });
        Ok([
            ("equilibrium", state.mode.into()),
            ("reference_support", state.support),
            ("assemblage", assemblage),
            ("phases", amounts),
            ("max_bulk_balance_residual_wt_percent", residual),
        ])
    }
}

fn bulk_fractions(
    manifest: &Value,
    oxides: &[String; COMPONENT_COUNT],
) -> Result<[f64; COMPONENT_COUNT], String> {
    let measured = field(field(manifest, "assay")?, "wt_percent")?;
    let assumptions = field(manifest, "assumptions")?;
    let iron_moles = 2.0 * number(measured, "Fe2O3_total")? / 159.687;
    let ferric = number(assumptions, "ferric_fraction_of_total_iron")?;
    let mut masses = [0.0; COMPONENT_COUNT];
    for (mass, code) in masses.iter_mut().zip(oxides) {
        *mass = match code.as_str() {
            "FeO" => 71.844 * iron_moles,
            "O" => 15.999 * iron_moles * ferric / 2.0,
            "H2O" => number(assumptions, "water_g_added_to_reported_dry_oxide_basis")?,
            code => number(measured, code)?,
        };
    }
    let total = masses.iter().sum::<f64>();
    Ok(masses.map(|mass| mass / total))
}

pub(crate) fn phase_name(code: &str) -> &str {
    match code {
        "and" => "andalusite",
        "afs" => "alkali feldspar",
        "amp" => "calcic amphibole",
        "aug" => "augitic clinopyroxene",
        "bi" => "biotite",
        "cd" => "cordierite",
        "chl" => "chlorite",
        "coe" => "coesite",
        "cor" => "corundum",
        "crst" => "cristobalite",
        "ctd" => "chloritoid",
        "ep" => "epidote",
        "fsp" => "feldspar",
        "g" => "garnet",
        "hem" => "hematite",
        "hemilm" => "hematite–ilmenite solid solution",
        "H2O" => "aqueous fluid",
        "ilm" | "ilmm" => "ilmenite",
        "ksp" => "K-feldspar",
        "ky" => "kyanite",
        "liq" => "silicate melt",
        "ma" => "margarite",
        "mt" | "smt" => "magnetite-rich spinel",
        "mu" => "muscovite-rich white mica",
        "opx" => "orthopyroxene",
        "pat" => "paragonite-rich white mica",
        "pl" | "pl4T" => "plagioclase",
        "q" => "quartz",
        "ru" => "rutile",
        "sa" => "sapphirine",
        "sp" => "spinel",
        "sph" => "titanite",
        "sill" => "sillimanite",
        "st" => "staurolite",
        "stv" => "stishovite",
        "trd" => "tridymite",
        "zo" => "zoisite",
        _ => code,
    }
}

fn load_glen_roy_grid() -> Result<&'static Grid, String> {
    use crate::reference_data::{GLEN_ROY_MANIFEST, GLEN_ROY_TABLE};
    static GRID: OnceLock<Grid> = OnceLock::new();
    Grid::load_reference(&GRID, &GLEN_ROY_MANIFEST, &GLEN_ROY_TABLE)
}

pub(crate) fn run(request: &Value, installed: &[&Pack]) -> Result<Value, String> {
    fields(
        request,
        "whole-rock path",
        &[
            "format",
            "site",
            "formation",
            "bulk_reference",
            "tectonics",
            "evidence",
            "steps_per_segment",
        ],
    )?;
    if label(request, "format")? != FORMAT {
        return Err(format!("Use experiment format {FORMAT}."));
    }
    let grid = load_glen_roy_grid()?;
    let (formation, samples) = metamorphic::glen_roy_study(request)?;
    if label(request, "bulk_reference")? != label(&grid.manifest, "id")?
        || label(&formation, "code")? != label(&grid.manifest, "formation_code")?
    {
        return Err("Choose the Glen Roy measured whole-rock mean and its pinned Leven Schist survey record.".into());
    }
    let (path, temperature_model) = metamorphic::trajectory(request)?;
    let mut frames = Vec::with_capacity(path.len());
    let mut switches = Vec::new();
    let mut boundary_count = 0.0;
    let mut previous: Option<(f64, Value)> = None;
    for frame in path {
        let state = grid
            .sample(frame.pressure_gpa, frame.temperature_c)
            .map_err(|err| format!("At {:.4} Myr: {err}", frame.elapsed_myr))?;
        let (codes, amounts, residual) = if let Some(phases) = &state.phases {
            let codes = grid.codes(phases);
            if let Some((time, prior)) = &previous
                && prior != &codes
            {
                switches.push(Value::object([
                    ("from", prior.clone()),
                    ("to", codes.clone()),
                    ("elapsed_myr_lower", (*time).into()),
                    ("elapsed_myr_upper", frame.elapsed_myr.into()),
                ]));
            }
            previous = Some((frame.elapsed_myr, codes.clone()));
            (
                codes,
                grid.amounts(phases),
                (100.0 * grid.residual(phases)).into(),
            )
        } else {
            boundary_count += 1.0;
            (Value::Null, Value::Null, Value::Null)
        };
        frames.push(Value::object(frame.fields().into_iter().chain([
            ("equilibrium", state.mode.into()),
            ("reference_support", state.support),
            ("assemblage", codes),
            ("phases", amounts),
            ("max_bulk_balance_residual_wt_percent", residual),
        ])));
    }
    Ok(Value::object([
        ("format", RESULT_FORMAT.into()),
        ("model", "glen-roy-fixed-bulk-magemin-grid/v1".into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("formation", formation),
        ("local_petrography", samples),
        ("bulk", grid.manifest.clone()),
        (
            "modelled_bulk_wt_percent",
            Value::object(
                grid.oxides
                    .iter()
                    .zip(grid.fractions)
                    .map(|(code, value)| (code.as_str(), (100.0 * value).into())),
            ),
        ),
        ("pressure_model", "lithostatic-constant-density".into()),
        (
            "pressure_reference_gpa",
            crate::aluminosilicate::REFERENCE_PRESSURE_GPA.into(),
        ),
        ("gravity_m_s2", metamorphic::GRAVITY_M_S2.into()),
        ("temperature_model", temperature_model.into()),
        ("phase_boundary_frames", boundary_count.into()),
        ("request", request.clone()),
        (
            "observations",
            observations(request, installed, Body::Earth)?,
        ),
        ("frames", Value::Array(frames)),
        ("resolved_assemblage_switches", Value::Array(switches)),
    ]))
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::Grid;

    const MANIFEST: &str = r#"{
        "id": "synthetic-fixed-bulk",
        "reference": "Palikoi analytical test fixture, authored for numerical verification",
        "engine": {"components": ["SiO2", "Al2O3", "CaO", "MgO", "FeO", "K2O", "Na2O", "TiO2", "O", "MnO", "H2O"]},
        "assay": {"wt_percent": {"SiO2":75, "Al2O3":25, "CaO":0, "MgO":0, "Fe2O3_total":0, "K2O":0, "Na2O":0, "TiO2":0, "MnO":0}},
        "assumptions": {"ferric_fraction_of_total_iron":0, "water_g_added_to_reported_dry_oxide_basis":0},
        "grid": {"pressure_gpa": {"start":0.6, "step":0.1, "count":2}, "temperature_c": {"start":800, "step":50, "count":3}}
    }"#;

    pub(crate) fn synthetic_grid(with_volumes: bool) -> Grid {
        let header: &[u8] = if with_volumes {
            b"MTLPT002\n"
        } else {
            b"MTLPT001\n"
        };
        let mut table = header.to_vec();
        table.extend_from_slice(b"\x02\x03amp\x03liq");
        table.extend_from_slice(&0_u32.to_le_bytes());
        let mut rows = Vec::new();
        // Temperatures are the slow axis. Each pair shares a temperature.
        for (solid_silica, solid_volume) in [
            (0.25_f32, 160.0_f32),
            (0.375, 200.0),
            (0.5, 240.0),
            (0.625, 280.0),
            (0.75, 400.0),
            (0.75, 400.0),
        ] {
            let mut phase = |id, silica: f32, alumina: f32, volume: f32| {
                rows.push(id);
                for component in [silica, alumina, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] {
                    rows.extend_from_slice(&component.to_le_bytes());
                }
                if with_volumes {
                    rows.extend_from_slice(&volume.to_le_bytes());
                }
            };
            phase(0, solid_silica, 0.25, solid_volume);
            if solid_silica < 0.75 {
                phase(1, 0.75 - solid_silica, 0.0, 400.0 - solid_volume);
            }
            table.extend_from_slice(&(rows.len() as u32).to_le_bytes());
        }
        table.extend(rows);
        Grid::read(MANIFEST, &table).expect("valid synthetic fixed-bulk table")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_fixed_bulk_grid_interpolates_inventories_and_keeps_boundaries_separate() {
        for with_volumes in [false, true] {
            let grid = fixtures::synthetic_grid(with_volumes);
            let node = grid.sample(0.6, 800.0).unwrap();
            assert_eq!(node.mode, "reference-node");
            assert_eq!(node.phases.unwrap()[1].components[0], 0.5);

            let center = grid.sample(0.65, 825.0).unwrap();
            assert_eq!(center.mode, "interpolated");
            let phases = center.phases.unwrap();
            assert!(grid.residual(&phases) < 1e-12);
            assert!((phases[1].components[0] - 0.3125).abs() < 1e-12);
            if with_volumes {
                assert!((phases[1].volume_cm3_per_kg.unwrap() - 180.0).abs() < 1e-10);
            } else {
                assert_eq!(phases[1].volume_cm3_per_kg, None);
            }

            let boundary = grid.sample(0.65, 875.0).unwrap();
            assert_eq!(boundary.mode, "phase-boundary");
            assert!(boundary.phases.is_none());
            let supports = crate::experiment::list(&boundary.support, "support", 4, 4).unwrap();
            assert!(
                supports
                    .iter()
                    .all(|node| node.get("weight") == Some(&Value::Null))
            );
            assert!(
                supports
                    .iter()
                    .any(|node| node.get("phases") != supports[0].get("phases"))
            );

            assert_eq!(grid.sample(0.7, 900.0).unwrap().mode, "reference-node");
            assert!(grid.sample(0.71, 900.0).is_err());
            assert!(grid.sample(0.6, 901.0).is_err());
        }
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn all_bundled_equilibria_close_the_measured_bulk() {
        let grid = load_glen_roy_grid().unwrap();
        assert_eq!(grid.pressure.count * grid.temperature.count, 12_231);
        for t in 0..grid.temperature.count {
            for p in 0..grid.pressure.count {
                let phases = grid.node(p, t).unwrap();
                assert!(grid.residual(&phases) < BALANCE_TOLERANCE);
            }
        }
        let corner = grid.sample(1.0, 720.0).unwrap();
        assert_eq!(corner.mode, "reference-node");
        assert!(grid.sample(1.01, 720.0).is_err());
    }

    #[test]
    #[ignore = "requires local reference inputs"]
    fn measured_bulk_yields_joint_phases_and_keeps_boundary_assemblages_separate() {
        let request = json::parse(EXAMPLE).unwrap();
        let result = run(&request, &[]).unwrap();
        let Value::Array(frames) = result.get("frames").unwrap() else {
            panic!("frames")
        };
        assert_eq!(frames.len(), 73);
        let contains = |frame: &Value, code: &str| {
            let Value::Array(codes) = frame.get("assemblage").unwrap() else {
                panic!("assemblage")
            };
            codes.iter().any(|value| value.text() == Some(code))
        };
        for code in ["g", "chl", "bi", "mu", "pl", "q"] {
            assert!(contains(&frames[0], code));
        }
        assert!(contains(&frames[0], "st"));
        assert!(contains(&frames[48], "sill") && contains(&frames[48], "g"));
        assert!(!contains(&frames[48], "st"));

        let edge = frames
            .iter()
            .find(|frame| frame.get("equilibrium").and_then(Value::text) == Some("phase-boundary"))
            .unwrap();
        let Value::Array(support) = edge.get("reference_support").unwrap() else {
            panic!("support")
        };
        assert_eq!(edge.get("assemblage"), Some(&Value::Null));
        assert_eq!(edge.get("phases"), Some(&Value::Null));
        assert!(
            support
                .iter()
                .any(|node| node.get("phases") != support[0].get("phases"))
        );
        assert!(
            support
                .iter()
                .all(|node| node.get("weight") == Some(&Value::Null))
        );
    }
}
