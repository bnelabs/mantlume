use super::{CONCORDIA, bounded, receipt, unsigned};
use crate::experiment::{field, fields, label, list};
use crate::json::Value;
use crate::numerics::{chi_square_tail, exp, exp_m1, ln, ln_1p};

const U238_PER_MA: f64 = 1.55125e-4;
const U235_PER_MA: f64 = 9.8485e-4;
const U238_U235: f64 = 137.818;
const TW_YOUNGEST: f64 = 0.001;

#[derive(Clone, Copy)]
enum Axes {
    Wetherill,
    TeraWasserburg,
}

impl Axes {
    fn read(request: &Value) -> Result<Self, String> {
        match label(request, "axes")? {
            "wetherill" => Ok(Self::Wetherill),
            "tera-wasserburg" => Ok(Self::TeraWasserburg),
            _ => Err("Choose wetherill or tera-wasserburg concordia axes.".into()),
        }
    }

    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Wetherill => ("207Pb/235U", "206Pb/238U"),
            Self::TeraWasserburg => ("238U/206Pb", "207Pb/206Pb"),
        }
    }

    fn minimum_age(self) -> f64 {
        match self {
            Self::Wetherill => 0.0,
            Self::TeraWasserburg => TW_YOUNGEST,
        }
    }

    fn point(self, age_ma: f64) -> (f64, f64) {
        let r68 = exp_m1(U238_PER_MA * age_ma);
        let r75 = exp_m1(U235_PER_MA * age_ma);
        match self {
            Self::Wetherill => (r75, r68),
            Self::TeraWasserburg => (1.0 / r68, r75 / (r68 * U238_U235)),
        }
    }
}

fn age76(age_ma: f64) -> f64 {
    if age_ma == 0.0 {
        U235_PER_MA / (U238_PER_MA * U238_U235)
    } else {
        Axes::TeraWasserburg.point(age_ma).1
    }
}

fn bisect(mut lower: f64, mut upper: f64, residual: impl Fn(f64) -> f64) -> f64 {
    let lower_positive = residual(lower).is_sign_positive();
    for _ in 0..80 {
        let center = (lower + upper) * 0.5;
        if center == lower || center == upper {
            return center;
        }
        let value = residual(center);
        if value == 0.0 {
            return center;
        }
        if value.is_sign_positive() == lower_positive {
            lower = center;
        } else {
            upper = center;
        }
    }
    (lower + upper) * 0.5
}

#[derive(Clone, Copy)]
pub(crate) struct YorkPoint {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) sigma_x: f64,
    pub(crate) sigma_y: f64,
    pub(crate) rho: f64,
}

type Point = YorkPoint;

impl Point {
    fn read(row: &Value, fit: bool) -> Result<Self, String> {
        let x = bounded(row, "x", 1e-10, 1e8)?;
        let y = bounded(row, "y", 1e-10, 1e8)?;
        let sigma = |key| {
            if fit || row.get(key).is_some() {
                return bounded(row, key, 1e-14, 1e8).map(|value| value * 0.5);
            }
            Ok(0.0)
        };
        Ok(Self {
            x,
            y,
            sigma_x: sigma("x_2sigma")?,
            sigma_y: sigma("y_2sigma")?,
            rho: row
                .get("rho")
                .map(|_| bounded(row, "rho", -0.999_999_999, 0.999_999_999))
                .transpose()?
                .unwrap_or(0.0),
        })
    }
}

pub(crate) struct Line {
    pub(crate) slope: f64,
    pub(crate) intercept: f64,
    pub(crate) variance_slope: f64,
    pub(crate) variance_intercept: f64,
    pub(crate) covariance: f64,
    pub(crate) chi2: f64,
}

pub(crate) type YorkLine = Line;

pub(crate) struct YorkDetails {
    pub(crate) line: YorkLine,
    pub(crate) x_bar: f64,
    pub(crate) y_bar: f64,
    pub(crate) adjusted_x: Vec<f64>,
    pub(crate) weights: Vec<f64>,
}

fn york(points: &[Point]) -> Result<Line, String> {
    york_detailed(points).map(|details| details.line)
}

