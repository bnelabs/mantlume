//! Sources with a reproducible offline Palikoi pack.

use super::Pack;
use crate::data::Body;
use crate::json::Value;
use std::path::Path;

const GLOBAL: &str = "https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.1";
const REGIONAL: &str = "https://github.com/bnelabs/palikoi/releases/tag/v0.2.0-alpha.2";
const PLANETARY: &str = "https://github.com/bnelabs/palikoi/releases/tag/v0.2.1";

pub(crate) struct Preset {
    pub(crate) id: &'static str,
    pub(crate) body: Body,
    pub(crate) name: &'static str,
    pub(crate) coverage: &'static str,
    pub(crate) scale: &'static str,
    pub(crate) publisher: &'static str,
    pub(crate) source_url: &'static str,
    pub(crate) release_url: Option<&'static str>,
    pub(crate) view: (f64, f64, f64),
}

impl Preset {
    pub(crate) fn open(&self, path: &Path) -> Result<Pack, String> {
        let pack = Pack::open(path)?;
        self.check(&pack)?;
        Ok(pack)
    }

    pub(crate) fn check(&self, pack: &Pack) -> Result<(), String> {
        if pack.id == self.id && pack.body == self.body {
            Ok(())
        } else {
            Err(format!(
                "Choose the {} pack ({}). The selected pack is {}.",
                self.name, self.id, pack.id
            ))
        }
    }

    fn metadata(&self) -> Value {
        let (latitude, longitude, zoom) = self.view;
        Value::object([
            ("id", self.id.into()),
            ("body", self.body.name().into()),
            ("name", self.name.into()),
            ("coverage", self.coverage.into()),
            ("scale", self.scale.into()),
            ("publisher", self.publisher.into()),
            ("source_url", self.source_url.into()),
            (
                "release_url",
                self.release_url.map_or(Value::Null, Value::from),
            ),
            (
                "view",
                Value::object([
                    ("latitude", latitude.into()),
                    ("longitude", longitude.into()),
                    ("zoom", zoom.into()),
                ]),
            ),
        ])
    }
}

pub(crate) fn preset(id: &str) -> Result<&'static Preset, String> {
    PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| format!("Unknown atlas catalog pack {id}. Run palikoi atlas catalog."))
}

