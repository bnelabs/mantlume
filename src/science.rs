//! Buffered calcite speciation and reaction kinetics. Concentrations are mol/kg water.

use crate::autodiff::Dual;
use std::error::Error;
use std::fmt;

// PHREEQC phreeqc.dat reactions at 25 °C. See docs/wiki/Methods.md.
const LOG_K_BICARBONATE: f64 = 10.329;
const LOG_K_DISSOLVED_CO2: f64 = 16.681;
const LOG_BETA_CA_CO3: f64 = 3.224;
const LOG_K_CA_HCO3: f64 = 6.270;
const LOG_K_CA_OH: f64 = -12.78;
const LOG_K_CALCITE: f64 = -8.450;
const DAVIES_A: f64 = 0.509;

pub const MODEL: &str = "calcite-buffered-25c/v1";
pub const THERMAL_MODEL: &str = "calcite-buffered-thermal/v1";
pub(crate) const TANGENT_MODEL: &str = "calcite-buffered-fixed-step-tangent/v1";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scenario {
    pub ph: f64,
    pub calcium: f64,
    pub carbon: f64,
    pub ionic_strength: f64,
    pub calcite: f64,
    pub area: f64,
    pub rate: f64,
    pub hours: f64,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            ph: 7.65,
            calcium: 0.00045,
            carbon: 0.0012,
            ionic_strength: 0.01,
            calcite: 0.004,
            area: 1.1,
            rate: 2.8e-8,
            hours: 24.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ModelError(pub String);

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl Error for ModelError {}

impl Scenario {
    pub fn validate(self) -> Result<Self, ModelError> {
        for (label, value, low, high) in [
            ("pH", self.ph, 4.0, 10.0),
            ("Total calcium", self.calcium, 0.0, 0.05),
            ("Total inorganic carbon", self.carbon, 0.0, 0.05),
            ("Ionic strength", self.ionic_strength, 0.0, 0.1),
            ("Calcite inventory", self.calcite, 0.0, 0.05),
            ("Reactive surface area", self.area, 0.0, 1000.0),
            ("Rate constant", self.rate, 0.0, 0.001),
            ("Duration in hours", self.hours, 0.001, 720.0),
        ] {
            if !value.is_finite() || !(low..=high).contains(&value) {
                return Err(ModelError(format!(
                    "{label} must be between {low} and {high}."
                )));
            }
        }
        if self.calcium + self.calcite > 0.05 || self.carbon + self.calcite > 0.05 {
            return Err(ModelError(
                "The maximum dissolved calcium and inorganic carbon must each stay within 0.05 mol/kg water.".into(),
            ));
        }
        Ok(self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Species {
    pub free_calcium: f64,
    pub dissolved_co2: f64,
    pub bicarbonate: f64,
    pub carbonate: f64,
    pub calcium_carbonate: f64,
    pub calcium_bicarbonate: f64,
    pub calcium_hydroxide: f64,
    pub saturation: f64,
}

impl Species {
    pub fn si(self) -> Option<f64> {
        (self.saturation > 0.0).then(|| self.saturation.log10())
    }

    pub fn total_carbon(self) -> f64 {
        self.dissolved_co2
            + self.bicarbonate
            + self.carbonate
            + self.calcium_carbonate
            + self.calcium_bicarbonate
    }

    pub fn total_calcium(self) -> f64 {
        self.free_calcium
            + self.calcium_carbonate
            + self.calcium_bicarbonate
            + self.calcium_hydroxide
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub hours: f64,
    pub calcium: f64,
    pub carbon: f64,
    pub remaining_calcite: f64,
    pub dissolved: f64,
    pub species: Species,
}

#[derive(Clone, Debug)]
pub struct Run {
    pub input: Scenario,
    pub points: Vec<Point>,
    pub temperature_c: Option<f64>,
}

impl Run {
    pub fn model(&self) -> &'static str {
        if self.temperature_c.is_some() {
            THERMAL_MODEL
        } else {
            MODEL
        }
    }
}

fn pow10(x: f64) -> f64 {
    10.0_f64.powf(x)
}

pub(crate) fn gamma(ionic_strength: f64, charge: f64, davies_a: f64) -> f64 {
    let root = ionic_strength.sqrt();
    pow10(-davies_a * charge * charge * (root / (1.0 + root) - 0.3 * ionic_strength))
}

pub(crate) fn analytical_log_k(kelvin: f64, [a, b, c, d, e, f]: [f64; 6]) -> f64 {
    a + b * kelvin + c / kelvin + d * kelvin.log10() + e / kelvin.powi(2) + f * kelvin.powi(2)
}

pub(crate) fn davies_at(celsius: f64) -> Result<f64, ModelError> {
    if !(5.0..=60.0).contains(&celsius) {
        return Err(ModelError(
            "Use a liquid-water temperature from 5 to 60 °C.".into(),
        ));
    }
    let dielectric = |t: f64| 87.740 - 0.40008 * t + 9.398e-4 * t.powi(2) - 1.410e-6 * t.powi(3);
    Ok(DAVIES_A
        * (water_density(celsius) / water_density(25.0)).sqrt()
        * (dielectric(25.0) * 298.15 / (dielectric(celsius) * (celsius + 273.15))).powf(1.5))
}

#[derive(Clone, Copy)]
struct Thermodynamics {
    bicarbonate: f64,
    dissolved_co2: f64,
    calcium_carbonate: f64,
    calcium_bicarbonate: f64,
    calcite: f64,
    davies_a: f64,
}

impl Thermodynamics {
    const REFERENCE: Self = Self {
        bicarbonate: LOG_K_BICARBONATE,
        dissolved_co2: LOG_K_DISSOLVED_CO2,
        calcium_carbonate: LOG_BETA_CA_CO3,
        calcium_bicarbonate: LOG_K_CA_HCO3,
        calcite: LOG_K_CALCITE,
        davies_a: DAVIES_A,
    };

    fn thermal(celsius: f64) -> Result<Self, ModelError> {
        // PHREEQC 3.8.6 phreeqc.dat analytical expressions, T in kelvin.
        let kelvin = celsius + 273.15;
        let davies_a = davies_at(celsius)?;
        let log_k = |[a, b, c, d, e]: [f64; 5]| analytical_log_k(kelvin, [a, b, c, d, e, 0.0]);
        Ok(Self {
            bicarbonate: log_k([107.8871, 0.03252849, -5151.79, -38.92561, 563713.9]),
            dissolved_co2: log_k([464.1965, 0.09344813, -26986.16, -165.75951, 2248628.9]),
            calcium_carbonate: log_k([-1228.732, -0.29944, 35512.75, 485.818, 0.0]),
            calcium_bicarbonate: log_k([-6.009, 0.03377, 2044.0, 0.0, 0.0]),
            calcite: log_k([17.118, -0.046528, -3496.0, 0.0, 0.0]),
            davies_a,
        })
    }
}

fn water_density(celsius: f64) -> f64 {
    // Pure liquid water at 1 atm, 5 °C through 60 °C in 5 °C steps.
    const KG_PER_M3: [f64; 12] = [
        999.97, 999.70, 999.10, 998.21, 997.05, 995.65, 994.03, 992.22, 990.21, 988.04, 985.69,
        983.20,
    ];
    let index = celsius / 5.0 - 1.0;
    let low = (index as usize).min(KG_PER_M3.len() - 2);
    KG_PER_M3[low] + (index - low as f64) * (KG_PER_M3[low + 1] - KG_PER_M3[low])
}

#[derive(Clone, Copy)]
struct Equilibria {
    co2: f64,
    carbonate: f64,
    bind_carbonate: f64,
    bind_bicarbonate: f64,
    bind_hydroxide: f64,
    gamma2: f64,
    k_calcite: f64,
}

impl Equilibria {
    fn new(condition: Scenario, thermo: Thermodynamics) -> Self {
        let a_h = pow10(-condition.ph);
        let gamma1 = gamma(condition.ionic_strength, 1.0, thermo.davies_a);
        let gamma2 = gamma(condition.ionic_strength, 2.0, thermo.davies_a);
        let carbonate = gamma1 / (gamma2 * a_h * pow10(thermo.bicarbonate));
        Self {
            co2: gamma1 * a_h * pow10(thermo.dissolved_co2 - thermo.bicarbonate),
            carbonate,
            bind_carbonate: gamma2 * gamma2 * carbonate * pow10(thermo.calcium_carbonate),
            bind_bicarbonate: gamma2 * pow10(thermo.calcium_bicarbonate - thermo.bicarbonate),
            bind_hydroxide: gamma2 * pow10(LOG_K_CA_OH) / (gamma1 * a_h),
            gamma2,
            k_calcite: pow10(thermo.calcite),
        }
    }

    fn species(self, calcium: f64, carbon: f64) -> Species {
        let inventory = |bicarbonate| {
            let calcium_carbonate = self.bind_carbonate * bicarbonate;
            let calcium_bicarbonate = self.bind_bicarbonate * bicarbonate;
            let free_calcium =
                calcium / (1.0 + self.bind_hydroxide + calcium_carbonate + calcium_bicarbonate);
            let carbonate = self.carbonate * bicarbonate;
            Species {
                free_calcium,
                dissolved_co2: self.co2 * bicarbonate,
                bicarbonate,
                carbonate,
                calcium_carbonate: calcium_carbonate * free_calcium,
                calcium_bicarbonate: calcium_bicarbonate * free_calcium,
                calcium_hydroxide: self.bind_hydroxide * free_calcium,
                saturation: (self.gamma2 * self.gamma2 * free_calcium * carbonate) / self.k_calcite,
            }
        };
        let maximum = carbon / (1.0 + self.co2 + self.carbonate);
        let bicarbonate = bisect(0.0, maximum, |b| inventory(b).total_carbon() - carbon);
        inventory(bicarbonate)
    }
}

struct TangentEquilibrium {
    dissolved_carbon: Dual,
    carbonate: Dual,
    binding: Dual,
    uncomplexed: Dual,
    activity_scale: f64,
}

impl TangentEquilibrium {
    fn new(input: Scenario, ph_derivative: f64) -> Self {
        let equilibrium = Equilibria::new(input, Thermodynamics::REFERENCE);
        let log_ten = std::f64::consts::LN_10;
        let carbonate = Dual::new(
            equilibrium.carbonate,
            log_ten * equilibrium.carbonate * ph_derivative,
        );
        let co2 = Dual::new(equilibrium.co2, -log_ten * equilibrium.co2 * ph_derivative);
        Self {
            dissolved_carbon: co2 + carbonate + 1.0,
            carbonate,
            binding: Dual::new(
                equilibrium.bind_carbonate,
                log_ten * equilibrium.bind_carbonate * ph_derivative,
            ) + equilibrium.bind_bicarbonate,
            uncomplexed: Dual::new(
                equilibrium.bind_hydroxide,
                log_ten * equilibrium.bind_hydroxide * ph_derivative,
            ) + 1.0,
            activity_scale: equilibrium.gamma2.powi(2) / equilibrium.k_calcite,
        }
    }

    fn saturation(&self, input: Scenario, extent: Dual) -> Dual {
        let calcium = extent + input.calcium;
        let carbon = extent + input.carbon;
        let linear = self.dissolved_carbon * self.uncomplexed + self.binding * (calcium - carbon);
        let leading = self.dissolved_carbon * self.binding;
        let inventory = carbon * self.uncomplexed;
        let radical = (linear * linear + leading * inventory * 4.0).sqrt();
        let bicarbonate = if linear.val >= 0.0 {
            inventory * 2.0 / (linear + radical)
        } else {
            (radical - linear) / (leading * 2.0)
        };
        calcium / (self.uncomplexed + self.binding * bicarbonate)
            * self.carbonate
            * bicarbonate
            * self.activity_scale
    }
}

/// Fixed-step backward Euler with implicit differentiation at a converged root.
/// The seed order is rate, area and buffered pH. Hard inventory bounds have zero
/// tangent on their active side.
pub(crate) fn tangent_trajectory(
    input: Scenario,
    times_hours: &[f64],
    steps_per_interval: usize,
    seed: [f64; 3],
) -> Result<Vec<Dual>, ModelError> {
    let input = input.validate()?;
    let [rate, area, ph] = seed;
    let mobility = Dual::new(input.rate, rate) * Dual::new(input.area, area);
    let model = TangentEquilibrium::new(input, ph);
    let primal = TangentEquilibrium::new(input, 0.0);
    let lower = -input.calcium.min(input.carbon);
    let upper = input.calcite;
    let mut last = Dual::from(0.0);
    let mut time = 0.0;
    let mut results = Vec::with_capacity(times_hours.len());
    for &end in times_hours {
        if !(time..=input.hours).contains(&end) {
            return Err(ModelError(
                "Use increasing observation times within the scenario duration.".into(),
            ));
        }
        if end > time {
            let dt = (end - time) * 3600.0 / steps_per_interval as f64;
            for _ in 0..steps_per_interval {
                let weight = mobility * dt;
                let residual = |x: f64| {
                    x - last.val + weight.val * (primal.saturation(input, x.into()).val - 1.0)
                };
                let next = bisect(lower, upper, residual);
                let derivative = if next <= lower || next >= upper || seed == [0.0; 3] {
                    0.0
                } else {
                    let slope = primal.saturation(input, Dual::new(next, 1.0)).der;
                    let forcing = weight * (model.saturation(input, next.into()) - 1.0);
                    (last.der - forcing.der) / (1.0 + weight.val * slope)
                };
                last = Dual::new(next, derivative);
            }
        }
        results.push(last);
        time = end;
    }
    Ok(results)
}

/// Locate an increasing residual's zero or the nearest feasible bound.
pub(crate) fn bisect(mut lower: f64, mut upper: f64, residual: impl Fn(f64) -> f64) -> f64 {
    if lower == upper || residual(lower) >= 0.0 {
        return lower;
    }
    if residual(upper) <= 0.0 {
        return upper;
    }
    for _ in 0..56 {
        let middle = (lower + upper) * 0.5;
        if residual(middle) < 0.0 {
            lower = middle;
        } else {
            upper = middle;
        }
    }
    (lower + upper) * 0.5
}

/// Reactive affinity integrated with bounded implicit Euler and step doubling.
pub fn simulate(input: Scenario, frames: usize) -> Result<Run, ModelError> {
    integrate(input, frames, Thermodynamics::REFERENCE, None)
}

pub fn simulate_thermal(
    input: Scenario,
    temperature_c: f64,
    frames: usize,
) -> Result<Run, ModelError> {
    integrate(
        input,
        frames,
        Thermodynamics::thermal(temperature_c)?,
        Some(temperature_c),
    )
}

fn integrate(
    input: Scenario,
    frames: usize,
    thermo: Thermodynamics,
    temperature_c: Option<f64>,
) -> Result<Run, ModelError> {
    let input = input.validate()?;
    if !(2..=721).contains(&frames) {
        return Err(ModelError("Choose between 2 and 721 output frames.".into()));
    }
    let equilibrium = Equilibria::new(input, thermo);
    let at = |extent: f64| {
        equilibrium.species(
            (input.calcium + extent).max(0.0),
            (input.carbon + extent).max(0.0),
        )
    };
    let affinity = |extent| at(extent).saturation - 1.0;
    let eq_extent = bisect(-input.calcium.min(input.carbon), input.calcite, affinity);
    let mobility = input.rate * input.area;
    let implicit = |last: f64, step: f64| {
        if mobility == 0.0 || (eq_extent - last).abs() < 1e-14 {
            return last;
        }
        bisect(last.min(eq_extent), last.max(eq_extent), |next| {
            next - last + step * mobility * affinity(next)
        })
    };

    let mut time = 0.0;
    let mut state = 0.0;
    let interval = input.hours * 3600.0 / (frames - 1) as f64;
    let mut step = interval;
    let mut attempts = 0;
    let mut points = Vec::with_capacity(frames);
    for frame in 0..frames {
        let end = interval * frame as f64;
        while time < end {
            let h = step.min(end - time);
            let full = implicit(state, h);
            let half = implicit(implicit(state, h / 2.0), h / 2.0);
            let error = (half - full).abs();
            let tolerance = 1e-10 + 5e-5 * state.abs().max(half.abs());
            attempts += 1;
            if attempts > 35_000 {
                return Err(ModelError(
                    "The reaction integrator exceeded its step limit.".into(),
                ));
            }
            if error <= tolerance || h <= 1e-6 {
                state = half;
                time = (time + h).min(end);
            }
            let factor = if error == 0.0 {
                2.0
            } else {
                (0.9 * (tolerance / error).sqrt()).clamp(0.25, 2.0)
            };
            step = (h * factor).min(interval);
        }
        points.push(Point {
            hours: end / 3600.0,
            calcium: (input.calcium + state).max(0.0),
            carbon: (input.carbon + state).max(0.0),
            remaining_calcite: (input.calcite - state).max(0.0),
            dissolved: state,
            species: at(state),
        });
    }
    Ok(Run {
        input,
        points,
        temperature_c,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_cases_match_independent_reaction_directions_and_extent() {
        let input = Scenario {
            ph: 8.15,
            ..Scenario::default()
        };
        for (temperature, independent_extent) in [
            (15.0, 0.000_347_181_258_894_059),
            (50.0, -0.000_122_301_537_654_964),
        ] {
            let run = simulate_thermal(input, temperature, 41).unwrap();
            let final_point = run.points.last().unwrap();
            assert!(final_point.dissolved * independent_extent > 0.0);
            assert!((final_point.dissolved - independent_extent).abs() < 2e-7);
            for row in run.points {
                assert!((row.species.total_calcium() - row.calcium).abs() < 2e-13);
                assert!((row.species.total_carbon() - row.carbon).abs() < 2e-13);
                assert!(
                    (row.remaining_calcite + row.calcium - input.calcite - input.calcium).abs()
                        < 2e-13
                );
                assert!(
                    (row.remaining_calcite + row.carbon - input.calcite - input.carbon).abs()
                        < 2e-13
                );
            }
        }
        assert!(simulate_thermal(input, 61.0, 41).is_err());
    }

    #[test]
    fn reference_agrees_with_independent_free_carbonate_rk4() {
        let run = simulate(Scenario::default(), 121).unwrap();
        let initial = run.points[0];
        let final_point = run.points.last().unwrap();
        assert!((initial.species.si().unwrap() + 0.742_240_919_865).abs() < 1e-10);
        assert!((final_point.dissolved - 0.000_890_526_677_752).abs() < 1.0e-6);
        assert!((final_point.species.si().unwrap() + 0.028_638_034_149).abs() < 5.0e-4);
    }

    #[test]
    fn carbonate_species_close_both_mass_balances() {
        let run = simulate(Scenario::default(), 25).unwrap();
        for row in &run.points {
            assert!((row.species.total_carbon() - row.carbon).abs() < 2e-13);
            assert!((row.species.total_calcium() - row.calcium).abs() < 2e-13);
            assert!(
                (row.remaining_calcite + row.calcium - run.input.calcite - run.input.calcium).abs()
                    < 2e-13
            );
        }
    }

    #[test]
    fn zero_rate_does_not_react_and_mineral_supply_is_respected() {
        let input = Scenario {
            rate: 0.0,
            ..Scenario::default()
        };
        let run = simulate(input, 5).unwrap();
        assert!(run.points.iter().all(|p| p.dissolved == 0.0));
        let input = Scenario {
            ph: 6.1,
            calcite: 0.00001,
            ..Scenario::default()
        };
        let run = simulate(input, 25).unwrap();
        assert!((run.points.last().unwrap().dissolved - input.calcite).abs() < 1e-12);
    }

    #[test]
    fn supersaturation_relaxes_by_precipitation() {
        let input = Scenario {
            ph: 8.4,
            calcium: 0.002,
            carbon: 0.004,
            ..Scenario::default()
        };
        let run = simulate(input, 24).unwrap();
        assert!(run.points[0].species.saturation > 1.0);
        assert!(run.points.last().unwrap().dissolved < 0.0);
        assert!(run.points.last().unwrap().species.saturation >= 1.0 - 1e-9);
    }

    #[test]
    fn output_sampling_has_limited_effect_on_the_solution() {
        let coarse = simulate(Scenario::default(), 9).unwrap();
        let fine = simulate(Scenario::default(), 95).unwrap();
        assert!(
            (coarse.points.last().unwrap().dissolved - fine.points.last().unwrap().dissolved).abs()
                < 5e-7
        );
    }
}
