//! Bounded modified Gaussian absorption fitting of laboratory reflectance spectra.

use super::unconstrained;
use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, receipt},
};

pub(crate) const FORMAT: &str = "palikoi-modified-gaussian-spectrum/1";
const FWHM_TO_SIGMA: f64 = 2.3548200450309493;

struct Data {
    wavelength: Vec<f64>,
    log_reflectance: Vec<f64>,
    coordinate: Vec<f64>,
    weight: Vec<f64>,
    nu_middle: f64,
    nu_half_range: f64,
}

impl Data {
    fn read(request: &Value, size: usize) -> Result<Self, String> {
        let mut wavelength = Vec::new();
        let mut log_reflectance = Vec::new();
        let mut weight = Vec::new();
        for row in list(
            field(request, "spectrum")?,
            "spectral samples",
            size * 2,
            2048,
        )? {
            fields(
                row,
                "reflectance sample",
                &["wavelength_um", "reflectance", "sigma_log_reflectance"],
            )?;
            wavelength.push(bounded(row, "wavelength_um", 0.1, 100.0)?);
            log_reflectance.push(ln(bounded(row, "reflectance", 1e-8, 2.0)?));
            let sigma = if row.get("sigma_log_reflectance").is_some() {
                bounded(row, "sigma_log_reflectance", 1e-6, 10.0)?
            } else {
                1.0
            };
            weight.push(1.0 / sigma);
        }
        if wavelength.windows(2).any(|pair| pair[1] - pair[0] < 1e-8) {
            return Err("Wavelengths must be strictly increasing.".into());
        }
        let short = wavelength[0].recip();
        let long = wavelength[wavelength.len() - 1].recip();
        let nu_middle = 0.5 * (short + long);
        let nu_half_range = 0.5 * (short - long);
        let coordinate = wavelength
            .iter()
            .map(|x| (x.recip() - nu_middle) / nu_half_range)
            .collect();
        Ok(Self {
            wavelength,
            log_reflectance,
            weight,
            coordinate,
            nu_middle,
            nu_half_range,
        })
    }

    fn evaluate(&self, p: &[f64], mut jacobian: Option<&mut [Vec<f64>]>) -> Vec<f64> {
        self.wavelength
            .iter()
            .enumerate()
            .map(|(i, &wavelength)| {
                let x = self.coordinate[i];
                let shape = 1.0 + p[1] * x;
                let mut modeled = p[0] + ln(shape);
                if let Some(cols) = jacobian.as_deref_mut() {
                    cols[0][i] = self.weight[i];
                    cols[1][i] = self.weight[i] * x / shape;
                }
                for (j, band) in p[2..].as_chunks::<3>().0.iter().enumerate() {
                    let sigma = exp(band[1]) / FWHM_TO_SIGMA;
                    let z = (wavelength - band[0]) / sigma;
                    let band_shape = exp(-0.5 * z * z);
                    let absorption = band[2] * band_shape;
                    modeled += absorption;
                    if let Some(cols) = jacobian.as_deref_mut() {
                        let base = 2 + 3 * j;
                        cols[base][i] = self.weight[i] * absorption * z / sigma;
                        cols[base + 1][i] = self.weight[i] * absorption * z * z;
                        cols[base + 2][i] = self.weight[i] * band_shape;
                    }
                }
                modeled
            })
            .collect()
    }

