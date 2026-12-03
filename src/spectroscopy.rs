//! Active-set nonnegative least squares for aligned spectral measurements.

pub(crate) mod mgm;

use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    research::receipt,
};

pub(crate) const FORMAT: &str = "palikoi-spectral-nnls/1";

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn unconstrained(columns: &[Vec<f64>], y: &[f64], active: &[bool]) -> Result<Vec<f64>, String> {
    let selected: Vec<_> = active
        .iter()
        .enumerate()
        .filter_map(|(i, &yes)| yes.then_some(i))
        .collect();
    let n = selected.len();
    let mut r = vec![vec![0.0; n]; n];
    let mut q: Vec<Vec<f64>> = Vec::new();
    for (j, &i) in selected.iter().enumerate() {
        let mut column = columns[i].clone();
        for (k, basis) in q.iter().enumerate() {
            r[k][j] = dot(&column, basis);
            for (sample, &unit) in column.iter_mut().zip(basis) {
                *sample -= r[k][j] * unit;
            }
        }
        let norm = dot(&column, &column).sqrt();
        if norm <= 1e-10 * dot(&columns[i], &columns[i]).sqrt() {
            return Err(
                "The selected spectral endmembers cannot be resolved independently.".into(),
            );
        }
        r[j][j] = norm;
        column.iter_mut().for_each(|x| *x /= norm);
        q.push(column);
    }
    let mut amounts = vec![0.0; columns.len()];
    for (j, &i) in selected.iter().enumerate().rev() {
        let remainder: f64 = selected[j + 1..]
            .iter()
            .zip(&r[j][j + 1..])
            .map(|(&i, r)| r * amounts[i])
            .sum();
        amounts[i] = (dot(&q[j], y) - remainder) / r[j][j];
    }
    Ok(amounts)
}

fn nnls(columns: &[Vec<f64>], observed: &[f64]) -> Result<Vec<f64>, String> {
    let mut active = vec![false; columns.len()];
    let mut x = vec![0.0; columns.len()];
    let tolerance = 1e-12
        * dot(observed, observed).sqrt().max(1.0)
        * columns
            .iter()
            .map(|column| dot(column, column).sqrt())
            .fold(1.0, f64::max);
    for _ in 0..(4 * columns.len() * columns.len()) {
        let mut residual = observed.to_vec();
        for (column, value) in columns.iter().zip(&x) {
            for (r, a) in residual.iter_mut().zip(column) {
                *r -= value * a;
            }
        }
        let next = columns
            .iter()
            .enumerate()
            .filter(|(i, _)| !active[*i])
            .map(|(i, column)| (i, dot(column, &residual)))
            .filter(|(_, gradient)| *gradient > tolerance)
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = next else {
            return Ok(x);
        };
        active[i] = true;
        loop {
            let z = unconstrained(columns, observed, &active)?;
            if active
                .iter()
                .zip(&z)
                .all(|(&yes, &value)| !yes || value > 0.0)
            {
                x = z;
                break;
            }
            let alpha = x
                .iter()
                .zip(&z)
                .zip(&active)
                .filter(|&((_, &z), &yes)| yes && z <= 0.0)
                .map(|((&x, &z), _)| if x > 0.0 { x / (x - z) } else { 0.0 })
                .fold(1.0, f64::min);
            for ((x, z), yes) in x.iter_mut().zip(z).zip(&mut active) {
                *x += alpha * (z - *x);
                if *yes && *x <= 1e-14 {
                    *x = 0.0;
                    *yes = false;
                }
            }
        }
    }
    Err("The spectral active set exceeded its iteration budget.".into())
}

fn spectrum(value: &Value, count: usize) -> Result<Vec<f64>, String> {
    list(value, "aligned spectral samples", count, count)?
        .iter()
        .map(|sample| {
            sample
                .number()
                .filter(|x| x.is_finite() && x.abs() <= 1e9)
                .ok_or_else(|| "Use finite spectral ordinates in consistent units.".into())
        })
        .collect()
}

pub(crate) fn unmix(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "spectral unmixing",
        &[
            "source",
            "ordinate_unit",
            "wavelength_nm",
            "measured",
            "endmembers",
        ],
    )?;
    label(request, "source")?;
    label(request, "ordinate_unit")?;
    let axis = list(
        field(request, "wavelength_nm")?,
        "spectral wavelengths",
        3,
        4096,
    )?;
    let wavelengths = spectrum(field(request, "wavelength_nm")?, axis.len())?;
    if wavelengths[0] <= 0.0 || wavelengths.windows(2).any(|a| a[0] >= a[1]) {
        return Err("Wavelengths must be positive and increasing in nanometres.".into());
    }
    let measured = spectrum(field(request, "measured")?, axis.len())?;
    let mut columns = Vec::new();
    let mut ids = Vec::new();
    for row in list(
        field(request, "endmembers")?,
        "spectral endmembers",
        1,
        axis.len().min(24),
    )? {
        fields(row, "spectral endmember", &["id", "source", "values"])?;
        label(row, "source")?;
        let id = label(row, "id")?;
        if ids.contains(&id) {
            return Err(format!("Duplicate spectral endmember {id}."));
        }
        ids.push(id);
        let column = spectrum(field(row, "values")?, axis.len())?;
        if dot(&column, &column) == 0.0 {
            return Err("Empty spectral endmember.".into());
        }
        columns.push(column);
    }
    let amounts = nnls(&columns, &measured)?;
    let sum = amounts.iter().sum::<f64>();
    let residual: Vec<_> = measured
        .iter()
        .enumerate()
        .map(|(i, &y)| {
            y - columns
                .iter()
                .zip(&amounts)
                .map(|(column, a)| column[i] * a)
                .sum::<f64>()
        })
        .collect();
    let coefficients = ids
        .into_iter()
        .zip(amounts)
        .map(|(id, a)| {
            Value::object([
                ("endmember", id.into()),
                ("coefficient", a.into()),
                (
                    "fraction_of_coefficient_sum",
                    if sum > 0.0 {
                        (a / sum).into()
                    } else {
                        Value::Null
                    },
                ),
            ])
        })
        .collect();
    Ok(receipt(FORMAT,request,Value::object([
        ("endmembers",Value::Array(coefficients)),
        ("residual",Value::Array(residual.iter().copied().map(Value::from).collect())),
        ("rmse",(dot(&residual,&residual)/residual.len() as f64).sqrt().into()),
        ("scope","A linear spectral mixture on the supplied wavelength grid. Coefficients are scale-dependent and describe model contributions. Fraction of coefficient sum is reported separately.".into()),
        ("reference","https://doi.org/10.1137/1.9781611971217".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_positive_mixture_and_an_inactive_endmember() {
        let columns = vec![
            vec![1.0, 0.0, 0.0, 0.5],
            vec![0.0, 1.0, 0.0, 0.3],
            vec![0.0, 0.0, 1.0, 0.0],
        ];
        let x = nnls(&columns, &[0.699, 0.301, -0.001, 0.44]).unwrap();
        assert!((x[0] - 0.7).abs() < 0.002 && (x[1] - 0.3).abs() < 0.002);
        assert_eq!(x[2], 0.0);
    }
}
