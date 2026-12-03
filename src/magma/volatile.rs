use crate::{
    experiment::{field, fields, label, list},
    json::Value,
    numerics::{exp, ln},
    research::{bounded, receipt},
    science::bisect,
};

const MOLAR_MASS: [f64; 2] = [0.01801528, 0.0440095];

enum Solubility {
    Liu,
    IaconoMarziano {
        nbo_oxygen: f64,
        dry_moles_per_100g: f64,
        aluminium_to_modifiers: f64,
        iron_magnesium: f64,
        alkalis: f64,
    },
}

impl Solubility {
    fn parse(calibration: &Value) -> Result<Self, String> {
        match label(calibration, "kind")? {
            "liu-2005-rhyolite" => {
                fields(calibration, "rhyolite solubility calibration", &["kind"])?;
                Ok(Self::Liu)
            }
            "iacono-marziano-2012-anhydrous" => {
                fields(
                    calibration,
                    "mafic solubility calibration",
                    &["kind", "dry_melt_wt_percent"],
                )?;
                let dry = field(calibration, "dry_melt_wt_percent")?;
                let components = [
                    ("SiO2", 60.09),
                    ("TiO2", 79.90),
                    ("Al2O3", 101.96),
                    ("FeO", 71.85),
                    ("Fe2O3", 159.69),
                    ("MgO", 40.32),
                    ("CaO", 56.08),
                    ("Na2O", 61.98),
                    ("K2O", 94.20),
                ];
                let names = components.map(|(name, _)| name);
                fields(dry, "dry mafic melt", &names)?;
                let mut moles = [0.0; 9];
                let mut total = 0.0;
                for (i, (name, molar_mass)) in components.into_iter().enumerate() {
                    let weight = if name == "Fe2O3" && dry.get(name).is_none() {
                        0.0
                    } else {
                        bounded(dry, name, 0.0, 100.0)?
                    };
                    total += weight;
                    moles[i] = weight / molar_mass;
                }
                let silica = moles[0] * 60.09 / total;
                if !(90.0..=105.0).contains(&total) || !(0.40..=0.60).contains(&silica) {
                    return Err("Use a mafic dry melt assay with 40–60% normalized SiO₂ and a 90–105 wt% oxide sum.".into());
                }
                let [si, ti, al, fe, ferric, mg, ca, na, k] = moles;
                let dry_moles: f64 = moles.iter().sum();
                let iron_magnesium = fe + 2.0 * ferric + mg;
                let modifiers = ca + na + k;
                let oxygen = 2.0 * (si + ti) + 3.0 * al + iron_magnesium + modifiers;
                let nbo_oxygen = 2.0 * (iron_magnesium + modifiers - al) / oxygen;
                if modifiers <= 0.0 || !(0.0..=1.0).contains(&nbo_oxygen) {
                    return Err("The mafic assay requires network modifiers and 0–1 nonbridging oxygens per oxygen.".into());
                }
                Ok(Self::IaconoMarziano {
                    nbo_oxygen,
                    dry_moles_per_100g: dry_moles * 100.0 / total,
                    aluminium_to_modifiers: al / modifiers,
                    iron_magnesium: iron_magnesium / dry_moles,
                    alkalis: (na + k) / dry_moles,
                })
            }
            _ => Err("Select liu-2005-rhyolite or iacono-marziano-2012-anhydrous.".into()),
        }
    }

    fn domain(&self) -> ([f64; 2], [f64; 2], &'static str) {
        match self {
            Self::Liu => (
                [700.0, 1200.0],
                [0.098, 500.0],
                "doi:10.1016/j.jvolgeores.2004.09.019",
            ),
            Self::IaconoMarziano { .. } => (
                [1100.0, 1400.0],
                [10.0, 500.0],
                "doi:10.1016/j.gca.2012.08.035",
            ),
        }
    }

    fn capacity(&self, pressure: f64, temperature: f64, water_fraction: f64) -> [f64; 2] {
        let water = pressure * water_fraction;
        let carbon = pressure * (1.0 - water_fraction);
        let [water_wt, carbon_ppm] = match *self {
            Self::Liu => {
                let root = water.sqrt();
                let power = water * root;
                [
                    (354.94 * root + 9.623 * water - 1.5223 * power) / temperature
                        + 0.0012439 * power
                        - carbon * (1.084e-4 * root + 1.362e-5 * water),
                    carbon
                        * ((5668.0 - 55.99 * water) / temperature
                            + 0.4133 * root
                            + 0.002041 * power),
                ]
            }
            Self::IaconoMarziano {
                nbo_oxygen,
                dry_moles_per_100g,
                aluminium_to_modifiers,
                iron_magnesium,
                alkalis,
            } => {
                // In this calibration fugacity equals partial pressure, expressed in bar.
                let p_t = pressure * 10.0 / temperature;
                let h = if water == 0.0 {
                    0.0
                } else {
                    exp(0.54 * ln(water * 10.0) + 1.24 * nbo_oxygen - 2.95 + 0.02 * p_t)
                };
                let water_moles = 100.0 * h / ((100.0 - h) * 18.01);
                let water_mole_fraction = water_moles / (water_moles + dry_moles_per_100g);
                let melt = 2.3 * water_mole_fraction
                    + 3.8 * aluminium_to_modifiers
                    + (1.0 - water_mole_fraction) * (-16.3 * iron_magnesium + 20.1 * alkalis);
                [
                    h,
                    carbon * 10.0 * exp(melt + 15.8 * nbo_oxygen - 5.3 + 0.14 * p_t),
                ]
            }
        };
        let wet = [water_wt / 100.0, carbon_ppm / 1e6];
        let dry = 1.0 - wet[0] - wet[1];
        wet.map(|mass| mass / dry)
    }
}