    fn residuals(&self, modeled: &[f64]) -> Vec<f64> {
        self.log_reflectance
            .iter()
            .zip(modeled)
            .zip(&self.weight)
            .map(|((&observed, &fit), &weight)| (observed - fit) * weight)
            .collect()
    }
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "modified Gaussian fit",
        &["source", "spectrum", "bands"],
    )?;
    label(request, "source")?;
    let bands = list(field(request, "bands")?, "absorption bands", 1, 8)?;
    let size = 2 + bands.len() * 3;
    let data = Data::read(request, size)?;
    let mut parameters = vec![
        data.log_reflectance.iter().copied().fold(-18.5, f64::max),
        0.0,
    ];
    let mut bounds = vec![(-18.5, ln(2.0)), (-0.95, 0.95)];
    let mut names = Vec::new();
    for row in bands {
        fields(
            row,
            "initial spectral band",
            &[
                "name",
                "center_um",
                "fwhm_um",
                "strength_log_reflectance",
                "minimum_center_um",
                "maximum_center_um",
            ],
        )?;
        let name = label(row, "name")?;
        if names.contains(&name) {
            return Err(format!("Duplicate band name {name}."));
        }
        names.push(name);
        let low = bounded(row, "minimum_center_um", 0.1, 99.99)?;
        let high = bounded(row, "maximum_center_um", low + 1e-5, 100.0)?;
        parameters.extend([
            bounded(row, "center_um", low, high)?,
            ln(bounded(row, "fwhm_um", 0.0001, 20.0)?),
            bounded(row, "strength_log_reflectance", -20.0, -1e-8)?,
        ]);
        bounds.extend([(low, high), (ln(0.0001), ln(20.0)), (-20.0, 0.0)]);
    }
    let score = |residuals: &[f64]| super::dot(residuals, residuals);
    let mut modeled = data.evaluate(&parameters, None);
    let mut error = score(&data.residuals(&modeled));
    let initial_error = error;
    let mut damping: f64 = 0.001;
    let mut converged = false;
    let mut iterations = 0;
    let n = modeled.len();
    let active = vec![true; size];
    for step in 1..=200 {
        iterations = step;
        let mut jacobian = vec![vec![0.0; n + size]; size];
        let current = data.evaluate(&parameters, Some(&mut jacobian));
        let mut target = data.residuals(&current);
        target.resize(n + size, 0.0);
        for (i, col) in jacobian.iter_mut().enumerate() {
            col[n + i] = (damping * super::dot(&col[..n], &col[..n]).max(1e-12)).sqrt();
        }
        let update = unconstrained(&jacobian, &target, &active)?;
        let trial: Vec<_> = parameters
            .iter()
            .zip(update)
            .zip(&bounds)
            .map(|((&base, step), &(low, high))| (base + step).clamp(low, high))
            .collect();
        let next = data.evaluate(&trial, None);
        let next_error = score(&data.residuals(&next));
        if next_error <= error {
            let improvement = error - next_error;
            modeled = next;
            parameters = trial;
            error = next_error;
            damping = (damping * 0.3).max(1e-12);
            if improvement <= 1e-10 * error.max(1e-10) {
                converged = true;
                break;
            }
        } else {
            damping *= 8.0;
            if damping > 1e18 {
                break;
            }
        }
    }
    let bands = names
        .iter()
        .zip(parameters[2..].as_chunks::<3>().0)
        .map(|(&name, band)| {
            Value::object([
                ("name", name.into()),
                ("center_um", band[0].into()),
                ("fwhm_um", exp(band[1]).into()),
                ("strength_log_reflectance", band[2].into()),
            ])
        })
        .collect();
    let mut residual_square = 0.0;
    let spectrum = data
        .wavelength
        .iter()
        .zip(data.log_reflectance)
        .zip(modeled)
        .map(|((&wavelength, observed), fit)| {
            residual_square += (observed - fit).powi(2);
            Value::object([
                ("wavelength_um", wavelength.into()),
                ("fitted_reflectance", exp(fit).into()),
                ("residual_log_reflectance", (observed - fit).into()),
            ])
        })
        .collect();
    let continuum = exp(parameters[0]);
    let slope = continuum * parameters[1] / data.nu_half_range;
    Ok(receipt(
        FORMAT,
        request,
        Value::object([
            ("bands", Value::Array(bands)),
            ("spectrum", Value::Array(spectrum)),
            (
                "continuum_reflectance_intercept",
                (continuum - slope * data.nu_middle).into(),
            ),
            ("continuum_reflectance_slope_per_inverse_um", slope.into()),
            (
                "rmse_log_reflectance",
                (residual_square / n as f64).sqrt().into(),
            ),
            ("initial_weighted_squared_error", initial_error.into()),
            ("weighted_squared_error", error.into()),
            ("iterations", (iterations as f64).into()),
            ("converged", Value::Bool(converged)),
            ("citation", "https://doi.org/10.1029/JB095iB05p06955".into()),
        ]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_broad_supercam_dourbes_absorption() {
        let input = crate::json::parse(include_str!(
            "../../tests/fixtures/supercam-dourbes-mgm.json"
        ))
        .unwrap();
        let report = run(&input).unwrap();
        let fit = field(&report, "result").unwrap();
        assert_eq!(fit.get("converged"), Some(&Value::Bool(true)));
        let band = &list(field(fit, "bands").unwrap(), "Dourbes band", 1, 1).unwrap()[0];
        assert!(
            field(band, "strength_log_reflectance")
                .unwrap()
                .number()
                .unwrap()
                < -0.5
        );
        assert!(
            field(fit, "rmse_log_reflectance")
                .unwrap()
                .number()
                .unwrap()
                < 0.02
        );
    }
}
