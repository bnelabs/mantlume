#[cfg(any(target_os = "macos", test))]
use crate::geometry::{Vec3, slerp};
use crate::science::Scenario;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

#[cfg(target_os = "macos")]
const EARTH_CREDIT: &str = "NASA Earth Observatory · July 2004";
pub const BOUNDARY_CREDIT: &str = "Bird PB2002 · Nordpil conversion";
pub(crate) const QUAKE_TABLE: &str = include_str!("../assets/earthquakes.csv");
#[cfg(target_os = "macos")]
pub(crate) const TRACK_CREDIT: &str = "GPlates · ZAHIROVIC2022 · 20 Ma samples";
#[cfg(target_os = "macos")]
pub(crate) const LITHOLOGY_CREDIT: &str = "Hartmann & Moosdorf · 0.5° GLiM";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Body {
    Earth,
    Moon,
    Mars,
    Venus,
    Mercury,
    Ceres,
    Vesta,
    Io,
}

impl Body {
    pub const ALL: [Self; 8] = [
        Self::Earth,
        Self::Moon,
        Self::Mars,
        Self::Venus,
        Self::Mercury,
        Self::Ceres,
        Self::Vesta,
        Self::Io,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Earth => "Earth",
            Self::Moon => "Moon",
            Self::Mars => "Mars",
            Self::Venus => "Venus",
            Self::Mercury => "Mercury",
            Self::Ceres => "Ceres",
            Self::Vesta => "Vesta",
            Self::Io => "Io",
        }
    }

    /// Approximate map scale on a sphere, in metres.
    pub fn map_radius_m(self) -> f64 {
        match self {
            Self::Earth => 6_371_000.0,
            Self::Moon => 1_737_400.0,
            Self::Mars => 3_389_500.0,
            Self::Venus => 6_051_800.0,
            Self::Mercury => 2_439_400.0,
            Self::Ceres => 469_700.0,
            Self::Vesta => 262_700.0,
            Self::Io => 1_821_490.0,
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn credit(self) -> &'static str {
        match self {
            Self::Earth => EARTH_CREDIT,
            Self::Moon => "NASA SVS · LRO WAC color mosaic",
            Self::Mars => "NASA / JPL / USGS · Viking mosaic",
            Self::Venus => "NASA / JPL · Magellan radar composite",
            Self::Mercury => "NASA / USGS · MESSENGER enhanced color",
            Self::Ceres => "NASA / DLR · Dawn color-shaded relief",
            Self::Vesta => "NASA / DLR · Dawn true-color mosaic",
            Self::Io => "USGS / JPL / Caltech · Galileo and Voyager",
        }
    }

    #[cfg(target_os = "macos")]
    pub fn image(self) -> Result<std::borrow::Cow<'static, [u8]>, String> {
        use crate::reference_data;
        use std::borrow::Cow;

        let bundled: &[u8] = match self {
            Self::Earth => include_bytes!("../assets/earth.jpg"),
            Self::Moon => include_bytes!("../assets/moon.jpg"),
            Self::Mars => include_bytes!("../assets/mars.jpg"),
            Self::Venus => include_bytes!("../assets/venus.jpg"),
            Self::Io => include_bytes!("../assets/io.jpg"),
            Self::Mercury => return reference_data::MERCURY_IMAGE.read().map(Cow::Owned),
            Self::Ceres => return reference_data::CERES_IMAGE.read().map(Cow::Owned),
            Self::Vesta => return reference_data::VESTA_IMAGE.read().map(Cow::Owned),
        };
        Ok(Cow::Borrowed(bundled))
    }

    pub fn geology(self) -> Option<&'static GeologicMap> {
        static MOON: OnceLock<GeologicMap> = OnceLock::new();
        static MARS: OnceLock<GeologicMap> = OnceLock::new();
        match self {
            Self::Moon => Some(MOON.get_or_init(|| {
                GeologicMap::new(
                    include_bytes!("../assets/moon-geology.bin"),
                    include_str!("../assets/moon-units.tsv"),
                    1440,
                )
            })),
            Self::Mars => Some(MARS.get_or_init(|| {
                GeologicMap::new(
                    include_bytes!("../assets/mars-geology.bin"),
                    include_str!("../assets/mars-units.tsv"),
                    1440,
                )
            })),
            _ => None,
        }
    }

    pub fn geologic_credit(self) -> &'static str {
        match self {
            Self::Moon => "USGS · Unified lunar geologic map · 1∶5 M",
            Self::Mars => "USGS · SIM 3292 · 1∶20 M",
            _ => "Geology",
        }
    }
}

