use super::Assay;
use crate::{
    experiment::{field, fields},
    json::Value,
    numerics::ln,
    research::bounded,
};

const GAS: f64 = 8.31441;
const HOLDAWAY_2000: &str = "https://doi.org/10.2138/am-2000-0701";
const GARNET: &str = "https://doi.org/10.2138/am-1997-1-219";
const EXPANDED_EXCHANGE: &str = "https://doi.org/10.1016/S0024-4937(02)00096-8";

fn garnet_x(dry: &Value, fraction_fe3: f64) -> Result<[f64; 4], String> {
    let assay = Assay::read(dry)?;
    let c = assay.cations;
    let scale = 12.0 / (assay.oxygen + 0.5 * c[3] * fraction_fe3);
    let cations = c.map(|n| n * scale);
    let sites = [
        cations[3] * (1.0 - fraction_fe3),
        cations[5],
        cations[6],
        cations[4],
    ];
    let total: f64 = sites.iter().sum();
    if !(2.75..=3.2).contains(&total) || !(2.8..=3.1).contains(&cations[0]) {
        return Err(
            "Provide an aluminous garnet analysis near three divalent cations per 12 oxygens."
                .into(),
        );
    }
    Ok(sites.map(|n| n / total))
}

// Wu et al. (2002), equations 3–6, give the Holdaway Mn-corrected MU
// garnet exchange as a quadratic in the four divalent site fractions.
fn garnet_exchange([fe, mg, ca, mn]: [f64; 4]) -> [f64; 3] {
    let pairs = [
        fe * fe,
        mg * mg,
        ca * ca,
        mn * mn,
        fe * mg,
        fe * ca,
        fe * mn,
        mg * ca,
        mg * mn,
        ca * mn,
    ];
    let [energy, per_kelvin, per_bar] = [
        [
            -22265.0, -24166.0, 3220.0, -39632.0, 92862.0, -67328.0, -38681.5, -99262.0, -40582.5,
            -79669.5,
        ],
        [
            12.4, 22.09, -12.02, 23.01, -68.98, 37.33, 18.165, 35.33, 27.855, 35.165,
        ],
        [
            -0.05, -0.034, -0.005, -0.014, 0.168, 0.1565, -0.022, -0.2125, -0.006, -0.0305,
        ],
    ]
    .map(|coefficients| {
        coefficients
            .into_iter()
            .zip(pairs)
            .map(|(c, x)| c * x)
            .sum::<f64>()
    });
    // The thermometer needs the Mg/Fe activity coefficient ratio in garnet.
    [-energy, -per_kelvin, -per_bar]
}

fn biotite_sites(
    assay: &Assay,
    fraction_fe3: f64,
    measured_al: Option<f64>,
) -> Result<[f64; 4], String> {
    let scale = 11.0 / (assay.oxygen + 0.5 * assay.cations[3] * fraction_fe3);
    let [si, ti, al, total_fe, mn, mg, _, na, k, ..] = assay.cations.map(|n| n * scale);
    let al_vi = measured_al.unwrap_or_else(|| (al + si - 4.0).max(0.0));
    let total = total_fe + mg + ti + al_vi + mn;
    if !(2.5..=3.25).contains(&total) || !(0.65..=1.2).contains(&(na + k)) || al_vi > 0.65 {
        return Err("Provide trioctahedral biotite and a reportable octahedral Al content.".into());
    }
    Ok([total_fe * (1.0 - fraction_fe3), mg, al_vi, ti].map(|x| x / total))
}

