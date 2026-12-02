//! Sampled pressure–temperature sections at fixed water and oxidation.

use super::{Bulk, Point, RESULT_FORMAT, model, parse_model, solve_points};
use crate::experiment::{field, label, number};
use crate::json::Value;
use crate::scalar_math::ScalarMath;

const METHOD: &str = "metapelite-rectangular-sampling/v1";
pub(crate) const PRESSURE_NODES: usize = 11;
pub(crate) const TEMPERATURE_NODES: usize = 17;
pub(crate) const PRESENCE_WT_PERCENT: f64 = 0.10;
const THRESHOLD_MARGIN_WT_PERCENT: f64 = 0.02;

#[derive(Clone)]
pub(crate) struct Diagram {
    request: Value,
    math: ScalarMath,
    pub(crate) assay_id: String,
    pub(crate) pressure_gpa: [f64; PRESSURE_NODES],
    pub(crate) temperature_c: [f64; TEMPERATURE_NODES],
    pub(crate) path: Vec<PathPoint>,
    pub(crate) sections: Vec<Conditions>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_boundary_cells_keep_corner_disagreement_and_solver_limits_visible() {
        let mut section = Section {
            nodes: (0..PRESSURE_NODES * TEMPERATURE_NODES)
                .map(|_| Node {
                    phases: vec![("q".into(), 100.0)],
                    search_limit: false,
                    error: None,
                })
                .collect(),
        };
        assert!(section.cell_status(0, 0) == CellStatus::SampledAgreement);
        section.nodes[1].phases.push(("g".into(), 0.09));
        assert!(section.cell_status(0, 0) == CellStatus::PhaseChangeBracket);
        section.nodes[1].phases[1].1 = 2.0;
        assert!(section.cell_status(0, 0) == CellStatus::PhaseChangeBracket);
        section.nodes[1].search_limit = true;
        assert!(section.cell_status(0, 0) == CellStatus::SearchLimit);
        section.nodes[1].error = Some("Unavailable".into());
        assert!(section.cell_status(0, 0) == CellStatus::Unavailable);
        assert!(section.cell_status(2, 0) == CellStatus::SampledAgreement);
    }
}

#[derive(Clone)]
pub(crate) struct PathPoint {
    pub(crate) pressure_gpa: f64,
    pub(crate) temperature_c: f64,
    elapsed_myr: f64,
    pub(crate) waypoint: Option<String>,
}

#[derive(Clone, Copy)]
pub(crate) struct Conditions {
    pub(crate) label: &'static str,
    pub(crate) water: f64,
    pub(crate) ferric: f64,
}

pub(crate) struct Section {
    pub(crate) nodes: Vec<Node>,
}

pub(crate) struct Node {
    pub(crate) phases: Vec<(String, f64)>,
    pub(crate) search_limit: bool,
    pub(crate) error: Option<String>,
}

impl Node {
    pub(crate) fn assemblage(&self) -> Vec<&str> {
        self.phases
            .iter()
            .filter(|(_, weight)| *weight >= PRESENCE_WT_PERCENT)
            .map(|(code, _)| code.as_str())
            .collect()
    }

    fn near_threshold(&self) -> bool {
        self.phases
            .iter()
            .any(|(_, weight)| (*weight - PRESENCE_WT_PERCENT).abs() <= THRESHOLD_MARGIN_WT_PERCENT)
    }

    fn report(&self) -> Value {
        let status = if self.error.is_some() {
            "unavailable"
        } else if self.search_limit {
            "search-limit"
        } else {
            "solved"
        };
        Value::object([
            ("status", status.into()),
            (
                "error",
                self.error.as_deref().map_or(Value::Null, Value::from),
            ),
            (
                "phase_wt_percent",
                Value::object(
                    self.phases
                        .iter()
                        .map(|(code, weight)| (code.as_str(), (*weight).into())),
                ),
            ),
        ])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellStatus {
    SampledAgreement,
    PhaseChangeBracket,
    SearchLimit,
    Unavailable,
}

impl CellStatus {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::SampledAgreement => "sampled-agreement",
            Self::PhaseChangeBracket => "phase-change-bracket",
            Self::SearchLimit => "search-limit",
            Self::Unavailable => "unavailable",
        }
    }
}

