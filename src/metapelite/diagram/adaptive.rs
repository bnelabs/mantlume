//! Deterministic quadtree refinement on a shared dyadic pressure–temperature lattice.

use super::{CellStatus, Node, Point, cell_status};
use crate::json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const PRESSURE_NODES: u16 = 5;
pub(super) const TEMPERATURE_NODES: u16 = 7;
pub(super) const MAX_DEPTH: u8 = 4;
pub(super) const NODE_BUDGET: usize = 600;
const ROOT_SIZE: u16 = 1 << MAX_DEPTH;

type LatticePoint = [u16; 2];

#[derive(Clone, Copy)]
struct Region {
    low: LatticePoint,
    size: u16,
}

impl Region {
    fn corners(self) -> [LatticePoint; 4] {
        let [p, t] = self.low;
        let [high_p, high_t] = [p + self.size, t + self.size];
        [[p, t], [p, high_t], [high_p, t], [high_p, high_t]]
    }

    fn new_samples(self) -> [LatticePoint; 5] {
        let [p, t] = self.low;
        let half = self.size / 2;
        [
            [p, t + half],
            [p + half, t],
            [p + half, t + half],
            [p + half, t + self.size],
            [p + self.size, t + half],
        ]
    }

    fn children(self) -> [Self; 4] {
        let [p, t] = self.low;
        let size = self.size / 2;
        [[p, t], [p, t + size], [p + size, t], [p + size, t + size]].map(|low| Self { low, size })
    }
}

pub(super) struct Leaf {
    pub(super) corners: [usize; 4],
    depth: u8,
}

pub(super) struct Mesh {
    pub(super) points: Vec<Point>,
    pub(super) leaves: Vec<Leaf>,
    budget_limited: bool,
}

impl Mesh {
    pub(super) fn sample(
        pressure: [f64; 2],
        temperature: [f64; 2],
        mut evaluate: impl FnMut(&[Point]) -> Result<Vec<Node>, String>,
    ) -> Result<(Self, Vec<Node>), String> {
        let point = |[p, t]: LatticePoint| {
            let fraction_p = f64::from(p) / f64::from((PRESSURE_NODES - 1) * ROOT_SIZE);
            let fraction_t = f64::from(t) / f64::from((TEMPERATURE_NODES - 1) * ROOT_SIZE);
            Point {
                pressure_gpa: pressure[0] + (pressure[1] - pressure[0]) * fraction_p,
                temperature_c: temperature[0] + (temperature[1] - temperature[0]) * fraction_t,
            }
        };
        let coarse: Vec<_> = (0..PRESSURE_NODES)
            .flat_map(|p| (0..TEMPERATURE_NODES).map(move |t| [p * ROOT_SIZE, t * ROOT_SIZE]))
            .collect();
        let mut ids: BTreeMap<_, _> = coarse.iter().copied().zip(0..).collect();
        let mut points: Vec<_> = coarse.into_iter().map(point).collect();
        let mut nodes = evaluate(&points)?;
        let mut regions: Vec<_> = (0..PRESSURE_NODES - 1)
            .flat_map(|p| {
                (0..TEMPERATURE_NODES - 1).map(move |t| Region {
                    low: [p * ROOT_SIZE, t * ROOT_SIZE],
                    size: ROOT_SIZE,
                })
            })
            .collect();
        let mut leaves = Vec::new();
        let mut budget_limited = false;
        for depth in 0..=MAX_DEPTH {
            let mut next = Vec::new();
            let mut pending = BTreeSet::new();
            for region in regions {
                let corners = region.corners().map(|coordinate| ids[&coordinate]);
                if depth < MAX_DEPTH
                    && cell_status(corners.map(|index| &nodes[index]))
                        == CellStatus::PhaseChangeBracket
                {
                    let missing: Vec<_> = region
                        .new_samples()
                        .into_iter()
                        .filter(|point| !ids.contains_key(point) && !pending.contains(point))
                        .collect();
                    if points.len() + pending.len() + missing.len() <= NODE_BUDGET {
                        pending.extend(missing);
                        next.extend(region.children());
                        continue;
                    }
                    budget_limited = true;
                }
                leaves.push(Leaf { corners, depth });
            }
            if next.is_empty() {
                break;
            }
            let start = points.len();
            for coordinate in pending {
                ids.insert(coordinate, points.len());
                points.push(point(coordinate));
            }
            nodes.extend(evaluate(&points[start..])?);
            regions = next;
        }
        Ok((
            Self {
                points,
                leaves,
                budget_limited,
            },
            nodes,
        ))
    }