pub(super) fn garnet_biotite(input: &Value) -> Result<Value, String> {
    fields(
        input,
        "Holdaway garnet–biotite pair",
        &[
            "garnet_wt_percent",
            "biotite_wt_percent",
            "pressure_gpa",
            "garnet_fe3_fraction",
            "biotite_fe3_fraction",
            "biotite_oct_al_apfu",
        ],
    )?;
    let p_bar = bounded(input, "pressure_gpa", 0.1, 1.5)? * 10_000.0;
    let garnet = garnet_x(
        field(input, "garnet_wt_percent")?,
        bounded(input, "garnet_fe3_fraction", 0.0, 0.2)?,
    )?;
    let biotite = Assay::read(field(input, "biotite_wt_percent")?)?;
    let biotite_fe3 = bounded(input, "biotite_fe3_fraction", 0.0, 0.4)?;
    let measured_al = input
        .get("biotite_oct_al_apfu")
        .map(|_| bounded(input, "biotite_oct_al_apfu", 0.0, 0.65))
        .transpose()?;
    let [fe, mg, al, ti] = biotite_sites(&biotite, biotite_fe3, measured_al)?;
    let kd = garnet[1] * fe / (garnet[0] * mg);
    if !(0.01..1.0).contains(&kd) {
        return Err("The paired phases require positive ferrous iron and magnesium and a resolvable exchange ratio.".into());
    }
    let [g_h, g_t, g_p] = garnet_exchange(garnet);
    // Table 3 model 5MU, with the Ti term from Holdaway et al. (1997).
    let b_h = 42998.0 * (mg - fe) + 230841.0 * al + 310990.0 * ti;
    let b_t = -32.462 * (mg - fe) - 266.594 * al - 370.39 * ti;
    let t = (38015.0 + (0.295 + g_p) * p_bar + g_h + b_h)
        / (5.947 - 3.0 * GAS * ln(kd) - g_t - b_t)
        - 273.15;
    if !t.is_finite() || t <= 0.0 {
        return Err(
            "The garnet–biotite pair does not have a physical exchange temperature.".into(),
        );
    }
    Ok(Value::object([
        ("equation", "holdaway-2000-5mu".into()),
        ("temperature_c", t.into()),
        ("published_see_c", 14.40.into()),
        (
            "within_supported_temperature_range",
            Value::Bool((500.0..=800.0).contains(&t)),
        ),
        ("fe_mg_exchange_kd", kd.into()),
        ("garnet_calcium_site_fraction", garnet[2].into()),
        ("biotite_octahedral_al_fraction", al.into()),
        ("citation_url", HOLDAWAY_2000.into()),
        ("garnet_activity_citation_url", GARNET.into()),
        (
            "garnet_exchange_polynomial_citation_url",
            EXPANDED_EXCHANGE.into(),
        ),
    ]))
}

mod gasp;
pub(super) use gasp::gasp;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::experiment::number;

    fn dry_oxides(oxide_moles: [(&str, f64, f64); 5]) -> Value {
        let total: f64 = oxide_moles
            .iter()
            .map(|(_, moles, weight)| moles * weight)
            .sum();
        Value::object(
            oxide_moles
                .into_iter()
                .map(|(name, moles, weight)| (name, (100.0 * moles * weight / total).into())),
        )
    }

    #[test]
    fn holdaway_5mu_reproduces_published_ferry_spear_temperature_brackets() {
        // Ferry & Spear (1978), doi:10.1007/BF00372150. Initial and final
        // biotite Fe fractions from the published paired runs at 2.07 kbar.
        let controls = [
            (651.0, [(0.75, 0.679), (0.50, 0.661)]),
            (698.0, [(0.75, 0.704), (0.50, 0.690)]),
            (799.0, [(1.00, 0.750), (0.50, 0.710)]),
        ];
        for (experimental, bracket) in controls {
            let calculated: f64 = bracket
                .into_iter()
                .map(|(initial, observed)| {
                    let garnet_fe = 0.9 + (initial - observed) * 2.0 / 98.0;
                    let garnet = dry_oxides([
                        ("SiO2", 3.0, 60.0843),
                        ("Al2O3", 1.0, 101.9613),
                        ("FeO", 3.0 * garnet_fe, 71.844),
                        ("MgO", 3.0 * (1.0 - garnet_fe), 40.3044),
                        ("K2O", 0.0, 94.196),
                    ]);
                    let biotite = dry_oxides([
                        ("SiO2", 2.9, 60.0843),
                        ("Al2O3", 0.6, 101.9613),
                        ("FeO", 2.9 * observed, 71.844),
                        ("MgO", 2.9 * (1.0 - observed), 40.3044),
                        ("K2O", 0.5, 94.196),
                    ]);
                    let result = garnet_biotite(&Value::object([
                        ("garnet_wt_percent", garnet),
                        ("biotite_wt_percent", biotite),
                        ("pressure_gpa", 0.207.into()),
                        ("garnet_fe3_fraction", 0.03.into()),
                        ("biotite_fe3_fraction", 0.07.into()),
                        ("biotite_oct_al_apfu", 0.10.into()),
                    ]))
                    .unwrap();
                    number(&result, "temperature_c").unwrap()
                })
                .sum::<f64>()
                / 2.0;
            assert!(
                (calculated - experimental).abs() < 25.0,
                "{calculated} vs {experimental}"
            );
        }
    }
}