impl Section {
    pub(crate) fn corners(&self, column: usize, row: usize) -> [&Node; 4] {
        let first = row * TEMPERATURE_NODES + column;
        [
            first,
            first + 1,
            first + TEMPERATURE_NODES,
            first + TEMPERATURE_NODES + 1,
        ]
        .map(|index| &self.nodes[index])
    }

    pub(crate) fn cell_status(&self, column: usize, row: usize) -> CellStatus {
        let corners = self.corners(column, row);
        if corners.iter().any(|node| node.error.is_some()) {
            CellStatus::Unavailable
        } else if corners.iter().any(|node| node.search_limit) {
            CellStatus::SearchLimit
        } else {
            let first = corners[0].assemblage();
            if corners
                .iter()
                .any(|node| node.near_threshold() || node.assemblage() != first)
            {
                CellStatus::PhaseChangeBracket
            } else {
                CellStatus::SampledAgreement
            }
        }
    }

    fn report(&self, conditions: &Conditions) -> Value {
        let cells = (0..PRESSURE_NODES - 1).flat_map(|row| {
            (0..TEMPERATURE_NODES - 1)
                .map(move |column| self.cell_status(column, row).name().into())
        });
        Value::object([
            ("label", conditions.label.into()),
            ("h2o_g_per_100g_dry", conditions.water.into()),
            ("fe3_fraction", conditions.ferric.into()),
            (
                "nodes",
                Value::Array(self.nodes.iter().map(Node::report).collect()),
            ),
            ("cell_status", Value::Array(cells.collect())),
        ])
    }
}

fn axis<const N: usize>(
    points: impl Iterator<Item = f64>,
    seam: f64,
    limits: [f64; 2],
) -> [f64; N] {
    let (minimum, maximum) = points.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), value| {
        (lo.min(value), hi.max(value))
    });
    let low = (minimum - seam).max(limits[0]);
    let high = (maximum + seam).min(limits[1]);
    std::array::from_fn(|index| low + (high - low) * index as f64 / (N - 1) as f64)
}

impl Diagram {
    pub(crate) fn from_path(result: &Value) -> Result<Self, String> {
        if label(result, "format")? != RESULT_FORMAT {
            return Err("Calculate a live whole-rock path before opening its P–T diagram.".into());
        }
        let Value::Array(frames) = field(result, "frames")? else {
            return Err("The whole-rock result needs a sampled path.".into());
        };
        let path: Vec<_> = frames
            .iter()
            .map(|frame| {
                let point = Point::read(frame)?;
                Ok::<_, String>(PathPoint {
                    pressure_gpa: point.pressure_gpa,
                    temperature_c: point.temperature_c,
                    elapsed_myr: number(frame, "elapsed_myr")?,
                    waypoint: frame
                        .get("waypoint")
                        .and_then(Value::text)
                        .map(str::to_owned),
                })
            })
            .collect::<Result<_, _>>()?;
        if path.is_empty() {
            return Err("The whole-rock result needs a sampled path.".into());
        }
        let calibration = super::Calibration::get()?;
        let pressure = &calibration.pressure_breaks;
        let temperature = &calibration.temperature_breaks;
        let pressure_gpa = axis(
            path.iter().map(|point| point.pressure_gpa),
            0.12,
            [pressure[0] / 10.0, pressure[pressure.len() - 1] / 10.0],
        );
        let temperature_c = axis(
            path.iter().map(|point| point.temperature_c),
            45.0,
            [temperature[0], temperature[temperature.len() - 1]],
        );
        let preparation = field(result, "bulk_preparation")?;
        let water = number(preparation, "h2o_g_per_100g_dry")?;
        let ferric = number(preparation, "input_fe3_fraction")?;
        let base = Conditions {
            label: "Path composition",
            water,
            ferric,
        };
        let mut sections = vec![base];
        for (label, candidate) in [
            ("Lower retained water", (water - 1.0).max(0.0)),
            ("Higher retained water", (water + 1.0).min(25.0)),
        ] {
            if candidate != water {
                sections.push(Conditions {
                    label,
                    water: candidate,
                    ..base
                });
            }
        }
        for (label, candidate) in [
            ("Lower ferric Fe", (ferric - 0.05).max(0.0)),
            ("Higher ferric Fe", (ferric + 0.05).min(1.0)),
        ] {
            if candidate != ferric {
                sections.push(Conditions {
                    label,
                    ferric: candidate,
                    ..base
                });
            }
        }
        Ok(Self {
            request: field(result, "request")?.clone(),
            math: parse_model(label(result, "model")?)?,
            assay_id: label(field(result, "bulk")?, "id")?.to_owned(),
            pressure_gpa,
            temperature_c,
            path,
            sections,
        })
    }