    pub(super) fn fields(&self, nodes: &[Node]) -> [(&'static str, Value); 3] {
        [
            (
                "nodes",
                Value::Array(
                    self.points
                        .iter()
                        .zip(nodes)
                        .map(|(point, node)| {
                            Value::object([
                                ("pressure_gpa", point.pressure_gpa.into()),
                                ("temperature_c", point.temperature_c.into()),
                                ("equilibrium", node.report()),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "cells",
                Value::Array(
                    self.leaves
                        .iter()
                        .map(|leaf| {
                            Value::object([
                                (
                                    "corners",
                                    Value::Array(
                                        leaf.corners.map(|index| (index as f64).into()).to_vec(),
                                    ),
                                ),
                                ("depth", f64::from(leaf.depth).into()),
                                (
                                    "status",
                                    cell_status(leaf.corners.map(|index| &nodes[index]))
                                        .name()
                                        .into(),
                                ),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("node_budget_reached", Value::Bool(self.budget_limited)),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metapelite::{solve_points_with_workers, thermo::synthetic_calibration};
    use crate::scalar_math::ScalarMath;

    #[test]
    fn synthetic_phase_boundary_refines_with_identical_serial_and_parallel_order() {
        let calibration = synthetic_calibration();
        let mut bulk = [0.0; crate::metapelite::thermo::N];
        bulk[0] = 0.625;
        bulk[1] = 0.25;
        bulk[10] = 0.125;
        let calculate = |workers| {
            Mesh::sample([0.2, 1.0], [420.0, 720.0], |points| {
                Ok(solve_points_with_workers(
                    &calibration,
                    &bulk,
                    points,
                    ScalarMath::Portable,
                    workers,
                )?
                .into_iter()
                .map(Node::from)
                .collect())
            })
            .unwrap()
        };
        let (serial, nodes) = calculate(1);
        let (parallel, parallel_nodes) = calculate(4);
        assert_eq!(
            Value::object(serial.fields(&nodes)),
            Value::object(parallel.fields(&parallel_nodes))
        );
        assert!(serial.points.len() > usize::from(PRESSURE_NODES * TEMPERATURE_NODES));
        assert!(serial.points.len() <= NODE_BUDGET);
        assert!(serial.leaves.iter().any(|leaf| leaf.depth == 0));
        assert!(serial.leaves.iter().any(|leaf| leaf.depth == MAX_DEPTH));
        assert!(serial.leaves.iter().any(|leaf| {
            cell_status(leaf.corners.map(|index| &nodes[index])) == CellStatus::PhaseChangeBracket
        }));
    }

    #[test]
    fn cap_keeps_unsplit_brackets_and_reuses_shared_samples() {
        let (mesh, nodes) = Mesh::sample([0.2, 1.0], [420.0, 720.0], |points| {
            Ok(points
                .iter()
                .map(|_| Node {
                    phases: vec![("q".into(), 0.10)],
                    search_limit: false,
                    error: None,
                })
                .collect())
        })
        .unwrap();
        assert!(mesh.budget_limited);
        assert!((NODE_BUDGET - 4..=NODE_BUDGET).contains(&nodes.len()));
        let unique: BTreeSet<_> = mesh
            .points
            .iter()
            .map(|point| (point.pressure_gpa.to_bits(), point.temperature_c.to_bits()))
            .collect();
        assert_eq!(unique.len(), nodes.len());
        let leaf_area_units: u32 = mesh
            .leaves
            .iter()
            .map(|leaf| u32::from(ROOT_SIZE >> leaf.depth).pow(2))
            .sum();
        assert_eq!(
            leaf_area_units,
            u32::from((PRESSURE_NODES - 1) * (TEMPERATURE_NODES - 1)) * u32::from(ROOT_SIZE).pow(2)
        );
    }
}
