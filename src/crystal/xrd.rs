use super::symmetry_coordinate;
use crate::{
    experiment::{field, fields, label, list},
    geometry::Vec3,
    json::Value,
    numerics::{exp, sin_cos},
    packs::sha256_hex,
    research::{bounded, count, receipt},
};
use std::collections::BTreeMap;

pub(crate) const FORMAT: &str = "palikoi-cif-powder-xrd/1";
type Factors = ([f64; 5], [f64; 5], f64);

fn cif_tokens(input: &str) -> Result<Vec<&str>, String> {
    let bytes = input.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if bytes[i] == b';' && (i == 0 || bytes[i - 1] == b'\n') {
            let start = i + 1;
            i = start;
            while i + 1 < bytes.len() && !(bytes[i] == b'\n' && bytes[i + 1] == b';') {
                i += 1;
            }
            if i + 1 >= bytes.len() {
                return Err("CIF text block is unterminated.".into());
            }
            tokens.push(&input[start..i]);
            i += 2;
            continue;
        }
        let quote = bytes[i];
        if matches!(quote, b'\'' | b'"') {
            let start = i + 1;
            i = start;
            while i < bytes.len()
                && !(bytes[i] == quote && bytes.get(i + 1).is_none_or(u8::is_ascii_whitespace))
            {
                i += 1;
            }
            if i == bytes.len() {
                return Err("CIF quoted value is unterminated.".into());
            }
            tokens.push(&input[start..i]);
            i += 1;
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            tokens.push(&input[start..i]);
        }
    }
    Ok(tokens)
}

fn parse_number(token: &str) -> Result<f64, String> {
    let core = token.split('(').next().unwrap_or_default();
    core.parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("Invalid or missing CIF number {token}."))
}

fn default_factors() -> BTreeMap<String, Factors> {
    include_str!("../../assets/waasmaier-kirfel-neutral.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let mut row = line.split_whitespace();
            let symbol = row.next().expect("bundled neutral atom");
            let mut next = || {
                row.next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .expect("bundled Waasmaier–Kirfel coefficient")
            };
            let amplitudes = std::array::from_fn(|_| next());
            let constant = next();
            let exponents = std::array::from_fn(|_| next());
            (symbol.into(), (amplitudes, exponents, constant))
        })
        .collect()
}

fn recognized(token: &str) -> bool {
    token.starts_with('_')
        || token.eq_ignore_ascii_case("loop_")
        || token.eq_ignore_ascii_case("stop_")
        || token.to_ascii_lowercase().starts_with("data_")
}

struct Cell {
    axes: [Vec3; 3],
    atoms: Vec<(String, Vec3, f64)>,
}

pub(crate) fn preview(input: &str) -> Result<Value, String> {
    let cell = cell(input)?;
    let [a, b, c] = cell.axes;
    let mut counts = BTreeMap::new();
    for (element, _, _) in &cell.atoms {
        *counts.entry(element.as_str()).or_insert(0) += 1;
    }
    Ok(Value::object([
        ("algorithm", "cif-symmetry-expanded-cell/v1".into()),
        (
            "axis_lengths_angstrom",
            Value::Array(
                [a.norm(), b.norm(), c.norm()]
                    .into_iter()
                    .map(Value::from)
                    .collect(),
            ),
        ),
        ("cell_volume_angstrom_cubed", a.dot(b.cross(c)).abs().into()),
        ("symmetry_expanded_sites", (cell.atoms.len() as f64).into()),
        (
            "element_site_counts",
            Value::object(
                counts
                    .into_iter()
                    .map(|(element, count)| (element, f64::from(count).into())),
            ),
        ),
    ]))
}