pub(crate) const PRESETS: &[Preset] = &[
    Preset {
        id: super::subsurface::PACK_ID,
        body: Body::Earth,
        name: "United States · New Jersey shelf boreholes",
        coverage: "Three New Jersey shelf boreholes with measured core recovery and separately interpreted seismic boundary picks. Depths are measured below each hole’s local seafloor.",
        scale: "612 core runs · 87 seismic boundary records",
        publisher: "Expedition 313 Scientists (2010) · PANGAEA",
        source_url: super::subsurface::PORTAL,
        release_url: None,
        view: (39.565713, -73.497247, 450.0),
    },
    Preset {
        id: "earth-zahirovic-2022",
        body: Body::Earth,
        name: "EarthByte · Global plate reconstruction",
        coverage: "Resolved plate boundaries, deformation networks and finite rotations, from present to 410 Ma.",
        scale: "Global model · 1 Ma topology snapshots",
        publisher: "Zahirovic et al. · EarthByte",
        source_url: "https://doi.org/10.5281/zenodo.14188878",
        release_url: None,
        view: (12.0, 13.0, 1.0),
    },
    Preset {
        id: "earth-uk-buchan-observations",
        body: Body::Earth,
        name: "Scotland · Buchan metamorphic specimens",
        coverage: "Monazite grain analyses at nine specimen locations with three selectable apparent age systems and seven whole-rock assays.",
        scale: "100 m British National Grid references",
        publisher: "Pattison and Goldsmith · Geological Society of London",
        source_url: "https://doi.org/10.6084/m9.figshare.16515396.v1",
        release_url: None,
        view: (57.6664, -2.6530, 150.0),
    },
    Preset {
        id: "earth-turkiye-lake-van-ages",
        body: Body::Earth,
        name: "Türkiye · North Lake Van",
        coverage: "45 dated volcanic specimens with WGS84 locations and 2σ K–Ar age uncertainties from the corrected Lebedev, Sharkov, Keskin and Oyan study.",
        scale: "Specimen observations",
        publisher: "Doklady Earth Sciences · corrected 2010 publication",
        source_url: "https://doi.org/10.1134/S1028334X10110309",
        release_url: None,
        view: (39.130_160, 43.412_960, 62.0),
    },
    Preset {
        id: "earth-switzerland-swisstopo-500k",
        body: Body::Earth,
        name: "Switzerland",
        coverage: "Surface geology and tectonic discontinuities across Switzerland and the surrounding source footprint.",
        scale: "1:500,000",
        publisher: "Federal Office of Topography swisstopo",
        source_url: "https://www.swisstopo.admin.ch/en/geomaps-500-vector",
        release_url: None,
        view: (46.8, 8.25, 26.0),
    },
    Preset {
        id: "earth-ireland-gsi-100k",
        body: Body::Earth,
        name: "Ireland",
        coverage: "Bedrock units, outcrops and structural observations for the Republic of Ireland.",
        scale: "1:100,000",
        publisher: "Geological Survey Ireland",
        source_url: "https://data.gov.ie/dataset/bedrock-geology-1100000-ireland-roi-itm",
        release_url: Some(REGIONAL),
        view: (53.3, -8.2, 12.0),
    },
    Preset {
        id: "earth-uk-bgs-625k",
        body: Body::Earth,
        name: "United Kingdom",
        coverage: "Bedrock and superficial deposits for Great Britain and the published Northern Ireland footprint.",
        scale: "1:625,000",
        publisher: "British Geological Survey",
        source_url: "https://www.bgs.ac.uk/datasets/bgs-geology-625k/",
        release_url: Some(REGIONAL),
        view: (54.6, -3.1, 7.0),
    },
    Preset {
        id: "earth-australia-survey-units",
        body: Body::Earth,
        name: "Australia · geological units",
        coverage: "National compilation of surface geological units and their stratigraphic records.",
        scale: "1:1,000,000",
        publisher: "Geoscience Australia",
        source_url: "https://doi.org/10.26186/74619",
        release_url: Some(GLOBAL),
        view: (-25.5, 134.5, 2.5),
    },
    Preset {
        id: "earth-australia-survey-structures",
        body: Body::Earth,
        name: "Australia · contacts and structures",
        coverage: "National compilation of geological contacts, faults and shear-displacement features.",
        scale: "1:1,000,000",
        publisher: "Geoscience Australia",
        source_url: "https://doi.org/10.26186/74619",
        release_url: Some(GLOBAL),
        view: (-25.5, 134.5, 2.5),
    },
    Preset {
        id: "earth-ontario-grenville",
        body: Body::Earth,
        name: "Ontario Grenville",
        coverage: "Flinton Group survey coverage and eight Whetstone Lake georeferenced whole-rock assays.",
        scale: "1:250,000",
        publisher: "Geological Survey of Canada · Ontario Geological Survey",
        source_url: "https://doi.org/10.4095/pf995j5tgu",
        release_url: Some("https://github.com/bnelabs/palikoi/releases/tag/v0.5.0"),
        view: (44.68443, -77.8038, 15.0),
    },
    Preset {
        id: "earth-hawaii-usgs-of2007-1089",
        body: Body::Earth,
        name: "Hawaiʻi",
        coverage: "Eight principal Hawaiian islands with volcanic units, faults, dykes and ash localities.",
        scale: "mostly 1:100,000",
        publisher: "U.S. Geological Survey",
        source_url: "https://pubs.usgs.gov/of/2007/1089/",
        release_url: Some(REGIONAL),
        view: (20.7, -157.1, 11.0),
    },
    Preset {
        id: "earth-global-geology-gsc",
        body: Body::Earth,
        name: "Global Earth · bedrock domains",
        coverage: "Global generalized geology, tectonic classes, boundaries and Antarctic layers.",
        scale: "about 1:20,000,000 to 1:35,000,000",
        publisher: "Geological Survey of Canada",
        source_url: "https://doi.org/10.4095/223767",
        release_url: Some(GLOBAL),
        view: (37.748, 14.999, 1.0),
    },
    Preset {
        id: "earth-relief-etopo2",
        body: Body::Earth,
        name: "Global Earth · elevation",
        coverage: "Cell-centered land elevation and bathymetry with the original sea-level reference.",
        scale: "2 arcminutes",
        publisher: "NOAA National Centers for Environmental Information",
        source_url: "https://www.ngdc.noaa.gov/mgg/global/relief/ETOPO2/ETOPO2v2-2006/ETOPO2v2c/ETOPO2v2c_ReadMe.txt",
        release_url: Some(GLOBAL),
        view: (37.748, 14.999, 1.0),
    },
    Preset {
        id: "moon-apollo15-hadley",
        body: Body::Moon,
        name: "Apollo 15 · Hadley–Apennine",
        coverage: "Local survey polygons, native LROC terrain and two Station 9A basalt assays.",
        scale: "1:50,000 geology · 5 m terrain",
        publisher: "USGS · NASA LROC and Apollo",
        source_url: "https://data.lroc.im-ldi.com/lroc/view_rdr_product/NAC_DTM_APOLLO15_2_E260N0036",
        release_url: Some(PLANETARY),
        view: (26.13048, 3.56367, 105.0),
    },
    Preset {
        id: "mars-gale-bradbury",
        body: Body::Mars,
        name: "Curiosity · Gale and Bradbury",
        coverage: "Traced geomorphic units, a native terrain window and three Jake_M APXS observations.",
        scale: "about 35 m/px map source · 1 m terrain",
        publisher: "NASA Curiosity science team · HiRISE",
        source_url: "https://doi.org/10.1126/science.1242777",
        release_url: Some(PLANETARY),
        view: (-4.59044, 137.44535, 105.0),
    },
    Preset {
        id: "mars-jezero-nili-75k",
        body: Body::Mars,
        name: "Jezero and Nili Planum",
        coverage: "Mapped units, contacts, channels and surface features. The published GIS reports about 100–200 m of offset relative to controlled Mars 2020 imagery.",
        scale: "1:75,000",
        publisher: "Vivian Sun and Kathryn Stack · USGS SIM 3464",
        source_url: "https://doi.org/10.3133/sim3464",
        release_url: None,
        view: (18.4447, 77.4508, 350.0),
    },
    Preset {
        id: "earth-literature-zircon-ages",
        body: Body::Earth,
        name: "Published zircon ages",
        coverage: "Georeferenced analytical observations linked to the original papers, sample identifiers and the public data compilation.",
        scale: "Sample and analytical spot records",
        publisher: "Original authors · Wu, Fang and Ji public compilation",
        source_url: "https://doi.org/10.5281/zenodo.8303076",
        release_url: None,
        view: (20.71, -8.0, 1.0),
    },
];

