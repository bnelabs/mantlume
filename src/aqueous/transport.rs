//! Conservative one-dimensional control volumes with an optional calcite reaction.

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::exp_m1,
    research::{bounded, count, receipt},
    science::bisect,
};

pub(crate) const FORMAT: &str = "reactive-transport-1d-adr/v1";
pub(crate) use super::kinetic_transport::{KINETIC_FORMAT, run_kinetic};

fn slope(a: f64, b: f64, fixed_concentration: bool) -> f64 {
    if a * b > 0.0 {
        let minmod = a.abs().min(b.abs());
        if fixed_concentration {
            (2.0 * minmod).min(0.5 * (a + b).abs()).copysign(a)
        } else {
            minmod.copysign(a)
        }
    } else {
        0.0
    }
}

fn fluxes(
    state: &[f64],
    porosity: &[f64],
    q: f64,
    inlet: f64,
    fixed_concentration: bool,
) -> Vec<f64> {
    let c: Vec<_> = state
        .iter()
        .zip(porosity)
        .map(|(mass, water)| mass / water)
        .collect();
    let mut flux = Vec::with_capacity(c.len() + 1);
    let ghost = if fixed_concentration {
        2.0 * inlet - if q >= 0.0 { c[0] } else { c[c.len() - 1] }
    } else {
        inlet
    };
    flux.push(q * if q >= 0.0 { inlet } else { c[0] });
    for i in 1..c.len() {
        let upwind = if q >= 0.0 {
            let left = if i >= 2 { c[i - 2] } else { ghost };
            c[i - 1] + 0.5 * slope(c[i - 1] - left, c[i] - c[i - 1], fixed_concentration)
        } else {
            let right = c.get(i + 1).copied().unwrap_or(ghost);
            c[i] - 0.5 * slope(c[i] - c[i - 1], right - c[i], fixed_concentration)
        };
        flux.push(q * upwind);
    }
    flux.push(q * if q >= 0.0 { c[c.len() - 1] } else { inlet });
    flux
}

pub(super) fn advect(
    u: &mut [f64],
    water: &[f64],
    q: f64,
    inlet: [f64; 2],
    dt: f64,
    dx: f64,
    fixed_concentration: bool,
) -> f64 {
    if q == 0.0 {
        return 0.0;
    }
    let mu = dt / dx;
    let first = fluxes(u, water, q, inlet[0], fixed_concentration);
    let predictor: Vec<_> = u
        .iter()
        .zip(first.windows(2))
        .map(|(x, f)| x + mu * (f[0] - f[1]))
        .collect();
    let second = fluxes(&predictor, water, q, inlet[1], fixed_concentration);
    for ((u, a), b) in u.iter_mut().zip(first.windows(2)).zip(second.windows(2)) {
        *u += 0.5 * mu * (a[0] - a[1] + b[0] - b[1]);
    }
    0.5 * dt * (first[0] - first[u.len()] + second[0] - second[u.len()])
}

pub(super) fn disperse(
    u: &mut [f64],
    water: &[f64],
    dispersion: f64,
    dt: f64,
    dx: f64,
    concentration_boundary: Option<(usize, f64)>,
) -> f64 {
    if dispersion == 0.0 {
        return 0.0;
    }
    let incoming_rate = |u: &[f64]| {
        concentration_boundary.map_or(0.0, |(cell, value)| {
            2.0 * dispersion * (water[cell] * value - u[cell]) / dx
        })
    };
    let before = incoming_rate(u);
    let mut rhs = vec![(0.0, 0.0); u.len()];
    let face = |i: usize, j: usize| 2.0 * water[i] * water[j] / (water[i] + water[j]);
    let scale = 0.5 * dispersion * dt / (dx * dx);
    for i in 0..u.len() {
        let l = if i > 0 { scale * face(i - 1, i) } else { 0.0 };
        let r = if i + 1 < u.len() {
            scale * face(i, i + 1)
        } else {
            0.0
        };
        let left = i.saturating_sub(1);
        let right = (i + 1).min(u.len() - 1);
        let lo = -l / water[left];
        let hi = -r / water[right];
        let imposed = concentration_boundary
            .filter(|&(cell, _)| cell == i)
            .map(|(_, value)| value);
        let ghost = if imposed.is_some() { 2.0 * scale } else { 0.0 };
        let middle = (l + r) / water[i] + ghost;
        let b = u[i] * (1.0 - middle) - u[left] * lo - u[right] * hi
            + 2.0 * ghost * water[i] * imposed.unwrap_or(0.0);
        let (last_hi, last_b) = if i > 0 { rhs[i - 1] } else { (0.0, 0.0) };
        let inverse = 1.0 / (1.0 + middle - lo * last_hi);
        rhs[i] = (hi * inverse, (b - lo * last_b) * inverse);
    }
    let mut next = 0.0;
    for (cell, (hi, b)) in u.iter_mut().zip(rhs).rev() {
        next = b - hi * next;
        *cell = next;
    }
    0.5 * dt * (before + incoming_rate(u))
}