fn cell(input: &str) -> Result<Cell, String> {
    let tokens = cif_tokens(input)?;
    let mut scalar = BTreeMap::new();
    let mut operations = Vec::new();
    let mut sites = Vec::new();
    let mut blocks = 0;
    let mut i = 0;
    while i < tokens.len() {
        let token = tokens[i].to_ascii_lowercase();
        if token.starts_with("data_") {
            blocks += 1;
            if blocks > 1 {
                return Err("Supply one CIF data block per powder pattern.".into());
            }
        }
        if token == "loop_" {
            i += 1;
            let start = i;
            while i < tokens.len() && tokens[i].starts_with('_') {
                i += 1;
            }
            let tags: Vec<_> = tokens[start..i]
                .iter()
                .map(|t| t.to_ascii_lowercase())
                .collect();
            if tags.is_empty() {
                return Err("CIF loop lacks field names.".into());
            }
            let col = |name: &str| tags.iter().position(|tag| tag == name);
            let operation = col("_space_group_symop_operation_xyz")
                .or_else(|| col("_symmetry_equiv_pos_as_xyz"));
            let xyz = [
                col("_atom_site_fract_x"),
                col("_atom_site_fract_y"),
                col("_atom_site_fract_z"),
            ];
            let mut rows = 0;
            while i < tokens.len() && !recognized(tokens[i]) {
                let row = tokens
                    .get(i..i + tags.len())
                    .filter(|r| !r.iter().any(|t| recognized(t)))
                    .ok_or("Incomplete CIF loop row.")?;
                if let Some(op) = operation {
                    operations.push(row[op]);
                }
                if let [Some(x), Some(y), Some(z)] = xyz {
                    let j = col("_atom_site_type_symbol")
                        .or_else(|| col("_atom_site_label"))
                        .ok_or("An atom site needs an element symbol or label.")?;
                    let key: String = row[j]
                        .chars()
                        .take_while(|c| c.is_ascii_alphabetic())
                        .take(2)
                        .collect();
                    let occupancy =
                        col("_atom_site_occupancy").map_or(Ok(1.0), |a| parse_number(row[a]))?;
                    if key.is_empty() || !(0.0..=1.0).contains(&occupancy) {
                        return Err("Invalid CIF element or occupancy.".into());
                    }
                    sites.push((
                        key,
                        [
                            parse_number(row[x])?,
                            parse_number(row[y])?,
                            parse_number(row[z])?,
                        ],
                        occupancy,
                    ));
                }
                rows += 1;
                i += tags.len();
            }
            if rows == 0 {
                return Err("Empty CIF loop.".into());
            }
            continue;
        }
        if token.starts_with('_') {
            let value = *tokens
                .get(i + 1)
                .ok_or("An individual CIF item lacks its value.")?;
            scalar.insert(token, value);
            i += 1;
        }
        i += 1;
    }
    if sites.is_empty() || sites.len() > 1024 || operations.len() > 384 {
        return Err(
            "Supply one to 1,024 CIF atom sites and at most 384 symmetry operations.".into(),
        );
    }
    if operations.is_empty() {
        let group = scalar
            .get("_space_group_it_number")
            .or_else(|| scalar.get("_symmetry_int_tables_number"));
        if group.is_some_and(|g| *g != "1") {
            return Err("Include explicit symmetry operations for this CIF space group.".into());
        }
        operations.push("x,y,z");
    }
    let get = |name| {
        parse_number(
            scalar
                .get(name)
                .copied()
                .ok_or_else(|| format!("Missing CIF field {name}."))?,
        )
    };
    let [a, b, c] = [
        get("_cell_length_a")?,
        get("_cell_length_b")?,
        get("_cell_length_c")?,
    ];
    let [alpha, beta, gamma] = [
        get("_cell_angle_alpha")?,
        get("_cell_angle_beta")?,
        get("_cell_angle_gamma")?,
    ];
    if [a, b, c].iter().any(|x| !(0.1..=1000.0).contains(x))
        || [alpha, beta, gamma]
            .iter()
            .any(|x| !(0.1..=179.9).contains(x))
    {
        return Err("CIF cell lengths or angles are outside the supported domain.".into());
    }
    let (sg, cg) = sin_cos(gamma.to_radians());
    let cb = sin_cos(beta.to_radians()).1;
    let cy = (sin_cos(alpha.to_radians()).1 - cb * cg) / sg;
    let zz = 1.0 - cb * cb - cy * cy;
    if zz <= 1e-10 {
        return Err("The CIF cell has zero or imaginary volume.".into());
    }
    let axes = [
        Vec3(a, 0.0, 0.0),
        Vec3(b * cg, b * sg, 0.0),
        Vec3(c * cb, c * cy, c * zz.sqrt()),
    ];
    let mut atoms = Vec::new();
    for (species, position, occupancy) in sites {
        let mut expanded = Vec::new();
        for op in &operations {
            let coords: Vec<_> = op
                .split(',')
                .map(|component| {
                    let clean: String = component
                        .chars()
                        .filter(|c| !c.is_ascii_whitespace())
                        .collect();
                    let x = symmetry_coordinate(&clean, position)?.rem_euclid(1.0);
                    Ok::<_, String>(if x >= 1.0 - 1e-10 { 0.0 } else { x })
                })
                .collect::<Result<_, _>>()?;
            let [x, y, z] = coords.as_slice() else {
                return Err("A symmetry operation must contain three expressions.".into());
            };
            let site = Vec3(*x, *y, *z);
            if !expanded.iter().any(|p: &Vec3| (*p - site).norm() < 1e-8) {
                expanded.push(site);
                atoms.push((species.clone(), site, occupancy));
            }
        }
    }
    if atoms.len() > 8192 {
        return Err("The symmetry-expanded CIF exceeds 8,192 sites.".into());
    }
    Ok(Cell { axes, atoms })
}

