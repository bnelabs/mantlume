//! Positive-semidefinite covariance from normalized kernels over visible graph paths.

use super::{Barrier, Frame, Metric, Variogram, XY};
use crate::{
    data::Body,
    experiment::{Coordinate, Reference, fields, label, list},
    json::Value,
    packs::{Dataset, Kind, Pack},
    research::{bounded, count},
};
use std::collections::{BTreeSet, BinaryHeap};

const METHOD: &str = "visible-grid-path-process-convolution/v1";

struct Lattice {
    minimum: XY,
    maximum: XY,
    step: XY,
    cols: usize,
    rows: usize,
}

impl Lattice {
    fn position(&self, index: usize) -> XY {
        (
            self.minimum.0 + self.step.0 * (index % self.cols) as f64,
            self.minimum.1 + self.step.1 * (index / self.cols) as f64,
        )
    }

    fn cell(&self, position: XY) -> (usize, usize) {
        (
            (((position.0 - self.minimum.0) / self.step.0).floor() as usize).min(self.cols - 2),
            (((position.1 - self.minimum.1) / self.step.1).floor() as usize).min(self.rows - 2),
        )
    }

    fn cells_between(&self, a: XY, b: XY) -> impl Iterator<Item = usize> + '_ {
        let (x, y) = self.cell((a.0.min(b.0) - 1e-6, a.1.min(b.1) - 1e-6));
        let (end_x, end_y) = self.cell((a.0.max(b.0) + 1e-6, a.1.max(b.1) + 1e-6));
        (y..=end_y).flat_map(move |y| (x..=end_x).map(move |x| y * (self.cols - 1) + x))
    }

    fn contains(&self, p: XY) -> bool {
        (self.minimum.0..=self.maximum.0).contains(&p.0)
            && (self.minimum.1..=self.maximum.1).contains(&p.1)
    }
}

fn blocked(a: XY, b: XY, edge: &Barrier) -> bool {
    let overlap =
        |a: f64, b: f64, c: f64, d: f64| a.min(b) <= c.max(d) + 1e-7 && c.min(d) <= a.max(b) + 1e-7;
    let side = |p: XY, q: XY, r: XY| (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0);
    let opposite = |p: XY, q: XY, c: XY, d: XY| {
        let first = side(p, q, c);
        let second = side(p, q, d);
        let tolerance = 1e-7 * (q.0 - p.0).hypot(q.1 - p.1);
        !((first > tolerance && second > tolerance) || (first < -tolerance && second < -tolerance))
    };
    overlap(a.0, b.0, edge.a.0, edge.b.0)
        && overlap(a.1, b.1, edge.a.1, edge.b.1)
        && opposite(a, b, edge.a, edge.b)
        && opposite(edge.a, edge.b, a, b)
}

pub(super) struct Routing {
    lattice: Lattice,
    faults: Vec<Barrier>,
    cells: Vec<Vec<usize>>,
    group: Vec<Option<usize>>,
    paths: Vec<Vec<f64>>,
    metric: Metric,
    sources: Vec<Value>,
}

type Graph = Vec<Vec<(usize, f64)>>;

#[derive(PartialEq)]
struct Step(f64, usize);

impl Eq for Step {}

impl PartialOrd for Step {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Step {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.0.total_cmp(&self.0).then(self.1.cmp(&other.1))
    }
}

fn shortest_paths(graph: &Graph, start: usize) -> Vec<f64> {
    let mut distances = vec![f64::INFINITY; graph.len()];
    distances[start] = 0.0;
    let mut pending = BinaryHeap::from([Step(0.0, start)]);
    while let Some(Step(distance, current)) = pending.pop() {
        if distance > distances[current] {
            continue;
        }
        for &(next, cost) in &graph[current] {
            let proposal = distance + cost;
            if proposal < distances[next] {
                distances[next] = proposal;
                pending.push(Step(proposal, next));
            }
        }
    }
    distances
}

