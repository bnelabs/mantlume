//! Gibbs minimization by revised simplex and adaptive solid-solution searches.

use super::thermo::{Calibration, Composition, N, Proportions, State, dot};

const ARTIFICIAL_COST: f64 = 100_000.0;
const PIVOT_TOLERANCE: f64 = 1e-10;
const SIMPLEX_TOLERANCE: f64 = 2e-7; // kJ/kg of a pseudocompound
const SEARCH_TOLERANCE: f64 = 0.003; // kJ/kg of a pseudocompound
const MAX_REFINEMENTS: usize = 24;
pub(crate) const BALANCE_TOLERANCE: f64 = 2e-8; // bulk mass fraction

#[derive(Clone)]
struct Column<const M: usize> {
    phase: usize,
    p: Proportions,
    composition: Composition<M>,
    gibbs: f64,
    kg_per_mol: f64,
}

impl<const M: usize> Column<M> {
    fn new(phase: usize, state: &State<'_, M>, p: Proportions) -> Option<Self> {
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

struct Simplex<const M: usize> {
    basis: [usize; M],
    inverse: [Composition<M>; M],
}

impl<const M: usize> Simplex<M> {
    fn new() -> Self {
        Self {
            basis: std::array::from_fn(|i| i),
            inverse: std::array::from_fn(|i| std::array::from_fn(|j| f64::from(i == j))),
        }
    }

    fn weights(&self, target: &Composition<M>) -> Composition<M> {
        self.inverse.each_ref().map(|row| dot(row, target))
    }

    fn dual(&self, columns: &[Column<M>]) -> Composition<M> {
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
        target: &Composition<M>,
        columns: &[Column<M>],
    ) -> Result<Composition<M>, String> {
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
            for i in 0..M {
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

struct Sampling<'a, const M: usize> {
    state: State<'a, M>,
    calibration_phase: usize,
    vertices: Vec<&'a Proportions>,
    coarse: std::ops::Range<usize>,
}

impl<const M: usize> Sampling<'_, M> {
    fn refine(&self, point: Proportions, dual: &Composition<M>) -> Proportions {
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

pub(crate) struct Amount<const M: usize = N> {
    pub code: String,
    pub fraction: f64,
    pub volume_cm3_per_kg_bulk: Option<f64>,
    pub component_mass: Composition<M>,
    pub populations: Vec<Population<M>>,
}

pub(crate) struct Population<const M: usize = N> {
    pub model: String,
    pub fraction: f64,
    pub component_mass: Composition<M>,
    pub endmembers: Vec<(String, f64)>,
}

pub(crate) struct Solution<const M: usize = N> {
    pub phases: Vec<Amount<M>>,
    pub gibbs_kj_per_kg: f64,
    pub balance_residual: f64,
    pub tangent_deficit: f64,
    pub refinement_limit: bool,
    pub active_populations: Vec<ActivePopulation>,
}

/// A selected pseudocompound before nearby compositions are grouped for display.
pub(crate) struct ActivePopulation {
    pub calibration_phase: usize,
    pub composition: Proportions,
    pub formula_mol_per_kg_bulk: f64,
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

struct Group<'a, const M: usize> {
    phase: &'a super::thermo::Phase<M>,
    p: Proportions,
    fraction: f64,
    formula_mol: f64,
    volume_cm3_per_kg_bulk: Option<f64>,
    oxide_mass: Composition<M>,
}

pub(crate) fn solve<const M: usize>(
    data: &Calibration<M>,
    p: f64,
    t: f64,
    bulk: &Composition<M>,
    math: crate::scalar_math::ScalarMath,
) -> Result<Solution<M>, String> {
    solve_equilibrium(data, p, t, bulk, math, false)
}

pub(crate) fn solve_with_populations<const M: usize>(
    data: &Calibration<M>,
    p: f64,
    t: f64,
    bulk: &Composition<M>,
    math: crate::scalar_math::ScalarMath,
) -> Result<Solution<M>, String> {
    solve_equilibrium(data, p, t, bulk, math, true)
}

fn solve_equilibrium<const M: usize>(
    data: &Calibration<M>,
    p: f64,
    t: f64,
    bulk: &Composition<M>,
    math: crate::scalar_math::ScalarMath,
    keep_populations: bool,
) -> Result<Solution<M>, String> {
    let mut columns: Vec<_> = (0..M)
        .map(|i| Column {
            phase: usize::MAX,
            p: Proportions::default(),
            composition: std::array::from_fn(|j| f64::from(j == i)),
            gibbs: ARTIFICIAL_COST,
            kg_per_mol: 1.0,
        })
        .collect();

    let mut phases = Vec::new();
    for (calibration_phase, state) in data.state(p, t, math)?.into_iter().enumerate() {
        if (state.phase.code == "liq" && t < 500.0)
            || state
                .phase
                .required_oxide
                .is_some_and(|index| bulk[index] == 0.0)
        {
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
            calibration_phase,
            vertices,
            coarse: begin..columns.len(),
        });
    }

    let initial_size = columns.len();
    let mut simplex = Simplex::new();
    let mut tangent_deficit = 0.0;
    let mut refinement_limit = false;
    let max_refinements = if data.phases.iter().any(|phase| phase.endmembers.len() > 8) {
        // Large solution models may need extra tangent-plane iterations as trace
        // components enter or leave the active basis. Keep the legacy limit below.
        16 * MAX_REFINEMENTS
    } else {
        MAX_REFINEMENTS
    };
    for pass in 0..=max_refinements {
        let dual = simplex.minimize(bulk, &columns)?;
        tangent_deficit = 0.0;
        let mut additions = Vec::new();
        for (i, phase) in phases
            .iter()
            .enumerate()
            .filter(|(_, p)| p.vertices.len() > 1)
        {
            let reduced = |c: &Column<M>| c.gibbs - dot(&c.composition, &dual);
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
                    if deficit > SEARCH_TOLERANCE && pass < max_refinements {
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
    let mut closed = [0.0; M];
    let mut gibbs_kj_per_kg = 0.0;
    let mut groups: Vec<Group<'_, M>> = Vec::new();
    let mut active_populations = Vec::new();
    for (&j, weight) in simplex.basis.iter().zip(weights) {
        if weight < -BALANCE_TOLERANCE {
            return Err("The calculated assemblage has a negative phase amount.".into());
        }
        if weight <= 1e-12 {
            continue;
        }
        let column = &columns[j];
        if j < M {
            if weight > BALANCE_TOLERANCE {
                return Err(format!(
                    "The available phase models cannot balance {:.5} wt% of {}.",
                    weight * 100.0,
                    data.oxides[j]
                ));
            }
            continue;
        }
        gibbs_kj_per_kg += weight * column.gibbs;
        let sampling = &phases[column.phase];
        let state = &sampling.state;
        let phase = state.phase;
        let formula_mol = weight / column.kg_per_mol;
        if keep_populations {
            active_populations.push(ActivePopulation {
                calibration_phase: sampling.calibration_phase,
                composition: column.p,
                formula_mol_per_kg_bulk: formula_mol,
            });
        }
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
                oxide_mass: [0.0; M],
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
    let mut amounts = std::collections::BTreeMap::<String, Amount<M>>::new();
    for group in groups {
        let code = if data.metapelite_branch_names {
            branch(&group.phase.code, &group.p)
        } else {
            &group.phase.code
        };
        let amount = amounts.entry(code.to_owned()).or_insert_with(|| Amount {
            code: code.to_owned(),
            fraction: 0.0,
            volume_cm3_per_kg_bulk: Some(0.0),
            component_mass: [0.0; M],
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
        active_populations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scalar_math::ScalarMath;

    #[test]
    fn simplex_closes_three_oxides_and_selects_the_lower_energy_phase() {
        let calibration = crate::gibbs::thermo::synthetic_calibration();
        let mut bulk = Composition::default();
        bulk[0] = 0.625;
        bulk[1] = 0.25;
        bulk[10] = 0.125;
        for (temperature, silica_phase, silica_gibbs) in
            [(480.0, "q", -12.0), (620.0, "liq", -60.0)]
        {
            let result =
                solve(&calibration, 0.6, temperature, &bulk, ScalarMath::Portable).unwrap();
            assert!(!result.refinement_limit);
            assert!(result.balance_residual < 1e-12);
            assert_eq!(result.phases.len(), 3);
            for (phase, (code, oxide)) in
                result
                    .phases
                    .iter()
                    .zip([("H2O", 10), ("cor", 1), (silica_phase, 0)])
            {
                assert_eq!(phase.code, code);
                assert!((phase.fraction - bulk[oxide]).abs() < 1e-12);
                assert!((phase.component_mass[oxide] - bulk[oxide]).abs() < 1e-12);
            }
            // At 0.6 GPa the nonconstant pressure terms vanish. The fluid
            // and melt use their own quadratic temperature coefficients.
            let scaled_temperature: f64 = (temperature - 570.0) / 150.0;
            let quadratic = 2.0 * scaled_temperature.powi(2) - 1.0;
            let silica_gibbs = if silica_phase == "liq" {
                silica_gibbs - 0.20 * quadratic
            } else {
                silica_gibbs
            };
            let expected = [(0, silica_gibbs), (1, -25.0), (10, -5.0 - 0.25 * quadratic)]
                .into_iter()
                .map(|(i, gibbs)| bulk[i] * gibbs * 1000.0 / crate::gibbs::thermo::MOLAR_MASS[i])
                .sum::<f64>();
            assert!((result.gibbs_kj_per_kg - expected).abs() < 1e-10);
        }

        bulk[4] = 0.25;
        bulk[1] = 0.0;
        let cannot_balance = solve(&calibration, 0.6, 620.0, &bulk, ScalarMath::Portable)
            .err()
            .unwrap();
        assert!(cannot_balance.contains("FeO"));
    }
}