pub(crate) fn york_detailed(points: &[YorkPoint]) -> Result<YorkDetails, String> {
    let n = points.len() as f64;
    let average_x = points.iter().map(|p| p.x).sum::<f64>() / n;
    let average_y = points.iter().map(|p| p.y).sum::<f64>() / n;
    let spread = points
        .iter()
        .map(|p| (p.x - average_x).powi(2))
        .sum::<f64>();
    if spread <= 0.0 {
        return Err("York regression requires a spread in x.".into());
    }
    let mut slope = points
        .iter()
        .map(|p| (p.x - average_x) * (p.y - average_y))
        .sum::<f64>()
        / spread;
    let mut weights = vec![0.0; points.len()];
    let mut adjusted = vec![0.0; points.len()];
    for _ in 0..256 {
        let mut sum_w = 0.0;
        let mut sum_x = 0.0;
        let mut sum_y = 0.0;
        for (p, w) in points.iter().zip(&mut weights) {
            let bx = slope * p.sigma_x;
            let variance =
                (bx - p.rho * p.sigma_y).powi(2) + (1.0 - p.rho * p.rho) * p.sigma_y.powi(2);
            if variance <= 0.0 || !variance.is_finite() {
                return Err("York regression requires positive measurement uncertainties.".into());
            }
            *w = 1.0 / variance;
            sum_w += *w;
            sum_x += *w * p.x;
            sum_y += *w * p.y;
        }
        let center_x = sum_x / sum_w;
        let center_y = sum_y / sum_w;
        let mut numerator = 0.0;
        let mut denominator = 0.0;
        for ((p, &w), adjusted) in points.iter().zip(&weights).zip(&mut adjusted) {
            let u = p.x - center_x;
            let v = p.y - center_y;
            let beta = w
                * (u * p.sigma_y.powi(2) + slope * v * p.sigma_x.powi(2)
                    - (slope * u + v) * p.rho * p.sigma_x * p.sigma_y);
            *adjusted = center_x + beta;
            numerator += w * beta * v;
            denominator += w * beta * u;
        }
        let next = numerator / denominator;
        if !next.is_finite() {
            return Err("The selected points do not determine a finite York slope.".into());
        }
        if (next - slope).abs() <= 1e-13 * (1.0 + slope.abs()) {
            let intercept = center_y - slope * center_x;
            let adjusted_mean = adjusted
                .iter()
                .zip(&weights)
                .map(|(x, w)| w * x)
                .sum::<f64>()
                / sum_w;
            let variance_slope = 1.0
                / adjusted
                    .iter()
                    .zip(&weights)
                    .map(|(x, w)| w * (x - adjusted_mean).powi(2))
                    .sum::<f64>();
            let chi2 = points
                .iter()
                .zip(&weights)
                .map(|(p, w)| w * (p.y - intercept - slope * p.x).powi(2))
                .sum();
            if !variance_slope.is_finite() {
                return Err("The adjusted York x positions have no resolvable variance.".into());
            }
            return Ok(YorkDetails {
                line: Line {
                    slope,
                    intercept,
                    variance_slope,
                    chi2,
                    variance_intercept: 1.0 / sum_w
                        + adjusted_mean * adjusted_mean * variance_slope,
                    covariance: -adjusted_mean * variance_slope,
                },
                x_bar: center_x,
                y_bar: center_y,
                adjusted_x: adjusted,
                weights,
            });
        }
        slope = next;
    }
    Err("York regression did not converge within 256 iterations.".into())
}