impl Routing {
    pub(super) fn setup(
        request: &Value,
        frame: &Frame,
        metric: Metric,
        packs: &[&Pack],
    ) -> Result<Option<Self>, String> {
        let (layers, grid) = match (request.get("fault_layers"), request.get("routing_grid")) {
            (None, None) => return Ok(None),
            (Some(layers), Some(grid)) => (layers, grid),
            _ => {
                return Err(
                    "Supply mapped fault_layers and their regional routing_grid together.".into(),
                );
            }
        };
        let origin = frame
            .origin
            .ok_or("Mapped fault layers require a geographic origin.")?;
        fields(
            grid,
            "routing grid",
            &[
                "minimum_x_m",
                "minimum_y_m",
                "maximum_x_m",
                "maximum_y_m",
                "columns",
                "rows",
            ],
        )?;
        let position = |x, y| {
            Ok::<_, String>((
                bounded(grid, x, -500_000.0, 500_000.0)?,
                bounded(grid, y, -500_000.0, 500_000.0)?,
            ))
        };
        let minimum = position("minimum_x_m", "minimum_y_m")?;
        let maximum = position("maximum_x_m", "maximum_y_m")?;
        let cols = count(grid, "columns", 5, 81)?;
        let rows = count(grid, "rows", 5, 81)?;
        let step = (
            (maximum.0 - minimum.0) / (cols - 1) as f64,
            (maximum.1 - minimum.1) / (rows - 1) as f64,
        );
        if step.0 < 0.01 || step.1 < 0.01 || cols * rows > 4225 || origin.lat.abs() > 85.0 {
            return Err("Use ordered regional routing bounds, up to 4,225 nodes, and an origin within 85 degrees of the equator.".into());
        }
        let lattice = Lattice {
            minimum,
            maximum,
            step,
            cols,
            rows,
        };
        let mut sources = Vec::new();
        let mut faults = Vec::new();
        let mut seen = BTreeSet::new();
        let windows = crate::project::paper_evidence::windows(origin, 0.16);
        for entry in list(layers, "pinned fault layers", 1, 16)? {
            fields(
                entry,
                "pinned fault layer",
                &[
                    "pack",
                    "version",
                    "layer",
                    "manifest_sha256",
                    "layer_sha256",
                ],
            )?;
            let reference = Reference::resolve(entry, packs, Body::Earth)?;
            let layer_pin = reference.layer.digest()?;
            let manifest_pin = reference.pack.manifest_sha256();
            if layer_pin != label(entry, "layer_sha256")?
                || manifest_pin != label(entry, "manifest_sha256")?
                || !seen.insert((manifest_pin, layer_pin))
            {
                return Err(
                    "The mapped fault layers need distinct verified layer and manifest pins."
                        .into(),
                );
            }
            let Dataset::Vector(vector) = reference.layer.dataset()? else {
                return Err("Select installed line layers for mapped faults.".into());
            };
            if vector.kind != Kind::Lines {
                return Err("Select installed line layers for mapped faults.".into());
            }
            let from = faults.len();
            for feature in vector.visible(&windows) {
                for part in &feature.parts {
                    let mut coordinates = vector
                        .coordinates(part)
                        .map(|(lon, lat)| Frame::local(origin, Coordinate { lat, lon }));
                    let Some(mut a) = coordinates.next() else {
                        continue;
                    };
                    for b in coordinates {
                        let in_bounds = a.0.min(b.0) <= maximum.0
                            && a.0.max(b.0) >= minimum.0
                            && a.1.min(b.1) <= maximum.1
                            && a.1.max(b.1) >= minimum.1;
                        let horizon = std::f64::consts::PI
                            * Body::Earth.map_radius_m()
                            * origin.lat.to_radians().cos();
                        if in_bounds && a != b && (a.0 - b.0).abs() < horizon {
                            faults.push(Barrier { a, b });
                            if faults.len() > 100_000 {
                                return Err(
                                    "Narrow the routing grid or use fewer mapped fault traces."
                                        .into(),
                                );
                            }
                        }
                        a = b;
                    }
                }
            }
            sources.push(Value::object([
                ("source", reference.provenance()?),
                ("layer_sha256", layer_pin.into()),
                ("manifest_sha256", manifest_pin.into()),
                ("segments_in_bounds", ((faults.len() - from) as f64).into()),
            ]));
        }
        if faults.is_empty() {
            return Err(
                "The mapped fault layers contain no line segments in the routing grid.".into(),
            );
        }
        Self::create(lattice, faults, metric, sources).map(Some)
    }