// Search for a gas composition at which the entire inventory can stay dissolved.
// The carbon capacity can have an interior maximum near the CO₂-rich end.
fn undersaturated(available: [f64; 2], capacity: impl Fn(f64) -> [f64; 2]) -> bool {
    if capacity(1.0)[0] < available[0] {
        return false;
    }
    let lower = if available[0] == 0.0 {
        0.0
    } else {
        bisect(0.0, 1.0, |x| capacity(x)[0] - available[0])
    };
    let (mut lo, mut hi) = (lower, 1.0);
    for _ in 0..45 {
        let a = (2.0 * lo + hi) / 3.0;
        let b = (lo + 2.0 * hi) / 3.0;
        if capacity(a)[1] < capacity(b)[1] {
            lo = a;
        } else {
            hi = b;
        }
    }
    capacity(lower)[1].max(capacity((lo + hi) * 0.5)[1]) >= available[1]
}

fn partition(
    available: [f64; 2],
    capacity: impl Fn(f64) -> [f64; 2],
) -> (Option<f64>, [f64; 2], [f64; 2]) {
    if available[1] == 0.0 || available[0] == 0.0 {
        let x = if available[1] == 0.0 { 1.0 } else { 0.0 };
        let capacity = capacity(x);
        let dissolved = std::array::from_fn(|i| available[i].min(capacity[i]));
        let gas = std::array::from_fn(|i| available[i] - dissolved[i]);
        return ((gas[0] + gas[1] > 0.0).then_some(x), dissolved, gas);
    }
    if undersaturated(available, &capacity) {
        return (None, available, [0.0; 2]);
    }
    let balance = |x: f64| {
        let saturation = capacity(x);
        let [w, c] =
            std::array::from_fn(|i| (available[i] - saturation[i]).max(0.0) / MOLAR_MASS[i]);
        x * c - (1.0 - x) * w
    };
    let x = bisect(0.0, 1.0, balance);
    let saturation = capacity(x);
    let dissolved = std::array::from_fn(|i| available[i].min(saturation[i]));
    (
        Some(x),
        dissolved,
        std::array::from_fn(|i| available[i] - dissolved[i]),
    )
}

pub(super) fn degas(request: &Value, calibration: &Value) -> Result<Value, String> {
    let model = Solubility::parse(calibration)?;
    let ([t_min, t_max], [p_min, p_max], citation) = model.domain();
    let kelvin = bounded(request, "temperature_c", t_min, t_max)? + 273.15;
    // Reject compositions that make the empirical fit predict a gas-rich
    // liquid before converting wet concentrations to a dry-mass basis.
    if (0..=16).any(|i| {
        model
            .capacity(p_max, kelvin, f64::from(i) / 16.0)
            .iter()
            .any(|v| !(0.0..=0.75).contains(v))
    }) {
        return Err("The supplied bulk falls outside the usable volatile-solubility range.".into());
    }
    let open = match label(request, "mode")? {
        "open" => true,
        "closed" => false,
        _ => return Err("Use open or closed degassing.".into()),
    };
    let initial = [
        bounded(request, "water_kg_per_kg_dry_melt", 0.0, 0.25)?,
        bounded(request, "co2_kg_per_kg_dry_melt", 0.0, 0.20)?,
    ];
    let is_saturated = |p| {
        partition(initial, |x| model.capacity(p, kelvin, x))
            .0
            .is_some()
    };
    let (bubble, status) = if is_saturated(p_max) {
        (Value::Null, "above-calibration")
    } else if !is_saturated(p_min) {
        (Value::Null, "below-calibration")
    } else {
        let p = bisect(p_min, p_max, |p| if is_saturated(p) { -1.0 } else { 1.0 });
        (p.into(), "within-calibration")
    };
    let pair =
        |values: [f64; 2]| Value::object([("water", values[0].into()), ("co2", values[1].into())]);
    let mut available = initial;
    let mut removed = [0.0; 2];
    let mut prior = f64::INFINITY;
    let mut frames = Vec::new();
    for pressure in list(
        field(request, "pressures_mpa")?,
        "decompression pressures",
        1,
        1024,
    )? {
        let p = pressure
            .number()
            .filter(|v| (p_min..=p_max).contains(v) && *v < prior)
            .ok_or("Use strictly decreasing pressures inside the solubility calibration.")?;
        prior = p;
        let (x, dissolved, gas) = partition(available, |x| model.capacity(p, kelvin, x));
        let (retained, released) = if open {
            available = dissolved;
            for i in 0..2 {
                removed[i] += gas[i];
            }
            ([0.0; 2], gas)
        } else {
            (gas, [0.0; 2])
        };
        frames.push(Value::object([
            ("pressure_mpa", p.into()),
            (
                "equilibrium_gas_water_mole_fraction",
                x.map_or(Value::Null, Value::from),
            ),
            ("dissolved_kg_per_kg_dry", pair(dissolved)),
            ("retained_gas_kg_per_kg_dry", pair(retained)),
            ("gas_released_at_step_kg_per_kg_dry", pair(released)),
            ("cumulative_gas_removed_kg_per_kg_dry", pair(removed)),
            (
                "closure_kg_per_kg_dry",
                pair(std::array::from_fn(|i| {
                    initial[i] - dissolved[i] - retained[i] - removed[i]
                })),
            ),
        ]));
    }
    Ok(receipt(super::DEGASSING, request, Value::object([
        ("frames", Value::Array(frames)),
        ("estimated_bubble_point_mpa", bubble),
        ("bubble_point_status", status.into()),
        ("calibration_citation", citation.into()),
        ("scope", "Ideal mixed H₂O–CO₂ vapor; fixed temperature and dry melt chemistry. Open paths remove equilibrated vapor at each supplied pressure.".into()),
    ])))
}