    pub(crate) fn calculate(&self, conditions: Conditions) -> Result<Section, String> {
        let bulk = Bulk::read(
            field(&self.request, "bulk")?,
            &Value::object([
                (
                    "source",
                    "P–T diagram section at fixed water and bulk ferric Fe.".into(),
                ),
                ("h2o_g_per_100g_dry", conditions.water.into()),
                ("fe3_fraction", conditions.ferric.into()),
            ]),
        )?;
        let points: Vec<_> = self
            .pressure_gpa
            .iter()
            .flat_map(|&pressure_gpa| {
                self.temperature_c.iter().map(move |&temperature_c| Point {
                    pressure_gpa,
                    temperature_c,
                })
            })
            .collect();
        let nodes = solve_points(
            super::Calibration::get()?,
            &bulk.fractions,
            &points,
            self.math,
        )?
        .into_iter()
        .map(|result| match result {
            Ok(solution) => Node {
                phases: solution
                    .phases
                    .into_iter()
                    .map(|phase| (phase.code, phase.fraction * 100.0))
                    .collect(),
                search_limit: solution.refinement_limit,
                error: None,
            },
            Err(error) => Node {
                phases: vec![],
                search_limit: false,
                error: Some(error),
            },
        })
        .collect();
        Ok(Section { nodes })
    }

    pub(crate) fn report(&self, sections: &[Section]) -> Result<Value, String> {
        if sections.len() != self.sections.len() {
            return Err("Wait for all diagram sections to finish before saving.".into());
        }
        let calibration = super::Calibration::get()?;
        Ok(Value::object([
            ("format", "mantlume-metapelite-diagram-result/1".into()),
            ("method", METHOD.into()),
            ("model", model(self.math).into()),
            ("app_version", env!("CARGO_PKG_VERSION").into()),
            ("thermodynamics", calibration.provenance.clone()),
            ("path_request", self.request.clone()),
            ("phase_presence_wt_percent", PRESENCE_WT_PERCENT.into()),
            (
                "phase_threshold_margin_wt_percent",
                THRESHOLD_MARGIN_WT_PERCENT.into(),
            ),
            ("order", "pressure then temperature, both increasing".into()),
            (
                "pressure_gpa",
                Value::Array(self.pressure_gpa.into_iter().map(Value::from).collect()),
            ),
            (
                "temperature_c",
                Value::Array(self.temperature_c.into_iter().map(Value::from).collect()),
            ),
            (
                "path",
                Value::Array(
                    self.path
                        .iter()
                        .map(|point| {
                            Value::object([
                                ("pressure_gpa", point.pressure_gpa.into()),
                                ("temperature_c", point.temperature_c.into()),
                                ("elapsed_myr", point.elapsed_myr.into()),
                                (
                                    "waypoint",
                                    point.waypoint.as_deref().map_or(Value::Null, Value::from),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "sections",
                Value::Array(
                    sections
                        .iter()
                        .zip(&self.sections)
                        .map(|(section, conditions)| section.report(conditions))
                        .collect(),
                ),
            ),
        ]))
    }
}
