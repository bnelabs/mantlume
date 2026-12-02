//! Gibbs minimization by revised simplex and adaptive solid-solution searches.

use super::thermo::{Calibration, Composition, N, OXIDES, Proportions, State, dot};

const ARTIFICIAL_COST: f64 = 100_000.0;
const PIVOT_TOLERANCE: f64 = 1e-10;
const SIMPLEX_TOLERANCE: f64 = 2e-7; // kJ/kg of a pseudocompound
const SEARCH_TOLERANCE: f64 = 0.003; // kJ/kg of a pseudocompound
const MAX_REFINEMENTS: usize = 24;
pub(super) const BALANCE_TOLERANCE: f64 = 2e-8; // bulk mass fraction

#[derive(Clone)]
struct Column {
    phase: usize,
    p: Proportions,
    composition: Composition,
    gibbs: f64,
    kg_per_mol: f64,
}

impl Column {
    fn new(phase: usize, state: &State<'_>, p: Proportions) -> Option<Self> {
        let mut oxide_mass = state.phase.composition(&p);
        if oxide_mass.iter().any(|value| *value < -1e-10) {
            return None;
        }
        oxide_mass
            .iter_mut()
            .for_each(|value| *value = value.max(0.0));
        let mass = oxide_mass.iter().sum::<f64>();
        let gibbs = state.gibbs(&p) / mass;
        (mass > 0.0 && gibbs.is_finite()).then(|| Self {
            phase,
            p,
            composition: oxide_mass.map(|value| value / mass),
            gibbs,
            kg_per_mol: mass,
        })
    }
}

struct Simplex {
    basis: [usize; N],
    inverse: [Composition; N],
}

impl Simplex {
    fn new() -> Self {
        Self {
            basis: std::array::from_fn(|i| i),
            inverse: std::array::from_fn(|i| std::array::from_fn(|j| f64::from(i == j))),
        }
    }

    fn weights(&self, target: &Composition) -> Composition {
        self.inverse.each_ref().map(|row| dot(row, target))
    }

    fn dual(&self, columns: &[Column]) -> Composition {
        std::array::from_fn(|i| {
            self.basis
                .iter()
                .zip(&self.inverse)
                .map(|(&j, row)| columns[j].gibbs * row[i])
                .sum()
        })
    }

    fn minimize(
        &mut self,
        target: &Composition,
        columns: &[Column],
    ) -> Result<Composition, String> {
        // Dantzig pricing first, with Bland's ordering for a degenerate basis.
        for iteration in 0..1800 {
            let bland = iteration >= 350;
            let dual = self.dual(columns);
            let mut entering = None;
            let mut best = -SIMPLEX_TOLERANCE;
            for (i, column) in columns.iter().enumerate() {
                let reduced = column.gibbs - dot(&column.composition, &dual);
                if reduced < best && !self.basis.contains(&i) {
                    entering = Some(i);
                    best = reduced;
                    if bland {
                        break;
                    }
                }
            }
            let Some(entering) = entering else {
                return Ok(dual);
            };
            let weights = self.weights(target);
            if weights.iter().any(|amount| *amount < -BALANCE_TOLERANCE) {
                return Err("The Gibbs minimizer lost its feasible mass balance.".into());
            }
            let direction = self
                .inverse
                .each_ref()
                .map(|row| dot(row, &columns[entering].composition));
            let mut leaving = None;
            let mut limit = f64::INFINITY;
            for i in 0..N {
                if direction[i] <= PIVOT_TOLERANCE {
                    continue;
                }
                let ratio = weights[i].max(0.0) / direction[i];
                let tie = leaving.is_some_and(|previous: usize| {
                    if bland {
                        self.basis[i] < self.basis[previous]
                    } else {
                        direction[i] > direction[previous]
                    }
                });
                if ratio < limit - 1e-13 || ((ratio - limit).abs() <= 1e-13 && tie) {
                    limit = ratio;
                    leaving = Some(i);
                }
            }
            let i =
                leaving.ok_or("The Gibbs minimizer found an unbounded mass-balance direction.")?;
            let pivot = self.inverse[i].map(|value| value / direction[i]);
            for (j, row) in self.inverse.iter_mut().enumerate() {
                if j != i {
                    for (value, scaled) in row.iter_mut().zip(pivot) {
                        *value -= direction[j] * scaled;
                    }
                }
            }
            self.inverse[i] = pivot;
            self.basis[i] = entering;
        }
        Err("The Gibbs minimizer reached its simplex iteration limit.".into())
    }
}