fn intercepts(axes: Axes, line: &Line, from: f64, to: f64) -> Vec<Value> {
    let (a68, a75, constant) = match axes {
        Axes::Wetherill => (1.0, -line.slope, -line.intercept),
        Axes::TeraWasserburg => (-line.intercept, 1.0 / U238_U235, -line.slope),
    };
    // Multiplying the TW residual by the positive 206Pb/238U ratio
    // removes its zero-age singularity. Each residual has at most one extremum.
    let residual =
        |age| a68 * exp_m1(U238_PER_MA * age) + a75 * exp_m1(U235_PER_MA * age) + constant;
    let ratio = -(a68 * U238_PER_MA) / (a75 * U235_PER_MA);
    let mut cuts = vec![from, to];
    if ratio.is_finite() && ratio > 0.0 {
        let turn = ln(ratio) / (U235_PER_MA - U238_PER_MA);
        if turn > from && turn < to {
            cuts.insert(1, turn);
        }
    }
    let mut roots = Vec::new();
    let tolerance = |age| {
        8.0 * f64::EPSILON
            * (a68.abs() * exp_m1(U238_PER_MA * age)
                + a75.abs() * exp_m1(U235_PER_MA * age)
                + constant.abs())
            .max(1e-12)
    };
    for &cut in &cuts {
        if residual(cut).abs() <= tolerance(cut) {
            roots.push(cut);
        }
    }
    for bounds in cuts.windows(2) {
        let (lo, hi) = (bounds[0], bounds[1]);
        let (left, right) = (residual(lo), residual(hi));
        if left.abs() > tolerance(lo)
            && right.abs() > tolerance(hi)
            && left.is_sign_positive() != right.is_sign_positive()
        {
            roots.push(bisect(lo, hi, residual));
        }
    }
    roots.sort_by(f64::total_cmp);
    roots
        .into_iter()
        .map(|age| {
            let (x, y) = axes.point(age);
            let slope_residual = a68 * U238_PER_MA * exp(U238_PER_MA * age)
                + a75 * U235_PER_MA * exp(U235_PER_MA * age);
            let axis_scale = match axes {
                Axes::Wetherill => 1.0,
                Axes::TeraWasserburg => exp_m1(U238_PER_MA * age),
            };
            let sigma = if slope_residual.abs() > 1e-13 {
                let variance = (line.variance_intercept
                    + x * x * line.variance_slope
                    + 2.0 * x * line.covariance)
                    .max(0.0);
                (2.0 * variance.sqrt() * axis_scale / slope_residual.abs()).into()
            } else {
                Value::Null
            };
            Value::object([
                ("age_ma", age.into()),
                ("analytical_2sigma_ma", sigma),
                ("x", x.into()),
                ("y", y.into()),
            ])
        })
        .collect()
}