pub(crate) fn metadata() -> Value {
    Value::Array(PRESETS.iter().map(Preset::metadata).collect())
}

pub(crate) struct Database {
    pub(crate) id: &'static str,
    pub(crate) jurisdiction: &'static str,
    pub(crate) name: &'static str,
    pub(crate) publisher: &'static str,
    pub(crate) coverage: &'static str,
    pub(crate) records: &'static str,
    pub(crate) metadata: &'static str,
    pub(crate) url: &'static str,
    pub(crate) age_table: bool,
}

pub(crate) const DATABASES: &[Database] = &[
    Database {
        id: "nasa-pds",
        jurisdiction: "Planetary",
        name: "NASA Planetary Data System",
        publisher: "NASA",
        coverage: "Solar System missions and laboratory collections",
        records: "Bundles, collections, calibrated images, spectra, topography and mission observations",
        metadata: "Product identifiers, processing level, instrument, target, coordinates, time, units and labels",
        url: "https://pds.nasa.gov/",
        age_table: false,
    },
    Database {
        id: "nasa-trek",
        jurisdiction: "Planetary",
        name: "NASA Solar System Treks",
        publisher: "NASA JPL",
        coverage: "Planetary bodies with published map services",
        records: "Global mosaics and local landing-site imagery, terrain and mapped layers",
        metadata: "Mission, instrument, footprint, grid, image resolution and WMTS matrix",
        url: "https://trek.nasa.gov/tiles/",
        age_table: false,
    },
    Database {
        id: "usgs-astropedia",
        jurisdiction: "Planetary",
        name: "USGS Astropedia",
        publisher: "USGS Astrogeology Science Center",
        coverage: "Solar System bodies",
        records: "Geologic maps, vector units, numerical grids, orthomosaics and terrain",
        metadata: "Map scale or pixel spacing, coordinate reference system, footprint, citation and source files",
        url: "https://astrogeology.usgs.gov/search",
        age_table: false,
    },
    Database {
        id: "esa-psa",
        jurisdiction: "Planetary",
        name: "ESA Planetary Science Archive",
        publisher: "European Space Agency",
        coverage: "ESA and partner planetary missions",
        records: "Search by target, mission, instrument and product, including images and spectra",
        metadata: "Mission, instrument, observation time, product ID and PDS labels",
        url: "https://psa.esa.int/psa/",
        age_table: false,
    },
    Database {
        id: "jaxa-darts",
        jurisdiction: "Planetary",
        name: "JAXA DARTS",
        publisher: "ISAS / Japan Aerospace Exploration Agency",
        coverage: "Japanese space missions, including SELENE and Hayabusa",
        records: "Mission data releases, observations and processed data products",
        metadata: "Mission, target, instrument, file formats, product identifiers and archive documentation",
        url: "https://darts.isas.jaxa.jp/en/",
        age_table: false,
    },
    Database {
        id: "usgs-geochron",
        jurisdiction: "US",
        name: "USGS Geochron",
        publisher: "U.S. Geological Survey",
        coverage: "United States with additional published localities",
        records: "Select dating method, sample summaries or analytical records and a map area",
        metadata: "Sample and analysis IDs, material, coordinates, age, uncertainty, methods and original citation",
        url: "https://www.usgs.gov/tools/usgs-geochron-database-explorer",
        age_table: true,
    },
    Database {
        id: "usgs-map-catalog",
        jurisdiction: "US",
        name: "United States · Geologic Map Catalog",
        publisher: "USGS and Association of American State Geologists",
        coverage: "United States and territories",
        records: "Filter maps and available GIS by area, scale, theme and publisher",
        metadata: "Map title, authors, publication year, scale, geographic footprint and download availability",
        url: "https://ngmdb.usgs.gov/",
        age_table: false,
    },
    Database {
        id: "geoscience-australia",
        jurisdiction: "AU",
        name: "Australia · National geochronology",
        publisher: "Geoscience Australia",
        coverage: "Australia",
        records: "Sample ages and full analytical isotope data where available",
        metadata: "Material, geologic unit, field location, method, lab standard, error and source references",
        url: "https://www.ga.gov.au/scientific-topics/disciplines/geochronology",
        age_table: true,
    },
    Database {
        id: "gsc-cdogs",
        jurisdiction: "CA",
        name: "Canada · CDoGS",
        publisher: "Geological Survey of Canada · Natural Resources Canada",
        coverage: "Canada, by original survey area",
        records: "Survey-level and sample-level geochemical results",
        metadata: "Sample medium, location, analytical method, element units, original map and publication",
        url: "https://geochem.nrcan.gc.ca/cdogs/",
        age_table: false,
    },
    Database {
        id: "brgm-infoterre",
        jurisdiction: "FR",
        name: "France · InfoTerre",
        publisher: "BRGM",
        coverage: "France, with product-specific overseas coverage",
        records: "Geological maps by scale and subsurface records by borehole",
        metadata: "Map scale, geologic class, borehole identifier and depth, units and original report",
        url: "https://infoterre.brgm.fr/",
        age_table: false,
    },
    Database {
        id: "gsj-seamless",
        jurisdiction: "JP",
        name: "Japan · Seamless geology",
        publisher: "Geological Survey of Japan / AIST",
        coverage: "Japan",
        records: "National 1:200,000 geology, units and source-map sheets",
        metadata: "Lithology, age, mapping scale, edition, legend and service documentation",
        url: "https://gbank.gsj.jp/seamless/use_en.html",
        age_table: false,
    },
    Database {
        id: "mta-earth-sciences",
        jurisdiction: "TR",
        name: "Türkiye · Earth Sciences Map Viewer",
        publisher: "Maden Tetkik ve Arama Genel Müdürlüğü",
        coverage: "Türkiye",
        records: "Geology, active faults and other published thematic maps",
        metadata: "Product coverage, map and legend, with access terms set by the publisher",
        url: "https://yerbilimleri.mta.gov.tr/",
        age_table: false,
    },
    Database {
        id: "usgs-usmin",
        jurisdiction: "US",
        name: "United States · USMIN deposits",
        publisher: "U.S. Geological Survey",
        coverage: "United States, with occurrence coverage defined per commodity release",
        records: "Commodity-specific locations, deposit references, and footprints where available",
        metadata: "Commodity, location basis, exact release DOI and terms",
        url: "https://www.usgs.gov/data/indium-deposits-united-states",
        age_table: false,
    },
    Database {
        id: "cgs-fault-activity",
        jurisdiction: "US-CA",
        name: "California · statewide fault activity map",
        publisher: "California Geological Survey",
        coverage: "California · state overview at nominal 1:750,000",
        records: "The original state fault activity map and its publisher legend",
        metadata: "Edition, statewide scale, activity categories, source credits and copyright terms",
        url: "https://maps.conservation.ca.gov/cgs/metadata/GDM_006_FAM_750k_v2_metadata.html",
        age_table: false,
    },
    Database {
        id: "usgs-qfaults",
        jurisdiction: "US",
        name: "United States · Quaternary faults and folds",
        publisher: "U.S. Geological Survey and source survey partners",
        coverage: "United States, across published mapping footprints",
        records: "Regional mapped Quaternary fault traces, sections and associated reports",
        metadata: "Trace scale, mapping method and certainty, activity-age class and source credits",
        url: "https://www.usgs.gov/programs/earthquake-hazards/earthquake-geology",
        age_table: false,
    },
    Database {
        id: "usgs-earthquakes",
        jurisdiction: "Global",
        name: "USGS · global earthquakes (FDSN)",
        publisher: "U.S. Geological Survey",
        coverage: "Global, including Türkiye / Anatolia, Mediterranean and active plate boundaries",
        records: "Catalogued earthquake hypocenters (M >= 3.0) with magnitude, depth and origin time",
        metadata: "Event ID, magnitude type, depth in km, locality and contributing seismic network",
        url: "https://earthquake.usgs.gov/fdsnws/event/1/",
        age_table: false,
    },
    Database {
        id: "macrostrat",
        jurisdiction: "Global",
        name: "Macrostrat · stratigraphy",
        publisher: "Macrostrat",
        coverage: "Global integrated geologic map, with detailed surveys and stratigraphic columns where available",
        records: "Map polygons, regional stratigraphic columns and original survey metadata",
        metadata: "Age bounds in Ma, map scale category, survey identifier and original citation",
        url: "https://macrostrat.org/docs/data-services",
        age_table: false,
    },
    Database {
        id: "paleobiology-database",
        jurisdiction: "Global",
        name: "Paleobiology Database · fossil collections",
        publisher: "The Paleobiology Database",
        coverage: "Global fossil collections with uneven geographic and temporal coverage",
        records: "Occurrence pages grouped by collection at present-day coordinates",
        metadata: "Taxon, formation, age bounds, reference and original geographic precision fields",
        url: "https://paleobiodb.org/",
        age_table: false,
    },
    Database {
        id: "bgs-geology",
        jurisdiction: "GB",
        name: "United Kingdom · BGS Geology",
        publisher: "British Geological Survey",
        coverage: "Great Britain, with source-specific Northern Ireland products",
        records: "Bedrock and superficial maps, boreholes and logs, rock specimens and thin sections",
        metadata: "Survey scale, borehole reference, length in metres, positional precision, scan status and licence",
        url: "https://www.bgs.ac.uk/geological-data/national-geoscience-data-centre/",
        age_table: false,
    },
    Database {
        id: "swisstopo",
        jurisdiction: "CH",
        name: "Switzerland · swisstopo",
        publisher: "Swiss Federal Office of Topography",
        coverage: "Switzerland with product-specific boundary coverage",
        records: "National and regional geology, faults and original vector downloads",
        metadata: "Scale, age classes, codes, coordinate reference system, edition and terms",
        url: "https://www.swisstopo.admin.ch/en/geology",
        age_table: false,
    },
    Database {
        id: "sgb-geosgb",
        jurisdiction: "BR",
        name: "Brazil · GeoSGB",
        publisher: "Serviço Geológico do Brasil",
        coverage: "Brazil",
        records: "Geologic maps, geochronology, field outcrops, geochemistry and thematic downloads",
        metadata: "Project, survey map, sample position, rock or analytical attributes, and product documentation",
        url: "https://geosgb.sgb.gov.br/geosgb/index_en.html",
        age_table: true,
    },
    Database {
        id: "sgm-geoinfomex",
        jurisdiction: "MX",
        name: "Mexico · GeoInfoMex",
        publisher: "Servicio Geológico Mexicano",
        coverage: "Mexico",
        records: "National maps and geoscience datasets for lithology, structure, geochemistry and geochronology",
        metadata: "Scale, thematic layers, rock codes, source map and publisher access terms",
        url: "https://www.sgm.gob.mx/Gobmx/en/About_SGM/Geoinfomex.html",
        age_table: true,
    },
    Database {
        id: "bgr-geology",
        jurisdiction: "DE",
        name: "Germany · BGR geological maps",
        publisher: "Bundesanstalt für Geowissenschaften und Rohstoffe",
        coverage: "Germany",
        records: "GÜK250 surface geology with units, composition and genesis",
        metadata: "1:250,000 scale, lithostratigraphy, age, map edition and reuse terms",
        url: "https://services.bgr.de/geologie/guek250/",
        age_table: false,
    },
    Database {
        id: "igme-map-services",
        jurisdiction: "ES",
        name: "Spain · IGME MAGNA and map services",
        publisher: "Instituto Geológico y Minero de España · CSIC",
        coverage: "Spain, with product-specific coverage",
        records: "MAGNA 1:50,000 geology by map sheet and harmonized national services",
        metadata: "Map sheet, class or unit, source scale, service and download documentation",
        url: "https://mapas.igme.es/Servicios/default.aspx?lang=eng",
        age_table: false,
    },
    Database {
        id: "tno-dinoloket",
        jurisdiction: "NL",
        name: "Netherlands · DINOloket",
        publisher: "TNO · Geological Survey of the Netherlands",
        coverage: "Netherlands",
        records: "Subsurface register and survey boreholes, geological and hydrogeological models",
        metadata: "Borehole and registration identifiers, depth, lithology, location, model and coverage",
        url: "https://www.dinoloket.nl/en",
        age_table: false,
    },
    Database {
        id: "gns-qmap",
        jurisdiction: "NZ",
        name: "New Zealand · QMAP and web maps",
        publisher: "Earth Sciences New Zealand",
        coverage: "New Zealand and publisher-defined study areas",
        records: "Seamless 1:250,000 geology, source sheets, geological layers and related services",
        metadata: "Map edition, unit code, lithology, structures, geologic age, scale and terms",
        url: "https://maps.gns.cri.nz/",
        age_table: false,
    },
    Database {
        id: "egdi",
        jurisdiction: "Europe",
        name: "Europe · Geological Data Infrastructure",
        publisher: "EuroGeoSurveys and national surveys",
        coverage: "European regions, with layer-specific coverage",
        records: "Harmonized surface geology, mapped resources and subsurface records",
        metadata: "Contributing national provider, scale, INSPIRE schema, reference system and layer terms",
        url: "https://maps.europe-geology.eu/",
        age_table: false,
    },
    Database {
        id: "georoc",
        jurisdiction: "Global",
        name: "GEOROC · Global geochemistry",
        publisher: "DIGIS · University of Göttingen",
        coverage: "Global literature samples, with study-specific footprints",
        records: "Whole rocks, minerals, glasses and inclusions, with major and trace elements, isotopes and ages",
        metadata: "Material, geographic bounds, analysis method, concentration units and original references",
        url: "https://georoc.eu/georoc/new-queryBlank.asp",
        age_table: true,
    },
    Database {
        id: "earthchem",
        jurisdiction: "Global",
        name: "EarthChem Library",
        publisher: "Interdisciplinary Earth Data Alliance / EarthChem",
        coverage: "Global and planetary sample data by publication",
        records: "Download citation-linked geochemistry, geochronology and experimental datasets",
        metadata: "Data DOI, license, collection location, method, laboratory, variables and related papers",
        url: "https://ecl.earthchem.org/",
        age_table: true,
    },
    Database {
        id: "global-zircon",
        jurisdiction: "Global",
        name: "Global zircon U–Th–Pb database",
        publisher: "Yujing Wu, Xianjun Fang and Jianqing Ji · Peking University",
        coverage: "Global continental crust with uneven sampling",
        records: "Sample, grain or analytical spot records, linked to a reference table",
        metadata: "Published and normalized isotope ages, errors, coordinates, analytical method and source DOI when available",
        url: "https://doi.org/10.5281/zenodo.8303076",
        age_table: true,
    },
];