fn mix(a: &Proportions, b: &Proportions, x: f64) -> Proportions {
    std::array::from_fn(|i| a[i] + x * (b[i] - a[i]))
}

fn distance(a: &Proportions, b: &Proportions) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

fn at(point: &Proportions, direction: &Proportions, step: f64) -> Proportions {
    std::array::from_fn(|i| point[i] + step * direction[i])
}

struct Sampling<'a> {
    state: State<'a>,
    vertices: Vec<&'a Proportions>,
    coarse: std::ops::Range<usize>,
}

impl Sampling<'_> {
    fn refine(&self, point: Proportions, dual: &Composition) -> Proportions {
        let linear = self.state.shifted(dual);
        let mut point = point;
        let energy = |p: &Proportions| self.state.energy(p, &linear, None);
        for _ in 0..68 {
            let mut gradient = Proportions::default();
            let initial = self.state.energy(&point, &linear, Some(&mut gradient));
            let mut ranking: Vec<_> = self
                .vertices
                .iter()
                .map(|&v| (dot(v, &gradient), v))
                .collect();
            ranking.sort_by(|a, b| a.0.total_cmp(&b.0));
            let Some(&(incoming, best)) = ranking.first() else {
                break;
            };
            let slope = incoming - dot(&point, &gradient);
            if slope >= -1e-7 {
                break;
            }
            let mut direction = std::array::from_fn(|i| best[i] - point[i]);
            let mut upper = 1.0;
            let mut gain = -slope * 0.25;
            for &(incoming, to) in ranking.iter().take(3) {
                for &(outgoing, from) in ranking.iter().rev().take(10) {
                    if outgoing <= incoming {
                        break;
                    }
                    let shift = std::array::from_fn(|i| to[i] - from[i]);
                    let limit = self.state.phase.feasible_step(&point, &shift);
                    let potential = (outgoing - incoming) * limit.min(0.25);
                    if potential > gain {
                        direction = shift;
                        gain = potential;
                        upper = limit;
                    }
                }
            }
            // The directional derivative can be steep next to an empty site.
            // Backtrack before polishing the local minimum along that direction.
            let mut step = upper * 0.5;
            while step > 1e-12 && energy(&at(&point, &direction, step)) >= initial {
                step *= 0.5;
            }
            if step <= 1e-12 {
                break;
            }
            let mut low = 0.0;
            let mut high = (step * 2.0).min(upper);
            let mut a = low + (high - low) * 0.381_966_011_250_105;
            let mut b = high - (high - low) * 0.381_966_011_250_105;
            let mut fa = energy(&at(&point, &direction, a));
            let mut fb = energy(&at(&point, &direction, b));
            for _ in 0..21 {
                if fa < fb {
                    high = b;
                    (b, fb) = (a, fa);
                    a = low + (high - low) * 0.381_966_011_250_105;
                    fa = energy(&at(&point, &direction, a));
                } else {
                    low = a;
                    (a, fa) = (b, fb);
                    b = high - (high - low) * 0.381_966_011_250_105;
                    fb = energy(&at(&point, &direction, b));
                }
            }
            let choices = [a, b, (step * 2.0).min(upper), step];
            let (improved, next) = choices
                .into_iter()
                .map(|s| {
                    let next = at(&point, &direction, s);
                    (energy(&next), next)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .expect("four trial points");
            if initial - improved < 1e-9 {
                break;
            }
            point = next;
        }
        point
    }
}

pub(super) struct Amount {
    pub code: String,
    pub fraction: f64,
    pub volume_cm3_per_kg_bulk: Option<f64>,
    pub component_mass: Composition,
    pub populations: Vec<Population>,
}

pub(super) struct Population {
    pub model: String,
    pub fraction: f64,
    pub component_mass: Composition,
    pub endmembers: Vec<(String, f64)>,
}

pub(super) struct Solution {
    pub phases: Vec<Amount>,
    pub gibbs_kj_per_kg: f64,
    pub balance_residual: f64,
    pub tangent_deficit: f64,
    pub refinement_limit: bool,
}

fn branch<'a>(name: &'a str, p: &Proportions) -> &'a str {
    match name {
        "fsp" if p[2] > 0.5 => "afs",
        "fsp" => "pl",
        "mu" | "ma" if p[3] > 0.5 => "pat",
        "mu" | "ma" if p[4] > 0.5 => "ma",
        "mu" | "ma" => "mu",
        "sp" if p[0] + p[1] < 0.5 => "smt",
        "ilm" if (0.45..=0.55).contains(&p[2]) => "hemilm",
        "ilm" if p[2] > 0.55 => "hem",
        _ => name,
    }
}