pub(crate) fn run(request: &Value) -> Result<Value, String> {
    fields(
        request,
        "powder XRD",
        &[
            "source",
            "cif",
            "use_bundled_calcite",
            "wavelength_angstrom",
            "maximum_index",
            "two_theta_min_deg",
            "two_theta_max_deg",
            "form_factors",
        ],
    )?;
    label(request, "source")?;
    let cif = match request.get("use_bundled_calcite") {
        Some(Value::Bool(true)) if request.get("cif").is_none() => {
            include_str!("../../assets/calcite.cif")
        }
        Some(Value::Bool(true)) => return Err("Choose one CIF source.".into()),
        _ => request
            .get("cif")
            .and_then(Value::text)
            .filter(|s| s.len() <= 1_000_000)
            .ok_or("Supply a CIF text value of at most 1 MB.")?,
    };
    let model = cell(cif)?;
    let lambda = bounded(request, "wavelength_angstrom", 0.1, 10.0)?;
    let max = count(request, "maximum_index", 1, 24)? as i32;
    let low = bounded(request, "two_theta_min_deg", 1.0, 170.0)?;
    let high = bounded(request, "two_theta_max_deg", low, 179.0)?;
    if model.atoms.len() * (2 * max + 1).pow(3) as usize > 30_000_000 {
        return Err("Reduce maximum_index for this number of expanded sites.".into());
    }
    let mut factors = default_factors();
    if let Some(overrides) = request.get("form_factors") {
        for row in list(overrides, "neutral scattering factors", 0, 120)? {
            fields(
                row,
                "form-factor coefficients",
                &["element", "a", "b", "c", "source"],
            )?;
            label(row, "source")?;
            let coefficients = |key| -> Result<[f64; 5], String> {
                let values = list(field(row, key)?, "five Gaussian coefficients", 5, 5)?;
                let values = values
                    .iter()
                    .map(|v| {
                        v.number()
                            .filter(|x| x.abs() <= 1e4)
                            .ok_or("Invalid form factor coefficient.")
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                values
                    .try_into()
                    .map_err(|_| "Expected five coefficients.".into())
            };
            factors.insert(
                label(row, "element")?.into(),
                (
                    coefficients("a")?,
                    coefficients("b")?,
                    bounded(row, "c", -1e4, 1e4)?,
                ),
            );
        }
    }
    let atoms: Vec<_> = model
        .atoms
        .iter()
        .map(|(name, site, occupancy)| {
            Ok((
                *site,
                *occupancy,
                factors
                    .get(name)
                    .ok_or_else(|| format!("Supply scattering factors for {name}."))?,
            ))
        })
        .collect::<Result<_, String>>()?;
    let [a, b, c] = model.axes;
    let volume = a.dot(b.cross(c));
    let [recip_a, recip_b, recip_c] = [
        b.cross(c) / volume,
        c.cross(a) / volume,
        a.cross(b) / volume,
    ];
    let mut reflections = Vec::new();
    for h in -max..=max {
        for k in -max..=max {
            for l in -max..=max {
                if (h, k, l) <= (0, 0, 0) {
                    continue;
                }
                let (hh, kk, ll) = (f64::from(h), f64::from(k), f64::from(l));
                let reciprocal = (recip_a * hh + recip_b * kk + recip_c * ll).norm();
                let sin = lambda * reciprocal * 0.5;
                if !(0.0..1.0).contains(&sin) {
                    continue;
                }
                let theta = sin.asin();
                let angle = 2.0 * theta.to_degrees();
                if !(low..=high).contains(&angle) {
                    continue;
                }
                let s2 = (reciprocal / 2.0).powi(2);
                let (real, imag) = atoms.iter().fold(
                    (0.0, 0.0),
                    |(real, imag), &(Vec3(x, y, z), occ, (a, b, c))| {
                        let form = (*c
                            + a.iter().zip(b).map(|(a, b)| a * exp(-b * s2)).sum::<f64>())
                            * occ;
                        let (s, c) = sin_cos(std::f64::consts::TAU * (hh * x + kk * y + ll * z));
                        (real + form * c, imag + form * s)
                    },
                );
                let f2 = real * real + imag * imag;
                let intensity =
                    2.0 * f2 * (1.0 + (2.0 * theta).cos().powi(2)) / (sin * sin * theta.cos());
                if !intensity.is_finite() {
                    return Err(
                        "Scattering coefficients exceed the finite intensity domain.".into(),
                    );
                }
                if intensity > 1e-14 {
                    reflections.push((angle, reciprocal.recip(), [h, k, l], f2, intensity));
                }
            }
        }
    }
    reflections.sort_by(|a, b| a.0.total_cmp(&b.0));
    let maximum = reflections.iter().map(|r| r.4).fold(1e-30, f64::max);
    let output = reflections
        .into_iter()
        .map(|(angle, d, index, f2, intensity)| {
            Value::object([
                (
                    "hkl",
                    Value::Array(index.map(|i| f64::from(i).into()).to_vec()),
                ),
                ("two_theta_deg", angle.into()),
                ("d_angstrom", d.into()),
                ("structure_factor_squared", f2.into()),
                ("relative_intensity", (100.0 * intensity / maximum).into()),
            ])
        })
        .collect();
    Ok(receipt(FORMAT,request,Value::object([
        ("cif_sha256",sha256_hex(cif.as_bytes()).into()),("expanded_sites",(atoms.len() as f64).into()),
        ("volume_angstrom3",volume.into()),("reflections",Value::Array(output)),
        ("reference","https://doi.org/10.1107/S0108767394013292".into()),
        ("scope","Neutral-atom scattering, explicit occupancies and unpolarized Lorentz–polarization correction. Friedel pairs are combined. Equivalent reflections at the same angle remain separate indexed rows.".into()),
    ])))
}