pub(crate) fn concordia(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "U–Pb concordia",
        &[
            "axes",
            "source",
            "measurements",
            "minimum_age_ma",
            "maximum_age_ma",
            "curve_points",
            "fit_discordia",
        ],
    )?;
    field(request, "source")?;
    let axes = Axes::read(request)?;
    let oldest = crate::timescale::chart().oldest_ma;
    let lower = request
        .get("minimum_age_ma")
        .map(|_| bounded(request, "minimum_age_ma", axes.minimum_age(), oldest))
        .transpose()?
        .unwrap_or(axes.minimum_age());
    let upper = request
        .get("maximum_age_ma")
        .map(|_| bounded(request, "maximum_age_ma", lower, oldest))
        .transpose()?
        .unwrap_or(oldest);
    if upper <= lower {
        return Err("Choose an increasing concordia age range.".into());
    }
    let count = request
        .get("curve_points")
        .map(|_| unsigned(request, "curve_points", 2, 4096))
        .transpose()?
        .unwrap_or(256);
    let fit = match request.get("fit_discordia") {
        Some(Value::Bool(value)) => *value,
        None => false,
        _ => return Err("fit_discordia must be a boolean.".into()),
    };
    let curve = (0..count)
        .map(|i| {
            let age = lower + (upper - lower) * i as f64 / (count - 1) as f64;
            let (x, y) = axes.point(age);
            Value::object([("age_ma", age.into()), ("x", x.into()), ("y", y.into())])
        })
        .collect();
    let mut points = Vec::new();
    let mut dates = Vec::new();
    if let Some(rows) = request.get("measurements") {
        for row in list(rows, "concordia measurements", 1, 20_000)? {
            let (id, point) = (label(row, "id")?, Point::read(row, fit)?);
            let (r75, r68, r76) = match axes {
                Axes::Wetherill => (point.x, point.y, point.x / (point.y * U238_U235)),
                Axes::TeraWasserburg => (point.y * U238_U235 / point.x, 1.0 / point.x, point.y),
            };
            let t68 = ln_1p(r68) / U238_PER_MA;
            let t75 = ln_1p(r75) / U235_PER_MA;
            let pb_age = (age76(0.0)..=age76(oldest))
                .contains(&r76)
                .then(|| bisect(0.0, oldest, |t| age76(t) - r76));
            dates.push(Value::object([
                ("id", id.into()),
                ("apparent_206Pb_238U_age_ma", t68.into()),
                ("apparent_207Pb_235U_age_ma", t75.into()),
                (
                    "apparent_207Pb_206Pb_age_ma",
                    pb_age.map_or(Value::Null, Value::from),
                ),
                (
                    "signed_discordance_percent",
                    pb_age
                        .filter(|&t| t > 1e-9)
                        .map_or(Value::Null, |t| (100.0 * (1.0 - t68 / t)).into()),
                ),
            ]));
            points.push(point);
        }
    }
    let discordia = if fit {
        if points.len() < 2 {
            return Err("Discordia fitting requires at least two measured isotope pairs.".into());
        }
        let line = york(&points)?;
        let dof = points.len() - 2;
        Value::object([
            ("slope", line.slope.into()),
            ("intercept", line.intercept.into()),
            ("slope_2sigma", (2.0 * line.variance_slope.sqrt()).into()),
            (
                "intercept_2sigma",
                (2.0 * line.variance_intercept.sqrt()).into(),
            ),
            ("slope_intercept_covariance", line.covariance.into()),
            (
                "mswd",
                if dof == 0 {
                    Value::Null
                } else {
                    (line.chi2 / dof as f64).into()
                },
            ),
            (
                "chi_square_p",
                if dof == 0 {
                    Value::Null
                } else {
                    chi_square_tail(line.chi2, dof).into()
                },
            ),
            (
                "intercepts",
                Value::Array(intercepts(axes, &line, lower, upper)),
            ),
            (
                "regression_source",
                "York et al. (2004), https://doi.org/10.1119/1.1632486".into(),
            ),
        ])
    } else {
        Value::Null
    };
    let (x, y) = axes.labels();
    Ok(receipt(CONCORDIA, request, Value::object([
        ("x", x.into()),
        ("y", y.into()),
        ("curve", Value::Array(curve)),
        ("dates", Value::Array(dates)),
        ("discordia", discordia),
        ("constants", Value::object([
            ("lambda_238_per_yr", 1.55125e-10.into()),
            ("lambda_235_per_yr", 9.8485e-10.into()),
            ("decay_source", "Jaffey et al. (1971), https://doi.org/10.1103/PhysRevC.4.1889".into()),
            ("238U_235U", U238_U235.into()),
            ("uranium_ratio_source", "Hiess et al. (2012), https://doi.org/10.1126/science.1215507".into()),
        ])),
        ("assumptions", "Use radiogenic Pb ratios. Discordance is 100 × (1 − age206/238 ÷ age207/206). Line and intercept intervals propagate analytical error with fixed decay constants.".into()),
    ])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    #[test]
    fn york_matches_pearsons_benchmark() {
        let x = [0., 0.9, 1.8, 2.6, 3.3, 4.4, 5.2, 6.1, 6.5, 7.4];
        let y = [5.9, 5.4, 4.4, 4.6, 3.5, 3.7, 2.8, 2.8, 2.4, 1.5];
        let wx: [f64; 10] = [1000., 1000., 500., 800., 200., 80., 60., 20., 1.8, 1.];
        let wy: [f64; 10] = [1., 1.8, 4., 8., 20., 20., 70., 70., 100., 500.];
        let pairs: [Point; 10] = std::array::from_fn(|i| Point {
            x: x[i],
            y: y[i],
            sigma_x: 1.0 / wx[i].sqrt(),
            sigma_y: 1.0 / wy[i].sqrt(),
            rho: 0.,
        });
        let line = york(&pairs).unwrap();
        assert!((line.slope + 0.480533407).abs() < 1e-8);
        assert!((line.intercept - 5.479910225).abs() < 1e-8);
    }

    #[test]
    fn concordia_intercepts_return_two_known_ages_in_both_conventions() {
        for axes in [Axes::Wetherill, Axes::TeraWasserburg] {
            let (lo, hi) = (450.0, 2300.0);
            let (x0, y0) = axes.point(lo);
            let (x1, y1) = axes.point(hi);
            let slope = (y1 - y0) / (x1 - x0);
            let line = Line {
                slope,
                intercept: y0 - slope * x0,
                variance_slope: 0.,
                variance_intercept: 0.,
                covariance: 0.,
                chi2: 0.,
            };
            let roots = intercepts(axes, &line, axes.minimum_age(), 4000.0);
            assert_eq!(roots.len(), 2);
            for (root, target) in roots.iter().zip([lo, hi]) {
                assert!((number(root, "age_ma").unwrap() - target).abs() < 1e-10);
            }
        }
    }
}