struct Group<'a> {
    phase: &'a super::thermo::Phase,
    p: Proportions,
    fraction: f64,
    formula_mol: f64,
    volume_cm3_per_kg_bulk: Option<f64>,
    oxide_mass: Composition,
}

pub(super) fn solve(
    data: &Calibration,
    p: f64,
    t: f64,
    bulk: &Composition,
    math: crate::scalar_math::ScalarMath,
) -> Result<Solution, String> {
    let mut columns: Vec<_> = (0..N)
        .map(|i| Column {
            phase: usize::MAX,
            p: Proportions::default(),
            composition: std::array::from_fn(|j| f64::from(j == i)),
            gibbs: ARTIFICIAL_COST,
            kg_per_mol: 1.0,
        })
        .collect();

    let mut phases = Vec::new();
    for state in data.state(p, t, math)? {
        if state.phase.code == "liq" && t < 500.0 {
            continue;
        }
        let vertices: Vec<_> = state
            .phase
            .vertices
            .iter()
            .filter(|&sample| {
                let oxides = state.phase.composition(sample);
                oxides
                    .iter()
                    .zip(bulk)
                    .all(|(part, total)| *total > 0.0 || part.abs() < 1e-11)
            })
            .collect();
        if vertices.is_empty() {
            continue;
        }
        let begin = columns.len();
        let phase = phases.len();
        let mut add = |value| {
            if let Some(column) = Column::new(phase, &state, value) {
                columns.push(column);
            }
        };
        for (i, &a) in vertices.iter().enumerate() {
            add(*a);
            for &b in &vertices[i + 1..] {
                add(mix(a, b, 0.5));
            }
        }
        if vertices.len() > 2 {
            let center = std::array::from_fn(|i| {
                vertices.iter().map(|v| v[i]).sum::<f64>() / vertices.len() as f64
            });
            add(center);
            for &vertex in &vertices {
                add(mix(vertex, &center, 0.25));
                add(mix(vertex, &center, 0.75));
            }
        }
        phases.push(Sampling {
            state,
            vertices,
            coarse: begin..columns.len(),
        });
    }

    let initial_size = columns.len();
    let mut simplex = Simplex::new();
    let mut tangent_deficit = 0.0;
    let mut refinement_limit = false;
    for pass in 0..=MAX_REFINEMENTS {
        let dual = simplex.minimize(bulk, &columns)?;
        tangent_deficit = 0.0;
        let mut additions = Vec::new();
        for (i, phase) in phases
            .iter()
            .enumerate()
            .filter(|(_, p)| p.vertices.len() > 1)
        {
            let reduced = |c: &Column| c.gibbs - dot(&c.composition, &dual);
            let mut seeds: Vec<_> = phase.coarse.clone().collect();
            seeds.extend((initial_size..columns.len()).filter(|&j| columns[j].phase == i));
            seeds.sort_by(|&a, &b| reduced(&columns[a]).total_cmp(&reduced(&columns[b])));
            let mut searched: Vec<Proportions> = Vec::with_capacity(3);
            for j in seeds {
                let start = columns[j].p;
                if searched.iter().any(|old| distance(old, &start) < 0.27) {
                    continue;
                }
                searched.push(start);
                let refined = phase.refine(start, &dual);
                if let Some(column) = Column::new(i, &phase.state, refined) {
                    let deficit = -reduced(&column);
                    tangent_deficit = f64::max(tangent_deficit, deficit);
                    if deficit > SEARCH_TOLERANCE && pass < MAX_REFINEMENTS {
                        additions.push(column);
                    }
                }
                if searched.len() >= 3 {
                    break;
                }
            }
        }
        if additions.is_empty() {
            refinement_limit = tangent_deficit > SEARCH_TOLERANCE;
            break;
        }
        columns.extend(additions);
    }

    let weights = simplex.weights(bulk);
    let mut closed = [0.0; N];
    let mut gibbs_kj_per_kg = 0.0;
    let mut groups: Vec<Group<'_>> = Vec::new();
    for (&j, weight) in simplex.basis.iter().zip(weights) {
        if weight < -BALANCE_TOLERANCE {
            return Err("The calculated assemblage has a negative phase amount.".into());
        }
        if weight <= 1e-12 {
            continue;
        }
        let column = &columns[j];
        if j < N {
            if weight > BALANCE_TOLERANCE {
                return Err(format!(
                    "The available phase models cannot balance {:.5} wt% of {}.",
                    weight * 100.0,
                    OXIDES[j]
                ));
            }
            continue;
        }
        gibbs_kj_per_kg += weight * column.gibbs;
        let state = &phases[column.phase].state;
        let phase = state.phase;
        let formula_mol = weight / column.kg_per_mol;
        let volume = state.molar_volume_cm3(&column.p).map(|v| v * formula_mol);
        let entry = groups.iter().position(|cluster| {
            std::ptr::eq(cluster.phase, phase) && distance(&cluster.p, &column.p) < 0.1
        });
        let group = if let Some(i) = entry {
            &mut groups[i]
        } else {
            groups.push(Group {
                phase,
                p: column.p,
                fraction: 0.0,
                formula_mol: 0.0,
                volume_cm3_per_kg_bulk: Some(0.0),
                oxide_mass: [0.0; N],
            });
            groups.last_mut().expect("just added a phase population")
        };
        group.formula_mol += formula_mol;
        group.p = mix(&group.p, &column.p, formula_mol / group.formula_mol);
        group.fraction += weight;
        group.volume_cm3_per_kg_bulk = group.volume_cm3_per_kg_bulk.zip(volume).map(|(a, b)| a + b);
        for ((part, total), oxide) in group
            .oxide_mass
            .iter_mut()
            .zip(&mut closed)
            .zip(column.composition)
        {
            *part += weight * oxide;
            *total += weight * oxide;
        }
    }
    let residual = closed
        .iter()
        .zip(bulk)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    if residual > BALANCE_TOLERANCE {
        return Err(format!(
            "The calculated assemblage failed oxide mass balance ({residual:.2e} mass fraction)."
        ));
    }
    let mut amounts = std::collections::BTreeMap::<String, Amount>::new();
    for group in groups {
        let code = branch(&group.phase.code, &group.p);
        let amount = amounts.entry(code.to_owned()).or_insert_with(|| Amount {
            code: code.to_owned(),
            fraction: 0.0,
            volume_cm3_per_kg_bulk: Some(0.0),
            component_mass: [0.0; N],
            populations: Vec::new(),
        });
        amount.fraction += group.fraction;
        amount.volume_cm3_per_kg_bulk = amount
            .volume_cm3_per_kg_bulk
            .zip(group.volume_cm3_per_kg_bulk)
            .map(|(a, b)| a + b);
        for (total, part) in amount.component_mass.iter_mut().zip(group.oxide_mass) {
            *total += part;
        }
        amount.populations.push(Population {
            model: group.phase.code.clone(),
            fraction: group.fraction,
            component_mass: group.oxide_mass,
            endmembers: group
                .phase
                .endmembers
                .iter()
                .cloned()
                .zip(group.p)
                .collect(),
        });
    }
    Ok(Solution {
        phases: amounts.into_values().collect(),
        gibbs_kj_per_kg,
        balance_residual: residual,
        tangent_deficit,
        refinement_limit,
    })
}