    fn create(
        lattice: Lattice,
        faults: Vec<Barrier>,
        metric: Metric,
        sources: Vec<Value>,
    ) -> Result<Self, String> {
        let mut cells = vec![Vec::new(); (lattice.cols - 1) * (lattice.rows - 1)];
        let mut total = 0;
        for (index, segment) in faults.iter().enumerate() {
            for cell in lattice.cells_between(segment.a, segment.b) {
                total += 1;
                if total > 1_500_000 {
                    return Err("The routing grid has too many fault segments per cell.".into());
                }
                cells[cell].push(index);
            }
        }
        let mut routing = Self {
            lattice,
            faults,
            cells,
            group: Vec::new(),
            paths: Vec::new(),
            metric,
            sources,
        };
        let (cols, rows) = (routing.lattice.cols, routing.lattice.rows);
        let mut graph: Graph = vec![Vec::new(); cols * rows];
        for y in 0..rows {
            for x in 0..cols {
                let here = y * cols + x;
                let a = routing.lattice.position(here);
                for (next_x, next_y) in [
                    (x + 1, y),
                    (x, y + 1),
                    (x + 1, y + 1),
                    (x.wrapping_sub(1), y + 1),
                ] {
                    if next_x >= cols || next_y >= rows {
                        continue;
                    }
                    let next = next_y * cols + next_x;
                    let b = routing.lattice.position(next);
                    if routing.visible(a, b) {
                        let cost = metric.distance(a, b);
                        graph[here].push((next, cost));
                        graph[next].push((here, cost));
                    }
                }
            }
        }
        routing.group = vec![None; graph.len()];
        let mut anchors = BTreeSet::new();
        for (index, neighbors) in graph.iter().enumerate() {
            if neighbors.is_empty()
                && !routing.visible(
                    routing.lattice.position(index),
                    routing.lattice.position(index),
                )
            {
                continue;
            }
            if routing.group[index].is_none() {
                let mut pending = vec![index];
                routing.group[index] = Some(index);
                anchors.insert(index);
                while let Some(node) = pending.pop() {
                    for &(next, _) in &graph[node] {
                        if routing.group[next].is_none() {
                            routing.group[next] = Some(index);
                            pending.push(next);
                        }
                    }
                }
            }
            let stride = cols.max(rows).div_ceil(17);
            if (index % cols).is_multiple_of(stride) && (index / cols).is_multiple_of(stride) {
                anchors.insert(index);
            }
        }
        if anchors.len() > 500 {
            return Err(
                "Too many disconnected routing cells. Review the grid resolution and fault traces."
                    .into(),
            );
        }
        routing.paths = anchors
            .into_iter()
            .map(|index| shortest_paths(&graph, index))
            .collect();
        Ok(routing)
    }

    pub(super) fn visible(&self, a: XY, b: XY) -> bool {
        self.lattice.cells_between(a, b).all(|cell| {
            self.cells[cell]
                .iter()
                .all(|&edge| !blocked(a, b, &self.faults[edge]))
        })
    }