pub(crate) fn database_metadata() -> Value {
    Value::Array(
        DATABASES
            .iter()
            .map(|source| {
                let products = super::public_data::PRODUCTS
                    .iter().filter(|product| product.database == source.id)
                    .map(super::public_data::Product::metadata)
                    .collect::<Vec<_>>();
                let acquisition = if products.is_empty() {
                    "Choose and download records at the publisher."
                } else {
                    "Request selected levels in the app or use the publisher catalog."
                };
                let import = if source.age_table {
                    "Map selected dated records to the Palikoi age table or add a prepared atlas pack."
                } else {
                    "Prepare selected supported GIS or numerical data as an atlas pack."
                };
                Value::object([
                    ("id", source.id.into()),
                    ("name", source.name.into()),
                    ("publisher", source.publisher.into()),
                    ("jurisdiction", source.jurisdiction.into()),
                    ("coverage", source.coverage.into()),
                    ("record_levels", source.records.into()),
                    ("metadata", source.metadata.into()),
                    ("source_url", source.url.into()),
                    ("acquisition", acquisition.into()),
                    ("direct_products", Value::Array(products)),
                    ("pinned_files", if source.id == "georoc" { super::georoc::metadata() } else { Value::Array(vec![]) }),
                    ("palikoi_import", import.into()),
                ])
            })
            .collect(),
    )
}