pub struct GeologicUnit {
    pub code: &'static str,
    pub name: &'static str,
    #[cfg(any(target_os = "macos", test))]
    pub(crate) color: [u8; 3],
}

pub struct GeologicMap {
    grid: &'static [u8],
    units: Vec<GeologicUnit>,
    width: usize,
}

impl GeologicMap {
    fn new(grid: &'static [u8], legend: &'static str, width: usize) -> Self {
        let units = legend
            .lines()
            .map(|row| {
                let mut fields = row.split('\t');
                let code = fields.next().expect("missing mapped unit code");
                let name = fields.next().expect("missing mapped unit name");
                let _color: [u8; 3] = std::array::from_fn(|_| {
                    fields
                        .next()
                        .expect("missing unit color")
                        .parse()
                        .expect("invalid RGB channel")
                });
                GeologicUnit {
                    code,
                    name,
                    #[cfg(any(target_os = "macos", test))]
                    color: _color,
                }
            })
            .collect();
        Self { grid, units, width }
    }

    pub fn at(&self, latitude: f64, longitude: f64) -> Option<&GeologicUnit> {
        let height = self.grid.len() / self.width;
        let x = ((longitude + 180.0).rem_euclid(360.0) * self.width as f64 / 360.0) as usize;
        let y =
            (((90.0 - latitude.clamp(-90., 90.)) * height as f64 / 180.0) as usize).min(height - 1);
        let class = self.grid[y * self.width + x] as usize;
        if class == 0 {
            None
        } else {
            self.units.get(class - 1)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Site {
    pub body: Body,
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    pub source: String,
    pub kind: String,
    #[cfg(target_os = "macos")]
    pub(crate) diameter_km: Option<f64>,
    pub url: String,
    #[cfg(target_os = "macos")]
    pub(crate) user: bool,
    pub scenario: Option<Scenario>,
}

#[cfg(target_os = "macos")]
impl Site {
    pub(crate) fn point(&self) -> Vec3 {
        Vec3::from_geo(self.latitude, self.longitude)
    }
}

pub fn sites() -> Vec<Site> {
    let volcanoes = include_str!("../assets/volcanoes.tsv")
        .lines()
        .filter_map(|row| {
            let mut fields = row.split('\t');
            let name = fields.next()?.into();
            let latitude = fields.next()?.parse().ok()?;
            let longitude = fields.next()?.parse().ok()?;
            let number = fields.next()?;
            let kind = fields.next()?.into();
            Some(Site {
                body: Body::Earth,
                name,
                latitude,
                longitude,
                kind,
                #[cfg(target_os = "macos")]
                diameter_km: None,
                #[cfg(target_os = "macos")]
                user: false,
                scenario: None,
                source: "NOAA NCEI · Significant Volcanic Eruptions".into(),
                url: if number.parse::<u32>().is_ok() {
                    format!("https://volcano.si.edu/volcano.cfm?vn={number}")
                } else {
                    "https://www.ncei.noaa.gov/products/natural-hazards/volcanoes".into()
                },
            })
        });
    let planetary = include_str!("../assets/planetary-names.tsv")
        .lines()
        .filter_map(|row| {
            let mut fields = row.split('\t');
            let body_name = fields.next()?;
            let body = Body::ALL
                .into_iter()
                .find(|b| body_name.eq_ignore_ascii_case(b.name()))?;
            let name = fields.next()?.into();
            let latitude = fields.next()?.parse().ok()?;
            let longitude = fields.next()?.parse().ok()?;
            let kind = fields.next()?.into();
            let _diameter = fields.next()?;
            let url = fields.next()?.into();
            Some(Site {
                body,
                name,
                latitude,
                longitude,
                kind,
                #[cfg(target_os = "macos")]
                diameter_km: _diameter.parse::<f64>().ok().filter(|value| *value >= 0.0),
                url,
                #[cfg(target_os = "macos")]
                user: false,
                scenario: None,
                source: "IAU / USGS · Gazetteer of Planetary Nomenclature".into(),
            })
        });
    volcanoes.chain(planetary).collect()
}

#[cfg(any(target_os = "macos", test))]
pub(crate) struct Quake {
    pub(crate) position: Vec3,
    pub(crate) magnitude: f64,
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn earthquakes() -> Vec<Quake> {
    QUAKE_TABLE
        .lines()
        .skip(1)
        .filter_map(|row| {
            let mut fields = row.split(',');
            let latitude = fields.next()?.parse().ok()?;
            let longitude = fields.next()?.parse().ok()?;
            let magnitude = fields.next()?.parse().ok()?;
            Some(Quake {
                position: Vec3::from_geo(latitude, longitude),
                magnitude,
            })
        })
        .collect()
}

#[cfg(target_os = "macos")]
pub(crate) struct FieldNote {
    pub body: Body,
    pub title: &'static str,
    pub latitude: f64,
    pub longitude: f64,
    pub detail: &'static str,
    pub credit: &'static str,
    pub url: &'static str,
}

#[cfg(target_os = "macos")]
pub(crate) const FIELD_NOTES: &[FieldNote] = &[
    FieldNote {
        body: Body::Earth,
        title: "Kīlauea fissure 17",
        latitude: 19.468,
        longitude: -154.906,
        detail: "One fissure of Kīlauea’s 2018 eruption tapped a volatile-rich dacitic melt. Geochemistry suggests that it sat and crystallized in the rift for over 60 years before a new intrusion mobilized it.",
        credit: "USGS · Petrologic study of fissure 17",
        url: "https://www.usgs.gov/publications/explosive-activity-kilaueas-lower-east-rift-zone-fueled-a-volatile-rich-dacitic-melt",
    },
    FieldNote {
        body: Body::Moon,
        title: "Shorty crater",
        latitude: 20.22,
        longitude: 30.62,
        detail: "Apollo 17’s orange soil contains tiny volcanic glass spheres. The glass records a fire fountain, even though the astronauts sampled it at the rim of an impact crater.",
        credit: "NASA · Apollo 17 orange soil",
        url: "https://science.nasa.gov/image-article/apod-2001-may-23-strange-orange-soil-on-the-moon/",
    },
    FieldNote {
        body: Body::Mars,
        title: "Nili Fossae",
        latitude: 22.0,
        longitude: 77.0,
        detail: "Orbital spectra exposed magnesium carbonate in an olivine-rich unit. Its survival places a local constraint on how persistently acidic the water that altered the rock could have been.",
        credit: "Ehlmann et al. · CRISM, 2008",
        url: "https://doi.org/10.1126/science.1164759",
    },
    FieldNote {
        body: Body::Ceres,
        title: "Occator crater",
        latitude: 19.8193,
        longitude: -120.665,
        detail: "Dawn spectra found hydrated sodium chloride in Cerealia Facula. The salt loses its water quickly at the surface, making its presence evidence of very recent emplacement by brine.",
        credit: "De Sanctis et al. · Dawn VIR, 2020",
        url: "https://doi.org/10.1038/s41550-020-1138-8",
    },
];

#[cfg(target_os = "macos")]
pub(crate) fn boundary_lines() -> Vec<Vec<Vec3>> {
    read_lines(include_str!("../assets/plate-boundaries.txt"))
}

#[cfg(target_os = "macos")]
pub fn lunar_structures() -> Vec<Vec<Vec3>> {
    read_lines(include_str!("../assets/moon-structures.txt"))
}

#[cfg(target_os = "macos")]
fn read_lines(contents: &str) -> Vec<Vec<Vec3>> {
    contents
        .split('>')
        .map(|segment| {
            segment
                .lines()
                .filter_map(|line| line.split_once(','))
                .filter_map(|(lat, lon)| Some(Vec3::from_geo(lat.parse().ok()?, lon.parse().ok()?)))
                .collect::<Vec<_>>()
        })
        .filter(|line| line.len() > 1)
        .collect()
}

#[cfg(any(target_os = "macos", test))]
#[derive(Clone)]
pub(crate) struct Track {
    pub(crate) name: String,
    pub(crate) points: Vec<(f64, Vec3)>,
}

#[cfg(any(target_os = "macos", test))]
impl Track {
    pub(crate) fn at(&self, age: f64) -> Vec3 {
        let next = self
            .points
            .partition_point(|(sample_age, _)| *sample_age <= age);
        if next == 0 {
            return self.points[0].1;
        }
        if next == self.points.len() {
            return self.points[next - 1].1;
        }
        let (low, a) = self.points[next - 1];
        let (high, b) = self.points[next];
        slerp(a, b, (age - low) / (high - low))
    }
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn tracks() -> Vec<Track> {
    let mut tracks = Vec::<Track>::new();
    for row in include_str!("../assets/plate-history.csv").lines().skip(1) {
        let fields: Vec<_> = row.split(',').collect();
        if let [age, name, lat, lon] = fields.as_slice() {
            let coordinates = (age.parse(), lat.parse(), lon.parse());
            if let (Ok(age), Ok(lat), Ok(lon)) = coordinates {
                if !tracks.iter().any(|track| track.name == *name) {
                    tracks.push(Track {
                        name: (*name).into(),
                        points: Vec::new(),
                    });
                }
                if let Some(path) = tracks.iter_mut().find(|track| track.name == *name) {
                    path.points.push((age, Vec3::from_geo(lat, lon)));
                }
            }
        }
    }
    for track in &mut tracks {
        track.points.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    tracks
}

pub const ROCK_CLASSES: [&str; 17] = [
    "No land class",
    "Unconsolidated sediment",
    "Basic volcanic",
    "Siliciclastic sedimentary",
    "Basic plutonic",
    "Mixed sedimentary",
    "Carbonate sedimentary",
    "Acidic volcanic",
    "Metamorphic",
    "Acidic plutonic",
    "Intermediate volcanic",
    "Water",
    "Pyroclastic",
    "Intermediate plutonic",
    "Evaporite",
    "No data",
    "Ice or glacier",
];

pub fn lithology(latitude: f64, longitude: f64) -> u8 {
    const GRID: &[u8; 720 * 360] = include_bytes!("../assets/glim.bin");
    let x = (((longitude + 180.0).rem_euclid(360.0)) * 2.0).floor() as usize;
    let y = (((90.0 - latitude.clamp(-90.0, 90.0)) * 2.0).floor() as usize).min(359);
    GRID[y * 720 + x]
}

pub fn import_sites(path: &Path) -> Result<Vec<Site>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut contents = String::new();
    file.take(4_000_001)
        .read_to_string(&mut contents)
        .map_err(|e| format!("The sample file must be readable UTF-8 CSV. {e}"))?;
    if contents.len() > 4_000_000 {
        return Err("Choose a sample CSV under 4 MB.".into());
    }
    parse_sites(contents.trim_start_matches('\u{feff}'))
}

fn parse_sites(contents: &str) -> Result<Vec<Site>, String> {
    let rows = csv_rows(contents)?;
    let header = rows
        .first()
        .ok_or("The file does not contain a CSV header.")?;
    let find = |name: &str| {
        header
            .iter()
            .position(|key| key.trim().eq_ignore_ascii_case(name))
    };
    let lookup = |name: &str| find(name).ok_or_else(|| format!("Missing CSV column {name}."));
    let name_column = lookup("name")?;
    let lat_column = lookup("latitude")?;
    let lon_column = lookup("longitude")?;
    let source_column = find("source");
    let chemistry = [find("ph"), find("calcium_molkg"), find("carbon_molkg")];
    if chemistry.iter().any(Option::is_some) && chemistry.iter().any(Option::is_none) {
        return Err(
            "Provide all three chemistry columns ph, calcium_molkg and carbon_molkg.".into(),
        );
    }

    let mut sites = Vec::new();
    for (index, row) in rows.iter().enumerate().skip(1) {
        if row.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        if row.len() != header.len() {
            return Err(format!(
                "CSV record {} has the wrong number of fields.",
                index + 1
            ));
        }
        let name = row[name_column].trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(format!(
                "CSV record {} needs a name up to 120 characters.",
                index + 1
            ));
        }
        let number = |column: usize, name: &str| -> Result<f64, String> {
            let value = row[column].trim().parse::<f64>().unwrap_or(f64::NAN);
            if !value.is_finite() {
                return Err(format!("CSV record {} has invalid {name}.", index + 1));
            }
            Ok(value)
        };
        let latitude = number(lat_column, "latitude")?;
        let longitude = number(lon_column, "longitude")?;
        if !(-90.0..=90.0).contains(&latitude) || !(-180.0..=180.0).contains(&longitude) {
            return Err(format!(
                "CSV record {} is outside geographic degrees.",
                index + 1
            ));
        }
        let scenario = if let [Some(ph), Some(ca), Some(c)] = chemistry {
            if [ph, ca, c].iter().all(|&i| row[i].trim().is_empty()) {
                None
            } else {
                Some(
                    Scenario {
                        ph: number(ph, "pH")?,
                        calcium: number(ca, "calcium")?,
                        carbon: number(c, "inorganic carbon")?,
                        ..Scenario::default()
                    }
                    .validate()
                    .map_err(|e| format!("CSV record {}. {e}", index + 1))?,
                )
            }
        } else {
            None
        };
        let source = source_column.map(|column| row[column].trim()).unwrap_or("");
        sites.push(Site {
            body: Body::Earth,
            name: name.into(),
            latitude,
            longitude,
            source: if source.is_empty() {
                "User import".into()
            } else {
                source.into()
            },
            kind: "Georeferenced sample".into(),
            #[cfg(target_os = "macos")]
            diameter_km: None,
            url: String::new(),
            #[cfg(target_os = "macos")]
            user: true,
            scenario,
        });
    }
    if sites.is_empty() {
        return Err("The CSV did not contain any sample records.".into());
    }
    if sites.len() > 20_000 {
        return Err("Import no more than 20,000 samples in a single file.".into());
    }
    Ok(sites)
}

pub(crate) fn csv_rows(input: &str) -> Result<Vec<Vec<String>>, String> {
    delimited_rows(input, ',')
}

pub(crate) fn delimited_rows(input: &str, delimiter: char) -> Result<Vec<Vec<String>>, String> {
    read_delimited_rows(input, delimiter, false)
}

pub(crate) fn read_delimited_rows(
    input: &str,
    delimiter: char,
    allow_literal_quotes: bool,
) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut characters = input.chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(character) = characters.next() {
        if quoted {
            if character == '"' {
                if characters.peek() == Some(&'"') {
                    characters.next();
                    field.push('"');
                } else {
                    quoted = false;
                    closed = true;
                }
            } else {
                field.push(character);
            }
            continue;
        }
        match character {
            '"' if field.is_empty() && !closed => quoted = true,
            c if c == delimiter => {
                row.push(std::mem::take(&mut field));
                closed = false;
            }
            '\n' | '\r' => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                closed = false;
            }
            '"' if allow_literal_quotes && !closed => field.push(character),
            '"' => return Err("Unexpected quotation mark in a CSV field.".into()),
            c if closed && allow_literal_quotes && matches!(c, ' ' | '\t') => {}
            _ if closed => return Err("Unexpected text after a quoted CSV field.".into()),
            _ => field.push(character),
        }
    }
    if quoted {
        return Err("A quoted CSV field was never closed.".into());
    }
    if closed || !row.is_empty() || !field.is_empty() {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_units_and_catalogues_use_verified_control_points() {
        let martian_unit = Body::Mars.geology().unwrap().at(18.65, -133.8).unwrap();
        assert_eq!(martian_unit.code, "Ave");
        assert_eq!(martian_unit.color, [204, 124, 89]);
        assert!(Body::Moon.geology().unwrap().at(20.19, 30.77).is_some());
        assert_eq!(lithology(37.748, 14.999), 5);
        let quakes = earthquakes();
        assert_eq!(quakes.len(), 2_130);
        let (lat, lon) = quakes[0].position.geo();
        assert!((lat + 20.9273).abs() < 1e-8);
        assert!((lon - 169.3819).abs() < 1e-8);
        assert_eq!(quakes[0].magnitude, 5.5);
        let places = sites();
        assert_eq!(places.len(), 14_264 + 279);
        let pele = places
            .iter()
            .find(|site| site.body == Body::Io && site.name == "Pele")
            .unwrap();
        assert!((pele.longitude - 104.72).abs() < 0.01);
    }

    #[test]
    fn imports_quoted_site_and_assay_fields() {
        let rows = parse_sites("name,latitude,longitude,source,ph,calcium_molkg,carbon_molkg\r\n\"Field, A\",37,15,\"Lab \"\"north\"\"\",7,0.001,0.002\r\n").unwrap();
        assert_eq!(rows[0].name, "Field, A");
        assert_eq!(rows[0].source, "Lab \"north\"");
        assert_eq!(rows[0].scenario.unwrap().calcium, 0.001);
        assert!(parse_sites("name,latitude,longitude\nBad,91,15\n").is_err());
        assert!(parse_sites("name,latitude,longitude,ph\nBad,37,15,7\n").is_err());
    }

    #[test]
    fn plate_tracks_use_publisher_coordinates_at_control_points() {
        let loaded = tracks();
        assert_eq!(loaded.len(), 2);
        let [first, _] = loaded.as_slice() else {
            panic!("missing tracks")
        };
        let (lat, lon) = first.at(0.0).geo();
        assert!((lat + 33.9249).abs() < 1e-8);
        assert!((lon - 18.4241).abs() < 1e-8);
    }
}