    fn attachments(&self, position: XY) -> Result<(usize, Vec<(usize, f64)>), String> {
        if !self.lattice.contains(position) {
            return Err("A station falls outside the mapped-fault routing grid.".into());
        }
        let (x, y) = self.lattice.cell(position);
        let first = y * self.lattice.cols + x;
        let mut group = None;
        let mut nodes = Vec::new();
        for node in [
            first,
            first + 1,
            first + self.lattice.cols,
            first + self.lattice.cols + 1,
        ] {
            let point = self.lattice.position(node);
            if let Some(component) = self.group[node]
                && self.visible(position, point)
            {
                if group.is_some_and(|current| current != component) {
                    return Err(
                        "A station joins disconnected grid regions. Refine the routing grid."
                            .into(),
                    );
                }
                group = Some(component);
                nodes.push((node, self.metric.distance(position, point)));
            }
        }
        group.map(|group| (group, nodes)).ok_or_else(|| "A station lies on a fault or has no visible routing node. Refine the grid or move the station.".into())
    }

    pub(super) fn region(&self, point: XY) -> Result<usize, String> {
        self.attachments(point).map(|(group, _)| group)
    }

    pub(super) fn features(&self, point: XY, model: Variogram) -> Result<Vec<f64>, String> {
        let (_, attached) = self.attachments(point)?;
        let mut values: Vec<_> = self
            .paths
            .iter()
            .map(|path| {
                let distance = attached
                    .iter()
                    .map(|&(node, cost)| cost + path[node])
                    .fold(f64::INFINITY, f64::min);
                if distance.is_finite() {
                    model.kernel.correlation(distance / model.range)
                } else {
                    0.0
                }
            })
            .collect();
        let norm = super::dot(&values, &values).sqrt();
        if norm < 1e-100 {
            return Err("The covariance range is too short for the routing lattice. Refine the routing grid.".into());
        }
        for value in &mut values {
            *value /= norm;
        }
        Ok(values)
    }

    pub(super) fn basis_size(&self) -> usize {
        self.paths.len()
    }

    pub(super) fn receipt(&self) -> Value {
        Value::object([
            ("method", METHOD.into()),
            ("step_x_m", self.lattice.step.0.into()),
            ("step_y_m", self.lattice.step.1.into()),
            ("kernel_anchors", (self.basis_size() as f64).into()),
            ("fault_layers", Value::Array(self.sources.clone())),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spatial_stats::{Kernel, dot};

    #[test]
    fn curved_through_fault_cuts_covariance_and_finite_tip_preserves_a_route() {
        let graph = |tip| {
            let lattice = Lattice {
                minimum: (-1000.0, -1000.0),
                maximum: (1000.0, 1000.0),
                step: (100.0, 100.0),
                cols: 21,
                rows: 21,
            };
            let fault = vec![
                Barrier {
                    a: (-350.0, -1400.0),
                    b: (105.0, -200.0),
                },
                Barrier {
                    a: (105.0, -200.0),
                    b: (20.0, 250.0),
                },
                Barrier {
                    a: (20.0, 250.0),
                    b: (-200.0, tip),
                },
            ];
            Routing::create(
                lattice,
                fault,
                Metric {
                    azimuth: 0.0,
                    ratio: 1.0,
                },
                vec![],
            )
            .unwrap()
        };
        let model = Variogram {
            kernel: Kernel::Matern,
            range: 500.0,
            sill: 1.0,
            nugget: 0.01,
        };
        let pair = |graph: &Routing| {
            let a = (-100.0, -100.0);
            let b = (200.0, -100.0);
            assert!(!graph.visible(a, b));
            let first = graph.features(a, model).unwrap();
            let second = graph.features(b, model).unwrap();
            let cross = dot(&first, &second);
            assert!((dot(&first, &first) - 1.0).abs() < 1e-12);
            assert!((dot(&second, &second) - 1.0).abs() < 1e-12);
            (graph.region(a).unwrap() == graph.region(b).unwrap(), cross)
        };
        assert_eq!(pair(&graph(1400.0)), (false, 0.0));
        let (connected, covariance) = pair(&graph(500.0));
        assert!(
            connected && covariance > 0.0 && covariance < 0.7,
            "{covariance}"
        );
    }
}