struct Calcite {
    product: f64,
    rate: f64,
    mineral_bulk: f64,
    molar_volume: Option<f64>,
}

fn fixed_porosity_extent(calcium: f64, carbon: f64, angle: f64, elapsed_rate: f64) -> f64 {
    let span = (calcium - carbon).hypot(2.0 * angle.sqrt());
    let magnitude = calcium + carbon + span;
    let upper = 2.0 * (angle - calcium * carbon) / magnitude;
    let lower = -0.5 * magnitude;
    let decay_loss = -exp_m1(-elapsed_rate * span / angle);
    upper * decay_loss / (-span / lower + (upper / lower) * decay_loss)
}

impl Calcite {
    fn read(input: &Value) -> Result<Self, String> {
        fields(
            input,
            "effective calcite kinetics",
            &[
                "effective_solubility_product_mol2_m6",
                "rate_mol_m3_bulk_s",
                "initial_mineral_mol_m3_bulk",
                "solid_molar_volume_m3_mol",
            ],
        )?;
        Ok(Self {
            product: bounded(input, "effective_solubility_product_mol2_m6", 1e-18, 1e12)?,
            rate: bounded(input, "rate_mol_m3_bulk_s", 0.0, 1e6)?,
            mineral_bulk: bounded(input, "initial_mineral_mol_m3_bulk", 0.0, 30_000.0)?,
            molar_volume: input
                .get("solid_molar_volume_m3_mol")
                .map(|_| bounded(input, "solid_molar_volume_m3_mol", 1e-8, 1e-4))
                .transpose()?,
        })
    }

