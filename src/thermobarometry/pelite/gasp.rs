use crate::{
    autodiff::Dual,
    experiment::{field, fields, label},
    json::Value,
    numerics::{exp, ln},
    research::bounded,
    science::bisect,
    thermobarometry::Assay,
};

use super::{GARNET, GAS, garnet_x};

const HOLDAWAY_2001: &str = "https://doi.org/10.2138/am-2001-1001";
const BERMAN: &str = "https://doi.org/10.1093/petrology/29.2.445";
const FUHRMAN_LINDSLEY: &str = "https://triage19.com/AmMinOlderArticles/AM73/AM73_201.pdf";
const REFERENCE_T: f64 = 298.15;

struct Standard {
    enthalpy: f64,
    entropy: f64,
    volume: f64,
    heat_capacity: [f64; 4],
    expansion: [f64; 4],
}

impl Standard {
    fn gibbs(&self, t: f64, p: f64) -> f64 {
        let r = REFERENCE_T;
        let [a, b, c, d] = self.heat_capacity;
        let enthalpy = self.enthalpy + a * (t - r) + 2.0 * b * (t.sqrt() - r.sqrt())
            - c * (t.recip() - r.recip())
            - 0.5 * d * (t.powi(-2) - r.powi(-2));
        let entropy = self.entropy + a * ln(t / r)
            - 2.0 * b * (t.sqrt().recip() - r.sqrt().recip())
            - 0.5 * c * (t.powi(-2) - r.powi(-2))
            - d * (t.powi(-3) - r.powi(-3)) / 3.0;
        let [v1, v2, v3, v4] = self.expansion;
        let dp = p - 1.0;
        let pressure_term = self.volume
            * dp
            * (1.0
                + 1e-5 * (v1 * (t - r) + v2 * (t - r).powi(2) + 0.5 * v3 * dp)
                + 1e-8 * v4 * dp.powi(2) / 3.0);
        enthalpy - t * entropy + pressure_term
    }
}

const ANORTHITE: Standard = Standard {
    enthalpy: -4228730.0,
    entropy: 200.186,
    volume: 10.075,
    heat_capacity: [439.37, -3734.1, 0.0, -317020000.0],
    expansion: [1.0918, 0.00041985, -0.1272, 0.0003176],
};
// Holdaway's Table 4 GASPMF revision to grossular H and S.
const GROSSULAR: Standard = Standard {
    enthalpy: -6621621.0,
    entropy: 263.35,
    volume: 12.538,
    heat_capacity: [573.43, -2039.4, -18887200.0, 2319310000.0],
    expansion: [1.8994, 0.00079756, -0.0654, 0.0001635],
};
const KYANITE: Standard = Standard {
    enthalpy: -2594220.0,
    entropy: 82.43,
    volume: 4.412,
    heat_capacity: [262.68, -2001.4, -1999700.0, -63180000.0],
    expansion: [2.3973, 0.0, -0.0646, 0.0],
};
const SILLIMANITE: Standard = Standard {
    enthalpy: -2586091.0,
    entropy: 95.93,
    volume: 4.983,
    heat_capacity: [256.73, -1887.2, -2977400.0, 250960000.0],
    expansion: [1.3431, 0.0, -0.0753, 0.0],
};
const ANDALUSITE: Standard = Standard {
    enthalpy: -2589972.0,
    entropy: 91.434,
    volume: 5.147,
    heat_capacity: [236.48, -1102.9, -7526800.0, 936440000.0],
    expansion: [2.3443, 0.00007189, -0.077, 0.0001923],
};
const ALPHA_QUARTZ: Standard = Standard {
    enthalpy: -910700.0,
    entropy: 41.46,
    volume: 2.269,
    heat_capacity: [80.01, -240.3, -3546700.0, 491570000.0],
    expansion: [2.3895, 0.0, -0.2434, 0.0010137],
};
const BETA_QUARTZ: Standard = Standard {
    enthalpy: -908627.0,
    entropy: 44.207,
    volume: 2.37,
    heat_capacity: ALPHA_QUARTZ.heat_capacity,
    expansion: [0.0, 0.0, -0.1238, 0.0007087],
};

fn quartz(t: f64, p: f64) -> f64 {
    // Berman's pressure-shifted lambda heat capacity for alpha quartz.
    let shift = (p - 1.0) * 0.0237;
    let lo = 373.0 + shift;
    let hi = t.min(848.0 + shift);
    let mut alpha = ALPHA_QUARTZ.gibbs(t, p);
    if hi > lo {
        let b = 0.00024607;
        let a = -0.09187 - b * shift;
        let polynomial = [
            -shift * a * a,
            a * a - 2.0 * a * b * shift,
            2.0 * a * b - b * b * shift,
            b * b,
        ];
        for (i, coefficient) in polynomial.into_iter().enumerate() {
            let degree = i as i32 + 1;
            let enthalpy = (hi.powi(degree) - lo.powi(degree)) / f64::from(degree);
            let entropy = if i == 0 {
                ln(hi / lo)
            } else {
                (hi.powi(degree - 1) - lo.powi(degree - 1)) / f64::from(degree - 1)
            };
            alpha += coefficient * (enthalpy - t * entropy);
        }
    }
    alpha.min(BETA_QUARTZ.gibbs(t, p))
}

