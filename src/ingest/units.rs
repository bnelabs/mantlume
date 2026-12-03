//! Source labels are retained after canonicalizing compatible quantities.

#[derive(Clone, Copy)]
pub(super) struct Unit {
    pub(super) name: &'static str,
    pub(super) dimension: &'static str,
    scale: f64,
    offset: f64,
}

impl Unit {
    pub(super) fn value(self, value: f64) -> Option<f64> {
        let canonical = value * self.scale + self.offset;
        canonical.is_finite().then_some(canonical)
    }

    pub(super) fn interval(self, width: f64) -> Option<f64> {
        let canonical = width * self.scale;
        canonical.is_finite().then_some(canonical)
    }
}

pub(super) fn lookup(label: &str) -> Option<Unit> {
    let text = label
        .trim()
        .to_lowercase()
        .replace(['μ', 'µ'], "u")
        .replace('²', "2")
        .replace(' ', "");
    let (name, dimension, scale, offset) = match text.as_str() {
        "wt%" | "wt.%" | "weight%" | "mass%" => ("wt%", "mass_fraction", 1.0, 0.0),
        "ppm" | "ug/g" | "mg/kg" => ("ppm", "mass_fraction", 1.0, 0.0),
        "ppb" | "ng/g" | "ug/kg" => ("ppm", "mass_fraction", 0.001, 0.0),
        "mg/l" => ("mg/L", "mass_per_volume", 1.0, 0.0),
        "ug/l" => ("mg/L", "mass_per_volume", 0.001, 0.0),
        "meq/l" => ("meq/L", "charge_concentration", 1.0, 0.0),
        "mol/kgw" | "mol/kgwater" => ("mol/kgw", "molality", 1.0, 0.0),
        "mw/m2" | "mw/m^2" => ("W/m²", "heat_flow", 0.001, 0.0),
        "w/m2" | "w/m^2" => ("W/m²", "heat_flow", 1.0, 0.0),
        "ga" => ("Ma", "time", 1_000.0, 0.0),
        "ma" => ("Ma", "time", 1.0, 0.0),
        "ka" => ("Ma", "time", 0.001, 0.0),
        "yr" | "years" => ("Ma", "time", 1e-6, 0.0),
        "gpa" => ("GPa", "pressure", 1.0, 0.0),
        "kbar" => ("GPa", "pressure", 0.1, 0.0),
        "mpa" => ("GPa", "pressure", 0.001, 0.0),
        "bar" => ("GPa", "pressure", 1e-4, 0.0),
        "°c" | "degc" | "celsius" | "degree_c" => ("°C", "temperature", 1.0, 0.0),
        "k" | "kelvin" => ("°C", "temperature", 1.0, -273.15),
        "m" | "metre" | "meter" => ("m", "length", 1.0, 0.0),
        "km" => ("m", "length", 1_000.0, 0.0),
        "ft" => ("m", "length", 0.3048, 0.0),
        "us-ft" | "ussurveyfoot" => ("m", "length", 1200.0 / 3937.0, 0.0),
        "deg" | "°" | "degrees" | "degrees_east" | "degrees_north" => ("°", "angle", 1.0, 0.0),
        "%" => ("%", "percent", 1.0, 0.0),
        _ => return None,
    };
    Some(Unit {
        name,
        dimension,
        scale,
        offset,
    })
}