    fn step(
        &self,
        ions: &mut [Vec<f64>],
        solid: &mut [f64],
        porosity: &mut [f64],
        dt: f64,
    ) -> Result<(), String> {
        for i in 0..solid.len() {
            let c = ions[0][i];
            let d = ions[1][i];
            let water = porosity[i];
            let limit = -c.min(d).max(0.0);
            let transfer = self.rate * dt;
            let kinetic_extent = |porosity: f64| {
                fixed_porosity_extent(c, d, self.product * porosity * porosity, transfer)
            };
            let extent = if let Some(volume) = self.molar_volume {
                // Keep concentration consistent with midpoint pore volume while
                // integrating the stiff transfer at that volume.
                let lower = limit.max((0.01 - water) / volume);
                let upper = solid[i].min((0.95 - water) / volume);
                let residual = |amount: f64| amount - kinetic_extent(water + volume * amount * 0.5);
                let amount = bisect(lower, upper, residual);
                if (amount <= lower && lower > limit && residual(lower) > 1e-12)
                    || (amount >= upper && upper < solid[i] && residual(upper) < -1e-12)
                {
                    return Err("Mineral transfer would move porosity outside 0.01–0.95.".into());
                }
                amount
            } else {
                kinetic_extent(water).clamp(limit, solid[i])
            };
            if let Some(volume) = self.molar_volume {
                let updated = water + volume * extent;
                if !(0.01..=0.95).contains(&updated) {
                    return Err("Mineral transfer would move porosity outside 0.01–0.95.".into());
                }
                porosity[i] = updated;
            }
            ions[0][i] += extent;
            ions[1][i] += extent;
            solid[i] -= extent;
        }
        Ok(())
    }
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "1D reactive transport",
        &[
            "source",
            "length_m",
            "cells",
            "porosity",
            "darcy_flux_m_s",
            "dispersion_m2_s",
            "duration_s",
            "maximum_time_step_s",
            "outputs",
            "components",
            "calcite",
            "inlet_boundary",
            "advection_reconstruction",
            "inlet_ramp_s",
        ],
    )?;
    label(request, "source")?;
    let n = count(request, "cells", 8, 2400)?;
    let phi = bounded(request, "porosity", 0.01, 0.95)?;
    let dx = bounded(request, "length_m", 0.001, 1e7)? / n as f64;
    let q = bounded(request, "darcy_flux_m_s", -1.0, 1.0)?;
    let inlet_boundary = match request.get("inlet_boundary") {
        None => "advective-flux",
        Some(value) => match value.text() {
            Some(name @ ("advective-flux" | "fixed-concentration")) => name,
            _ => return Err("Choose advective-flux or fixed-concentration for the inlet.".into()),
        },
    };
    let d = bounded(request, "dispersion_m2_s", 0.0, 10.0)?;
    let centered = match request
        .get("advection_reconstruction")
        .and_then(Value::text)
    {
        None if request.get("advection_reconstruction").is_none() => false,
        Some("minmod") => false,
        Some("monotonized-central") if inlet_boundary == "fixed-concentration" => true,
        _ => {
            return Err(
                "Use minmod or use monotonized-central with a fixed-concentration inlet.".into(),
            );
        }
    };
    let duration = bounded(request, "duration_s", 1e-3, 1e15)?;
    let inlet_ramp = request
        .get("inlet_ramp_s")
        .map(|_| bounded(request, "inlet_ramp_s", 1e-8, duration))
        .transpose()?;
    let maximum_step = if request.get("maximum_time_step_s").is_some() {
        bounded(request, "maximum_time_step_s", 1e-8, duration)?
    } else {
        duration
    };
    let frames = count(request, "outputs", 2, 100)?;
    let mut names = Vec::new();
    let mut inlet = Vec::new();
    let mut initial_concentration = Vec::new();
    let mut dissolved = Vec::new();
    let mut porosity = vec![phi; n];
    for row in list(field(request, "components")?, "transport components", 1, 16)? {
        fields(
            row,
            "transport component",
            &["name", "initial_mol_m3_water", "inlet_mol_m3_water"],
        )?;
        let name = label(row, "name")?;
        if names.contains(&name) {
            return Err(format!("Duplicate component {name}."));
        }
        let initial = bounded(row, "initial_mol_m3_water", 0.0, 1e5)?;
        initial_concentration.push(initial);
        inlet.push(bounded(row, "inlet_mol_m3_water", 0.0, 1e5)?);
        names.push(name);
        dissolved.push(vec![initial * phi; n]);
    }
    let calcite = request.get("calcite").map(Calcite::read).transpose()?;
    if calcite.is_some() && !names.starts_with(&["Ca", "C"]) {
        return Err("Calcite uses Ca and C as the first two dissolved components.".into());
    }
    if n * frames * names.len() > 1_000_000 {
        return Err("Reduce the number of cells, components or output frames.".into());
    }
    let mut solid = vec![calcite.as_ref().map_or(0.0, |x| x.mineral_bulk); n];
    let mut exchange = vec![0.0; names.len()];
    let stock = |water: &[f64], solid: &[f64], i: usize| {
        dx * (water.iter().sum::<f64>()
            + if i < 2 {
                solid.iter().sum::<f64>()
            } else {
                0.0
            })
    };
    let initial: Vec<_> = dissolved
        .iter()
        .enumerate()
        .map(|(i, water)| stock(water, &solid, i))
        .collect();
    let mut records = Vec::new();
    let mut time = 0.0;
    let mut steps = 0;
    let mut maximum_residual = 0.0_f64;
    let max_ops = 40_000_000 / (n * names.len());
    for frame in 0..frames {
        let end = duration * frame as f64 / (frames - 1) as f64;
        while time < end {
            let minimum = porosity.iter().copied().fold(1.0, f64::min);
            let dt = (end - time)
                .min(maximum_step)
                .min(0.45 * minimum * dx / q.abs())
                .min(0.4 * dx * dx * minimum / (d * phi.max(minimum)));
            if steps >= max_ops || dt <= 0.0 || time + dt == time {
                return Err("The requested duration exceeds the transport step budget at this spacing and velocity.".into());
            }
            if let Some(model) = &calcite {
                model.step(&mut dissolved, &mut solid, &mut porosity, 0.5 * dt)?;
            }
            let minimum = porosity.iter().copied().fold(1.0, f64::min);
            if dt * q.abs() / (minimum * dx) > 0.5 {
                return Err("Reaction changed porosity enough to violate the transport CFL condition. Reduce maximum_time_step_s.".into());
            }
            for (i, component) in dissolved.iter_mut().enumerate() {
                let incoming = |fraction: f64| match inlet_ramp {
                    None => inlet[i],
                    Some(ramp) => {
                        let x = ((time + dt * fraction) / ramp).clamp(0.0, 1.0);
                        let motion = x * x * (3.0 - 2.0 * x);
                        initial_concentration[i] * (1.0 - motion) + inlet[i] * motion
                    }
                };
                let boundary = |fraction| {
                    (inlet_boundary == "fixed-concentration")
                        .then(|| (if q >= 0.0 { 0 } else { n - 1 }, incoming(fraction)))
                };
                exchange[i] += disperse(component, &porosity, d, dt * 0.5, dx, boundary(0.25));
                exchange[i] += advect(
                    component,
                    &porosity,
                    q,
                    [incoming(0.0), incoming(1.0)],
                    dt,
                    dx,
                    centered,
                );
                exchange[i] += disperse(component, &porosity, d, dt * 0.5, dx, boundary(0.75));
            }
            if let Some(model) = &calcite {
                model.step(&mut dissolved, &mut solid, &mut porosity, 0.5 * dt)?;
            }
            time = (time + dt).min(end);
            steps += 1;
        }
        let fields = dissolved
            .iter()
            .zip(&names)
            .enumerate()
            .map(|(i, (mass, &name))| {
                let current = stock(mass, &solid, i);
                let residual = current - initial[i] - exchange[i];
                maximum_residual = maximum_residual.max(residual.abs());
                Value::object([
                    ("name", name.into()),
                    ("inventory_mol_m2", current.into()),
                    ("net_boundary_transfer_mol_m2", exchange[i].into()),
                    ("closure_mol_m2", residual.into()),
                    (
                        "concentration_mol_m3_water",
                        Value::Array(
                            mass.iter()
                                .zip(&porosity)
                                .map(|(m, p)| (m / p).into())
                                .collect(),
                        ),
                    ),
                ])
            })
            .collect();
        records.push(Value::object([
            ("time_s", time.into()),
            ("components", Value::Array(fields)),
            (
                "solid_calcite_mol_m3_bulk",
                Value::Array(solid.iter().copied().map(Value::from).collect()),
            ),
            (
                "porosity",
                Value::Array(porosity.iter().copied().map(Value::from).collect()),
            ),
            (
                "kozeny_carman_permeability_ratio",
                Value::Array(
                    porosity
                        .iter()
                        .map(|p| ((p / phi).powi(3) * ((1.0 - phi) / (1.0 - p)).powi(2)).into())
                        .collect(),
                ),
            ),
        ]));
    }
    Ok(receipt(FORMAT, request, Value::object([
        ("cell_centers_m", Value::Array((0..n).map(|i| ((i as f64 + 0.5) * dx).into()).collect())),
        ("time_steps", (steps as f64).into()), ("maximum_closure_residual_mol_m2", maximum_residual.into()),
        ("frames", Value::Array(records)),
        ("inlet_boundary", inlet_boundary.into()),
        ("scope", "Prescribed Darcy flux with an advective-only or fixed-concentration inlet and a zero-dispersion-flux outlet. The calcite term uses an effective fixed-water-chemistry solubility product and first-order kinetic affinity. The permeability ratio reports volume feedback at the prescribed flow.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stratified_porosity_diffusion_and_advection_conserve_mass() {
        let phi = [0.1, 0.2, 0.3, 0.4, 0.5];
        let mut u = [0.5, 0.15, 0.03, 0.0, 0.0];
        let before = u.iter().sum::<f64>();
        disperse(&mut u, &phi, 0.007, 0.5, 0.1, None);
        assert!((u.iter().sum::<f64>() - before).abs() < 1e-14);
        let exchange = advect(&mut u, &phi, 0.001, [2.0; 2], 0.5, 0.1, false);
        assert!(((u.iter().sum::<f64>() - before) * 0.1 - exchange).abs() < 1e-14);
    }

    #[test]
    fn fixed_concentration_inlet_matches_ogata_banks() {
        let request = crate::json::parse(
            r#"{
                "source":"Ogata and Banks 1961 analytical solution, USGS PP 411-A",
                "length_m":10,"cells":200,"porosity":0.25,"darcy_flux_m_s":0.0025,
                "dispersion_m2_s":0.005,"duration_s":250,"outputs":2,
                "inlet_boundary":"fixed-concentration",
                "components":[{"name":"tracer","initial_mol_m3_water":0,"inlet_mol_m3_water":1}]
            }"#,
        )
        .unwrap();
        let report = run(&request).unwrap();
        let result = field(&report, "result").unwrap();
        let final_frame = &list(field(result, "frames").unwrap(), "frames", 2, 2).unwrap()[1];
        let tracer = &list(field(final_frame, "components").unwrap(), "tracer", 1, 1).unwrap()[0];
        let profile = list(
            field(tracer, "concentration_mol_m3_water").unwrap(),
            "profile",
            200,
            200,
        )
        .unwrap();
        // Ogata–Banks with v=0.01 m/s and D=0.005 m²/s, at cell centers.
        for (i, expected) in [
            (20, 0.9247120684041465),
            (40, 0.7389381213958033),
            (50, 0.6093434682139859),
            (60, 0.4707153567277401),
            (80, 0.22504361750955953),
            (100, 0.07763829363326123),
        ] {
            let difference = (profile[i].number().unwrap() - expected).abs();
            assert!(difference < 0.002, "cell {i}, absolute error {difference}");
        }
        let closure = field(result, "maximum_closure_residual_mol_m2").unwrap();
        assert!(closure.number().unwrap() < 1e-12);
    }

    #[test]
    fn reactive_front_conserves_inventory_and_refines_behind_the_front() {
        let request = crate::json::parse(
            r#"{
                "source":"Exact reaction along non-dispersive characteristics",
                "length_m":20,"cells":100,"porosity":0.25,"darcy_flux_m_s":0.0025,
                "dispersion_m2_s":0,"duration_s":800,"outputs":2,
                "components":[
                    {"name":"Ca","initial_mol_m3_water":1,"inlet_mol_m3_water":0},
                    {"name":"C","initial_mol_m3_water":1,"inlet_mol_m3_water":0}
                ],
                "calcite":{"effective_solubility_product_mol2_m6":1,
                          "rate_mol_m3_bulk_s":0.0025,"initial_mineral_mol_m3_bulk":10}
            }"#,
        )
        .unwrap();
        let error = |cells: f64| {
            let Value::Object(mut input) = request.clone() else {
                panic!("expected a request object");
            };
            input.insert("cells".into(), cells.into());
            let report = run(&Value::Object(input)).unwrap();
            let result = field(&report, "result").unwrap();
            let closure = field(result, "maximum_closure_residual_mol_m2").unwrap();
            assert!(closure.number().unwrap() < 2e-12);
            let final_frame = &list(field(result, "frames").unwrap(), "frames", 2, 2).unwrap()[1];
            let tracer = &list(
                field(final_frame, "components").unwrap(),
                "components",
                2,
                2,
            )
            .unwrap()[0];
            let profile = list(
                field(tracer, "concentration_mol_m3_water").unwrap(),
                "profile",
                1,
                2400,
            )
            .unwrap();
            let centers = list(
                field(result, "cell_centers_m").unwrap(),
                "positions",
                1,
                2400,
            )
            .unwrap();
            profile
                .iter()
                .zip(centers)
                .filter_map(|(c, x)| {
                    let x = x.number().unwrap();
                    (0.8..=4.0)
                        .contains(&x)
                        .then(|| (c.number().unwrap() - x.tanh()).abs())
                })
                .fold(0.0, f64::max)
        };
        // Darcy flux / porosity and rate / porosity both equal 0.01 in SI.
        // The step at x=8 m is outside the smooth, reacting comparison interval.
        let coarse = error(100.0);
        let fine = error(200.0);
        assert!(fine < 0.003 && coarse / fine > 3.0, "{coarse}, {fine}");
    }
}