fn partial<const N: usize>(x: [f64; N], index: usize, mix: impl Fn([Dual; N]) -> Dual) -> f64 {
    let moles = Dual::new(1.0, 1.0);
    let normalized = std::array::from_fn(|i| Dual::new(x[i], f64::from(i == index)) / moles);
    (mix(normalized) * moles).der
}

fn grossular_excess(x: [f64; 4], t: f64, p: f64) -> f64 {
    let pairs = [
        (
            (0, 1),
            -24166.0 + 22.09 * t - 0.034 * p,
            22265.0 - 12.40 * t + 0.050 * p,
        ),
        (
            (0, 2),
            17526.0 - 14.51 * t + 0.135 * p,
            -18113.0 + 15.51 * t + 0.040 * p,
        ),
        (
            (1, 2),
            14306.0 - 2.49 * t + 0.140 * p,
            65182.0 - 20.82 * t + 0.068 * p,
        ),
        ((0, 3), 1617.0 + 0.024 * p, 1617.0 + 0.024 * p),
        (
            (1, 3),
            41249.0 - 23.01 * t + 0.038 * p,
            41249.0 - 23.01 * t + 0.038 * p,
        ),
        ((2, 3), 1425.0 + 0.065 * p, 1425.0 + 0.065 * p),
    ];
    partial(x, 2, |a| {
        let mut sum = Dual::from(0.0);
        for ((i, j), forward, reverse) in pairs {
            let remaining = Dual::from(1.0) - a[i] - a[j];
            sum = sum
                + a[i]
                    * a[j]
                    * ((a[j] + remaining * 0.5) * forward + (a[i] + remaining * 0.5) * reverse);
        }
        sum - a[0] * a[1] * a[2] * (7398.0 + 0.276 * p)
    })
}

fn anorthite_excess(x: [f64; 3], t: f64, p: f64) -> f64 {
    partial(x, 1, |[ab, an, or]| {
        let ab_or = ab
            * or
            * ((or + an * 0.5) * (18810.0 - 10.3 * t + 0.394 * p)
                + (ab + an * 0.5) * (27320.0 - 10.3 * t + 0.394 * p));
        let ab_an = ab * an * ((an + or * 0.5) * 28226.0 + (ab + or * 0.5) * 8471.0);
        let an_or = an * or * ((or + ab * 0.5) * (47396.0 - 0.120 * p) + (an + ab * 0.5) * 52468.0);
        ab_or + ab_an + an_or + ab * an * or * (8700.0 - 1.094 * p)
    })
}

pub(in crate::thermobarometry) fn gasp(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "GASP equilibrium",
        &[
            "garnet_wt_percent",
            "garnet_fe3_fraction",
            "plagioclase_wt_percent",
            "aluminosilicate",
            "temperature_c",
        ],
    )?;
    let t = bounded(input, "temperature_c", 450.0, 800.0)? + 273.15;
    let garnet = garnet_x(
        field(input, "garnet_wt_percent")?,
        bounded(input, "garnet_fe3_fraction", 0.0, 0.2)?,
    )?;
    let feldspar = Assay::read(field(input, "plagioclase_wt_percent")?)?;
    let [ca, na, k] = [
        feldspar.cations[6],
        feldspar.cations[7],
        feldspar.cations[8],
    ];
    let plag = [na, ca, k].map(|c| c / (ca + na + k));
    let [_, an, orthoclase] = plag;
    if !(0.03..=0.25).contains(&garnet[2]) || !(0.17..=0.74).contains(&an) || orthoclase > 0.15 {
        return Err(
            "GASP needs 3–25% grossular and 17–74% anorthite with little orthoclase.".into(),
        );
    }
    let aluminosilicate = match label(input, "aluminosilicate")? {
        "kyanite" => &KYANITE,
        "sillimanite" => &SILLIMANITE,
        "andalusite" => &ANDALUSITE,
        _ => return Err("Choose the observed coexisting aluminosilicate polymorph.".into()),
    };
    let account = |p: f64| {
        let standard = 3.0 * ANORTHITE.gibbs(t, p)
            - GROSSULAR.gibbs(t, p)
            - 2.0 * aluminosilicate.gibbs(t, p)
            - quartz(t, p);
        let a_an = ln(an * (1.0 + an).powi(2) * 0.25) + anorthite_excess(plag, t, p) / (GAS * t);
        let a_gr = 3.0 * ln(garnet[2]) + grossular_excess(garnet, t, p) / (GAS * t);
        (standard + GAS * t * (3.0 * a_an - a_gr), a_an, a_gr)
    };
    if account(1.0).0 >= 0.0 || account(15_000.0).0 <= 0.0 {
        return Err("The GASP equilibrium falls outside the 0–1.5 GPa search bracket.".into());
    }
    let p = bisect(1.0, 15_000.0, |p| account(p).0);
    let (residual, a_an, a_gr) = account(p);
    Ok(Value::object([
        ("equation", "holdaway-2001-gaspmf".into()),
        ("pressure_gpa", (p / 10_000.0).into()),
        ("published_absolute_error_gpa", 0.08.into()),
        ("reaction_gibbs_residual_j_mol", residual.into()),
        ("anorthite_activity", exp(a_an).into()),
        ("grossular_activity", exp(a_gr).into()),
        ("citation_url", HOLDAWAY_2001.into()),
        ("standard_state_citation_url", BERMAN.into()),
        ("plagioclase_activity_citation_url", FUHRMAN_LINDSLEY.into()),
        ("garnet_activity_citation_url", GARNET.into()),
    ]))
}
