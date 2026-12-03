use super::ffi::{Point, Rect, decode};
use super::http::Session;
use super::scene::Projection;
use crate::data::Body;
use crate::geometry::{Camera, Vec3};
use crate::raster::Raster;
use std::collections::{HashMap, HashSet};
use std::f64::consts::TAU;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TILE_PIXELS: usize = 256;
const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_IN_FLIGHT: usize = 6;
const MAX_TILE_BYTES: usize = 512 * 1024;
const RETRY_AFTER: Duration = Duration::from_secs(30);
const MERCATOR_LATITUDE: f64 = 85.0511287798066;

pub(super) fn maximum_zoom(body: Body, camera: Camera) -> f64 {
    let location = [
        camera.latitude,
        camera.longitude,
        camera.latitude,
        camera.longitude,
    ];
    match preferred_provider(body, location, 20) {
        Provider::Swissimage => 60_000.0,
        Provider::NationalMap => 7_500.0,
        Provider::Sentinel => 2500.0,
        Provider::Macrostrat => 2500.0,
        Provider::Aster(_) => 2500.0,
        Provider::Planetary(source) => f64::from(source.zoom_limit),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Provider {
    Sentinel,
    Swissimage,
    NationalMap,
    Macrostrat,
    Aster(Aster),
    Planetary(&'static Mosaic),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Aster {
    Aluminium,
    Magnesium,
    Quartz,
}

impl Aster {
    pub(super) const PRODUCTS: [Self; 3] = [Self::Aluminium, Self::Magnesium, Self::Quartz];

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Aluminium => "AlOH group content",
            Self::Magnesium => "MgOH group composition",
            Self::Quartz => "TIR quartz index",
        }
    }

    fn layer(self) -> &'static str {
        match self {
            Self::Aluminium => "aster_aloh_group_content",
            Self::Magnesium => "aster_mgoh_group_composition",
            Self::Quartz => "aster_quartz_index",
        }
    }

    pub(super) fn legend(self) -> &'static str {
        match self {
            Self::Aluminium => {
                "https://ows.dea.ga.gov.au/legend/aster_aloh_group_content/ramp/legend.png"
            }
            Self::Magnesium => {
                "https://ows.dea.ga.gov.au/legend/aster_mgoh_group_composition/ramp/legend.png"
            }
            Self::Quartz => "https://ows.dea.ga.gov.au/legend/aster_quartz_index/ramp/legend.png",
        }
    }

    pub(super) fn band_sampling_m(self) -> u32 {
        match self {
            Self::Aluminium | Self::Magnesium => 30,
            Self::Quartz => 90,
        }
    }

    pub(super) fn covers(lat: f64, lon: f64) -> bool {
        (-43.8..=-10.28).contains(&lat) && (112.9..=153.65).contains(&lon)
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub(super) struct Mosaic {
    body: Body,
    name: &'static str,
    credit: &'static str,
    source: &'static str,
    layer: &'static str,
    extension: &'static str,
    wms_srs: Option<&'static str>,
    max_level: u8,
    zoom_limit: u16,
}

const MOON: Mosaic = Mosaic {
    body: Body::Moon,
    name: "LRO WAC · ~100 m global mosaic",
    credit: "NASA GSFC · Arizona State University · Moon Trek",
    source: "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=moon",
    layer: "LRO_WAC_Mosaic_Global_303ppd_v02",
    extension: "jpg",
    wms_srs: None,
    max_level: 8,
    zoom_limit: 120,
};
const APOLLO_15: Mosaic = Mosaic {
    name: "LRO NAC · Apollo 15 · 50 cm mosaic",
    layer: "A15_60x60km.0_2.eq",
    extension: "png",
    max_level: 15,
    zoom_limit: 10_000,
    ..MOON
};
const APOLLO_17: Mosaic = Mosaic {
    name: "LRO NAC · Apollo 17 · 50 cm mosaic",
    layer: "A17_60x60km.eq",
    ..APOLLO_15
};
const MARS: Mosaic = Mosaic {
    body: Body::Mars,
    name: "MRO CTX · ~5 m orbital mosaic",
    credit: "NASA JPL · Caltech Murray Lab beta01 · uncontrolled mosaic",
    source: "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=mars",
    layer: "CTX",
    extension: "png",
    wms_srs: None,
    max_level: 11,
    zoom_limit: 1_650,
};
const MARS_RELIEF: Mosaic = Mosaic {
    name: "MOLA · 463 m shaded relief",
    credit: "NASA GSFC · USGS Astrogeology · Mars Trek",
    layer: "Mars_MGS_MOLA_ClrShade_merge_global_463m",
    extension: "jpg",
    wms_srs: None,
    max_level: 7,
    zoom_limit: 60,
    ..MARS
};
const JEZERO: Mosaic = Mosaic {
    name: "MRO HiRISE · Jezero · 25 cm orthomosaic",
    credit: "NASA JPL · University of Arizona · USGS Astrogeology",
    source: "https://astrogeology.usgs.gov/search/map/mars-2020-jezero-crater-landing-site-products",
    layer: "JEZ_hirise_soc_006_orthoMosaic_25cm_Eqc_latTs0_lon0_first_dd",
    max_level: 17,
    zoom_limit: 32_000,
    ..MARS
};
const GALE: Mosaic = Mosaic {
    name: "MRO HiRISE · Gale · ~0.64 m detail tiles",
    credit: "NASA JPL · University of Arizona · Mars Trek",
    source: "https://trek.nasa.gov/tiles/Mars/EQ/curiosity_hirise_mosaic/1.0.0/WMTSCapabilities.xml",
    layer: "curiosity_hirise_mosaic",
    max_level: 16,
    zoom_limit: 16_000,
    ..MARS
};
const MERCURY: Mosaic = Mosaic {
    body: Body::Mercury,
    name: "MESSENGER MDIS · 166 m mosaic",
    credit: "NASA · Johns Hopkins APL · Mercury Trek",
    source: "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=mercury",
    layer: "Mercury_MESSENGER_MDIS_Basemap_BDR_Mosaic_Global_166m",
    extension: "jpg",
    wms_srs: None,
    max_level: 7,
    zoom_limit: 80,
};
const CERES: Mosaic = Mosaic {
    body: Body::Ceres,
    name: "Dawn FC · 60 px/° color-shaded relief",
    credit: "NASA JPL · DLR · Ceres Trek",
    source: "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=ceres",
    layer: "Ceres_Dawn_FC_HAMO_ClrShade_DLR_Global_60ppd_Oct2016",
    extension: "jpg",
    wms_srs: None,
    max_level: 5,
    zoom_limit: 35,
};
const VESTA: Mosaic = Mosaic {
    body: Body::Vesta,
    name: "Dawn FC · blended HAMO/LAMO mosaic",
    credit: "NASA JPL · DLR · Dawn imaging team",
    source: "https://trek.nasa.gov/tiles/apidoc/trekAPI.html?body=vesta",
    layer: "VestaHAMOLAMOBlend.eq",
    extension: "png",
    wms_srs: None,
    max_level: 7,
    zoom_limit: 75,
};
const VENUS: Mosaic = Mosaic {
    body: Body::Venus,
    name: "Magellan SAR · 75 m radar mosaic",
    credit: "NASA JPL · USGS Astrogeology · Lunaserv",
    source: "https://astrogeology.usgs.gov/search/map/venus_magellan_sar_fmap_left_look_global_mosaic_75m",
    layer: "venus_magellan_leftlook_mosaic_global_75m",
    extension: "png",
    wms_srs: Some("IAU2000:29900"),
    max_level: 10,
    zoom_limit: 450,
};
const VENUS_OVERVIEW: Mosaic = Mosaic {
    name: "Magellan SAR · 2 km overview",
    layer: "venus_magellan_c3_mdir_global_mosaic_2025m",
    max_level: 6,
    ..VENUS
};
const IO: Mosaic = Mosaic {
    body: Body::Io,
    name: "Io · Galileo and Voyager color mosaic",
    credit: "USGS Map-a-Planet · NASA JPL · Lunaserv",
    source: "https://lroc.im-ldi.com/news/531",
    layer: "io_color",
    extension: "png",
    wms_srs: Some("IAU2000:50100"),
    max_level: 6,
    zoom_limit: 45,
};

fn global_provider(body: Body) -> Provider {
    match body {
        Body::Earth => Provider::Sentinel,
        Body::Moon => Provider::Planetary(&MOON),
        Body::Mars => Provider::Planetary(&MARS),
        Body::Mercury => Provider::Planetary(&MERCURY),
        Body::Ceres => Provider::Planetary(&CERES),
        Body::Vesta => Provider::Planetary(&VESTA),
        Body::Venus => Provider::Planetary(&VENUS),
        Body::Io => Provider::Planetary(&IO),
    }
}

fn preferred_provider(body: Body, [s, w, n, e]: [f64; 4], level: u8) -> Provider {
    match body {
        Body::Earth if level >= 10 => regional_provider([s, w, n, e]),
        Body::Moon if level >= 9 && s >= 25.28 && n <= 26.94 && w >= 2.84 && e <= 4.38 => {
            Provider::Planetary(&APOLLO_15)
        }
        Body::Moon if level >= 9 && s >= 19.39 && n <= 20.98 && w >= 29.98 && e <= 31.54 => {
            Provider::Planetary(&APOLLO_17)
        }
        Body::Mars if level >= 12 && s >= 18.32 && n <= 18.65 && w >= 77.25 && e <= 77.56 => {
            Provider::Planetary(&JEZERO)
        }
        Body::Mars if level >= 12 && s >= -4.91 && n <= -4.26 && w >= 137.14 && e <= 137.71 => {
            Provider::Planetary(&GALE)
        }
        _ => global_provider(body),
    }
}

impl Provider {
    fn max_level(self) -> u8 {
        match self {
            Self::Sentinel => 14,
            Self::Swissimage => 20,
            Self::NationalMap => 16,
            Self::Macrostrat => 14,
            Self::Aster(product) => {
                if product == Aster::Quartz {
                    13
                } else {
                    14
                }
            }
            Self::Planetary(source) => source.max_level,
        }
    }

    fn body(self) -> Body {
        match self {
            Self::Planetary(source) => source.body,
            _ => Body::Earth,
        }
    }

    fn tile_pixels(self) -> usize {
        match self {
            Self::Macrostrat => 512,
            Self::Planetary(source) if source.layer == MARS.layer => 512,
            _ => TILE_PIXELS,
        }
    }

    fn matrix(self, level: u8) -> (i32, i32) {
        let rows = 1 << level;
        let columns = if self.body() == Body::Earth {
            rows
        } else {
            2 * rows
        };
        (columns, rows)
    }

    fn row_position(self, latitude: f64, sin_latitude: f64) -> f64 {
        if self.body() == Body::Earth {
            mercator_y(sin_latitude).clamp(0.0, 1.0)
        } else {
            (90.0 - latitude) / 180.0
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Sentinel => "Sentinel-2 cloudless · 10 m source",
            Self::Swissimage => "SWISSIMAGE · 10–25 cm source",
            Self::NationalMap => "The National Map · aerial imagery",
            Self::Macrostrat => "Macrostrat · geologic map tiles",
            Self::Aster(product) => product.name(),
            Self::Planetary(source) => source.name,
        }
    }

    pub(super) fn credit(self) -> &'static str {
        match self {
            Self::Sentinel => "EOX IT Services GmbH · modified Copernicus Sentinel data 2016–17",
            Self::Swissimage => "©swisstopo",
            Self::NationalMap => "USDA · USGS The National Map",
            Self::Macrostrat => "Macrostrat · CC BY 4.0",
            Self::Aster(_) => "National ASTER geoscience map · Geoscience Australia and CSIRO",
            Self::Planetary(source) => source.credit,
        }
    }

    pub(super) fn source(self) -> &'static str {
        match self {
            Self::Sentinel => "https://cloudless.eox.at/",
            Self::Swissimage => "https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10",
            Self::Macrostrat => "https://macrostrat.org/docs/data-services#map-tiles",
            Self::Aster(product) => product.legend(),
            Self::NationalMap => {
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer"
            }
            Self::Planetary(source) => source.source,
        }
    }

    fn display_override(self) -> Option<Self> {
        matches!(self, Self::Macrostrat | Self::Aster(_)).then_some(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Tile {
    provider: Provider,
    level: u8,
    column: u32,
    row: u32,
}

impl Tile {
    fn url(self) -> String {
        let Self {
            provider,
            level: z,
            column: x,
            row: y,
        } = self;
        match provider {
            Provider::Sentinel => format!(
                "https://tiles.maps.eox.at/wmts/1.0.0/s2cloudless-2017_3857/default/GoogleMapsCompatible/{z}/{y}/{x}.jpg"
            ),
            Provider::Swissimage => format!(
                "https://wmts.geo.admin.ch/1.0.0/ch.swisstopo.swissimage/default/current/3857/{z}/{x}/{y}.jpeg"
            ),
            Provider::NationalMap => format!(
                "https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer/tile/{z}/{y}/{x}"
            ),
            Provider::Macrostrat => format!("https://tiles.macrostrat.org/carto/{z}/{x}/{y}.png"),
            Provider::Aster(product) => {
                let layer = product.layer();
                let half_world = std::f64::consts::PI * 6_378_137.0;
                let edge = 2.0 * half_world / f64::from(1 << z);
                let west = -half_world + f64::from(x) * edge;
                let north = half_world - f64::from(y) * edge;
                let east = west + edge;
                let south = north - edge;
                format!(
                    "https://ows.dea.ga.gov.au/wms?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}&STYLES=ramp&CRS=EPSG:3857&BBOX={west},{south},{east},{north}&WIDTH=256&HEIGHT=256&FORMAT=image/png&TRANSPARENT=TRUE"
                )
            }
            Provider::Planetary(source) if source.layer == MARS.layer => format!(
                "https://astro.arcgis.com/arcgis/rest/services/OnMars/CTX/MapServer/tile/{z}/{y}/{x}"
            ),
            Provider::Planetary(Mosaic {
                layer,
                wms_srs: Some(srs),
                ..
            }) => {
                let degrees = 180.0 / f64::from(1 << z);
                let west = -180.0 + f64::from(x) * degrees;
                let north = 90.0 - f64::from(y) * degrees;
                let east = west + degrees;
                let south = north - degrees;
                let pixels = provider.tile_pixels();
                format!(
                    "https://wms.im-ldi.com/?SERVICE=WMS&VERSION=1.1.1&REQUEST=GetMap&LAYERS={layer}&STYLES=&SRS={srs}&BBOX={west},{south},{east},{north}&WIDTH={pixels}&HEIGHT={pixels}&FORMAT=image/png&TRANSPARENT=TRUE"
                )
            }
            Provider::Planetary(source) => {
                let body = source.body.name();
                let layer = source.layer;
                let extension = source.extension;
                format!(
                    "https://trek.nasa.gov/tiles/{body}/EQ/{layer}/1.0.0/default/default028mm/{z}/{y}/{x}.{extension}"
                )
            }
        }
    }
}

fn mercator_y(sin_latitude: f64) -> f64 {
    0.5 - sin_latitude.atanh() / TAU
}

fn world_x(longitude: f64) -> f64 {
    (longitude + 180.0) / 360.0
}

fn near_longitude(x: f64, reference: f64) -> f64 {
    reference + (x - reference + 0.5).rem_euclid(1.0) - 0.5
}

fn regional_provider([south, west, north, east]: [f64; 4]) -> Provider {
    if south >= 45.82 && north <= 47.82 && west >= 5.94 && east <= 10.50 {
        Provider::Swissimage
    } else if south >= 24.45 && north <= 49.4 && west >= -125.0 && east <= -66.9 {
        Provider::NationalMap
    } else {
        Provider::Sentinel
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cover {
    provider: Provider,
    level: u8,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl Cover {
    fn new(provider: Provider, level: u8, bounds: [f64; 4]) -> Self {
        let level = level.min(provider.max_level());
        let (columns, rows) = provider.matrix(level);
        let column = |x: f64| (x * f64::from(columns)).floor() as i32;
        let row = |y: f64| ((y * f64::from(rows)).floor() as i32).clamp(0, rows - 1);
        let [west, north, east, south] = bounds;
        Self {
            provider,
            level,
            left: column(west),
            right: column(east),
            top: row(north),
            bottom: row(south),
        }
    }

    fn fit(provider: Provider, level: u8, bounds: [f64; 4]) -> Self {
        let mut cover = Self::new(provider, level, bounds);
        let tile_bytes = provider.tile_pixels().pow(2) * 4;
        while cover.columns() * cover.rows() * tile_bytes > MAX_FRAME_BYTES && cover.level > 0 {
            cover = Self::new(provider, cover.level - 1, bounds);
        }
        cover
    }

    fn columns(self) -> usize {
        (self.right + 1 - self.left) as usize
    }
    fn rows(self) -> usize {
        (self.bottom + 1 - self.top) as usize
    }

    fn tiles(self) -> impl Iterator<Item = Tile> {
        let (columns, _) = self.provider.matrix(self.level);
        (self.top..=self.bottom).flat_map(move |y| {
            (self.left..=self.right).map(move |x| Tile {
                provider: self.provider,
                level: self.level,
                column: x.rem_euclid(columns) as u32,
                row: y as u32,
            })
        })
    }

    fn covers(self, other: Self) -> bool {
        if self.provider.body() != other.provider.body() {
            return false;
        }
        let (a, rows_a) = self.provider.matrix(self.level);
        let (b, rows_b) = other.provider.matrix(other.level);
        let (a, b) = (f64::from(a), f64::from(b));
        let center = (f64::from(self.left + self.right) + 1.0) / (2.0 * a);
        let x = near_longitude(f64::from(other.left) / b, center);
        x >= f64::from(self.left) / a
            && x + other.columns() as f64 / b <= f64::from(self.right + 1) / a
            && f64::from(other.top) / f64::from(rows_b) >= f64::from(self.top) / f64::from(rows_a)
            && f64::from(other.bottom + 1) / f64::from(rows_b)
                <= f64::from(self.bottom + 1) / f64::from(rows_a)
    }

    fn pixels_across_world(self) -> usize {
        self.provider.matrix(self.level).0 as usize * self.provider.tile_pixels()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Plan {
    preview: Cover,
    global: Cover,
    detail: Cover,
}

impl Plan {
    fn for_view(body: Body, camera: Camera, area: Rect, display: Option<Provider>) -> Option<Self> {
        let source = display
            .filter(|source| source.body() == body)
            .unwrap_or_else(|| global_provider(body));
        if camera.zoom < 4.0
            || (body == Body::Earth && camera.latitude.abs() > MERCATOR_LATITUDE)
            || area.w() < 1.0
            || area.h() < 1.0
        {
            return None;
        }
        let projection = Projection::new(camera, area);
        let center = world_x(camera.longitude);
        let mut bounds = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut footprint = [90.0_f64, 180.0_f64, -90.0_f64, -180.0_f64];
        for y in [area.y(), projection.center.y, area.bottom()] {
            for x in [area.x(), projection.center.x, area.right()] {
                let (dx, dy) = projection.locate(Point { x, y });
                let position = camera.unproject(dx, dy)?;
                let (lat, lon) = position.geo();
                let u = near_longitude(world_x(lon), center);
                let v = source.row_position(lat, position.1);
                bounds = [
                    bounds[0].min(u),
                    bounds[1].min(v),
                    bounds[2].max(u),
                    bounds[3].max(v),
                ];
                footprint = [
                    footprint[0].min(lat),
                    footprint[1].min(lon),
                    footprint[2].max(lat),
                    footprint[3].max(lon),
                ];
            }
        }
        if body != Body::Earth {
            for (pole, edge) in [(-90.0, 3), (90.0, 1)] {
                if let Some(point) = projection.project(Vec3::from_geo(pole, 0.0))
                    && area.contains(point)
                {
                    // All longitudes converge at a visible pole.
                    bounds[0] = center - 0.5;
                    bounds[2] = center + 0.5;
                    bounds[edge] = (90.0 - pole) / 180.0;
                }
            }
        }
        let mut px_per_world = TAU * projection.radius;
        if body == Body::Earth {
            px_per_world *= camera.latitude.to_radians().cos();
        }
        let level = |tile_pixels: usize, columns: i32| {
            (1.65 * px_per_world / (tile_pixels * columns as usize) as f64)
                .log2()
                .round()
                .clamp(2.0, 20.0) as u8
        };
        let columns = source.matrix(0).0;
        if matches!(source, Provider::Aster(_))
            && (footprint[2] < -43.8
                || footprint[0] > -10.28
                || footprint[3] < 112.9
                || footprint[1] > 153.65)
        {
            return None;
        }
        let provider = if source.display_override().is_some() {
            source
        } else {
            preferred_provider(body, footprint, level(TILE_PIXELS, columns))
        };
        let detail = Cover::fit(provider, level(provider.tile_pixels(), columns), bounds);
        let global = Cover::fit(source, level(source.tile_pixels(), columns), bounds);
        let preview_provider = match body {
            Body::Mars => Provider::Planetary(&MARS_RELIEF),
            Body::Venus => Provider::Planetary(&VENUS_OVERVIEW),
            _ => source,
        };
        let preview = Cover::fit(preview_provider, global.level.saturating_sub(2), bounds);
        Some(Self {
            preview,
            global,
            detail,
        })
    }
}

pub(super) struct ImageryFrame {
    cover: Cover,
    raster: Raster,
    tiles_ready: usize,
    underlay: Option<Box<ImageryFrame>>,
}

impl ImageryFrame {
    pub(super) fn provider(&self) -> Provider {
        self.cover.provider
    }

    pub(super) fn web_mercator_sampling_m(&self, latitude: f64) -> f64 {
        TAU * 6_378_137.0 * latitude.to_radians().cos() / self.cover.pixels_across_world() as f64
    }

    pub(super) fn partial(&self) -> bool {
        self.tiles_ready < self.cover.columns() * self.cover.rows()
    }

    pub(super) fn sample(
        &self,
        latitude: f64,
        sin_latitude: f64,
        longitude: f64,
    ) -> Option<[f64; 4]> {
        self.sample_cover(latitude, sin_latitude, longitude)
            .or_else(|| {
                self.underlay
                    .as_ref()?
                    .sample_cover(latitude, sin_latitude, longitude)
            })
    }

    fn sample_cover(&self, latitude: f64, sin_latitude: f64, longitude: f64) -> Option<[f64; 4]> {
        let cover = self.cover;
        let width = self.raster.width;
        let height = self.raster.height;
        let (columns, rows) = cover.provider.matrix(cover.level);
        let columns = f64::from(columns);
        let pixels = cover.provider.tile_pixels() as f64;
        let center = (f64::from(cover.left + cover.right) + 1.0) / (2.0 * columns);
        let u = near_longitude(world_x(longitude), center);
        let x = (u * columns - f64::from(cover.left)) * pixels;
        let v = cover.provider.row_position(latitude, sin_latitude);
        let y = (v * f64::from(rows) - f64::from(cover.top)) * pixels;
        if !(0.0..width as f64).contains(&x) || !(0.0..height as f64).contains(&y) {
            return None;
        }
        let x = (x - 0.5).clamp(0.0, (width - 1) as f64);
        let y = (y - 0.5).clamp(0.0, (height - 1) as f64);
        let x0 = x as usize;
        let y0 = y as usize;
        let x1 = (x0 + 1).min(width - 1);
        let y1 = (y0 + 1).min(height - 1);
        let pixel = |u, v, channel| f64::from(self.raster.rgba[(v * width + u) * 4 + channel]);
        if pixel(x0, y0, 3) < 250.0 {
            return None;
        }
        let dx = x.fract();
        let dy = y.fract();
        let result = std::array::from_fn(|channel| {
            let upper =
                (pixel(x1, y0, channel) - pixel(x0, y0, channel)) * dx + pixel(x0, y0, channel);
            let lower =
                (pixel(x1, y1, channel) - pixel(x0, y1, channel)) * dx + pixel(x0, y1, channel);
            (lower - upper) * dy + upper
        });
        (result[3] >= 250.0).then_some(result)
    }
}

type ResultTile = (Tile, Option<Raster>);

struct CachedTile {
    raster: Raster,
    used: Instant,
}

pub(super) struct OnlineImagery {
    pub(super) enabled: bool,
    pub(super) frame: Option<ImageryFrame>,
    cache: HashMap<Tile, CachedTile>,
    requests: HashSet<Tile>,
    failures: HashMap<Tile, Instant>,
    plan: Option<Plan>,
    session: Option<Session>,
    sender: mpsc::Sender<ResultTile>,
    results: mpsc::Receiver<ResultTile>,
}

impl OnlineImagery {
    pub(super) fn new() -> Self {
        let (sender, results) = mpsc::channel();
        Self {
            enabled: std::env::var_os("PALIKOI_ONLINE_IMAGERY")
                .or_else(|| std::env::var_os("MANTLUME_ONLINE_IMAGERY"))
                .is_none_or(|value| value != "0"),
            frame: None,
            cache: HashMap::new(),
            requests: HashSet::new(),
            failures: HashMap::new(),
            plan: None,
            session: None,
            sender,
            results,
        }
    }

    pub(super) fn update(
        &mut self,
        viewport: Option<(Body, Camera, Rect, Option<Provider>)>,
        moving: bool,
    ) {
        let plan = viewport
            .filter(|_| self.enabled)
            .and_then(|(body, camera, area, display)| Plan::for_view(body, camera, area, display));
        if self.plan != plan {
            self.plan = plan;
            if !self.frame.as_ref().is_some_and(|frame| {
                plan.is_some_and(|plan| {
                    let same_theme = frame.provider().display_override()
                        == plan.detail.provider.display_override();
                    same_theme && frame.cover.covers(plan.detail)
                })
            }) {
                self.frame = None;
            }
            self.select_frame();
        }
        if !moving {
            self.request_visible();
        }
    }

    pub(super) fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if self.enabled {
            self.failures.clear();
        } else {
            self.session = None;
            self.update(None, false);
        }
    }

    pub(super) fn loading(&self) -> bool {
        self.plan.is_some_and(|plan| {
            [plan.preview, plan.global, plan.detail]
                .into_iter()
                .any(|cover| cover.tiles().any(|tile| self.requests.contains(&tile)))
        })
    }

    pub(super) fn wants_detail(&self) -> bool {
        self.plan.is_some()
    }

    pub(super) fn detail_ready(&self) -> bool {
        self.plan
            .zip(self.frame.as_ref())
            .is_some_and(|(plan, frame)| {
                frame.cover.provider == plan.detail.provider
                    && frame.cover.level >= plan.detail.level
                    && frame.cover.covers(plan.detail)
                    && !frame.partial()
            })
    }

    pub(super) fn poll(&mut self, moving: bool) -> bool {
        let was_loading = self.loading();
        for (tile, result) in self.results.try_iter() {
            self.requests.remove(&tile);
            let now = Instant::now();
            if let Some(raster) = result {
                self.cache.insert(tile, CachedTile { raster, used: now });
            } else {
                self.failures.insert(tile, now);
            }
        }
        let refined = self.select_frame();
        if !moving {
            self.request_visible();
        }
        let mut cache_bytes = self
            .cache
            .values()
            .map(|tile| tile.raster.rgba.len())
            .sum::<usize>();
        while cache_bytes > MAX_CACHE_BYTES {
            let Some(oldest) = self
                .cache
                .iter()
                .min_by_key(|(_, entry)| entry.used)
                .map(|(tile, _)| *tile)
            else {
                break;
            };
            if let Some(tile) = self.cache.remove(&oldest) {
                cache_bytes -= tile.raster.rgba.len();
            }
        }
        refined || self.loading() != was_loading
    }

    fn select_frame(&mut self) -> bool {
        let Some(plan) = self.plan else {
            return false;
        };
        let Some(complete) = [plan.detail, plan.global, plan.preview]
            .into_iter()
            .find(|cover| cover.tiles().all(|tile| self.cache.contains_key(&tile)))
        else {
            return false;
        };
        // Radar tiles may arrive at different speeds from the WMS.
        let detail_count = plan
            .detail
            .tiles()
            .filter(|tile| self.cache.contains_key(tile))
            .count();
        let underlay = (plan.detail.provider == Provider::Planetary(&VENUS)
            && detail_count > 0
            && complete != plan.detail)
            .then_some(complete);
        let cover = if underlay.is_some() {
            plan.detail
        } else {
            complete
        };
        let ready = if cover == plan.detail {
            detail_count
        } else {
            cover.columns() * cover.rows()
        };
        if self.frame.as_ref().is_some_and(|current| {
            let key = |item: Cover| {
                (
                    item.provider == plan.detail.provider,
                    item.provider == plan.global.provider,
                    item.pixels_across_world(),
                )
            };
            current.cover.covers(plan.detail)
                && (key(current.cover) > key(cover)
                    || (key(current.cover) == key(cover) && current.tiles_ready >= ready))
        }) {
            return false;
        }
        let mut frame = self.assemble(cover);
        frame.underlay = underlay.map(|fallback| Box::new(self.assemble(fallback)));
        self.frame = Some(frame);
        true
    }

    fn assemble(&mut self, cover: Cover) -> ImageryFrame {
        let tile_pixels = cover.provider.tile_pixels();
        let width = cover.columns() * tile_pixels;
        let height = cover.rows() * tile_pixels;
        let mut raster = Raster::new(width, height, [0, 0, 0, 0]);
        let mut tiles_ready = 0;
        for (index, tile) in cover.tiles().enumerate() {
            let Some(image) = self.cache.get_mut(&tile) else {
                continue;
            };
            tiles_ready += 1;
            image.used = Instant::now();
            let x = index % cover.columns() * tile_pixels;
            let y = index / cover.columns() * tile_pixels;
            for (row, source) in image.raster.rgba.chunks_exact(tile_pixels * 4).enumerate() {
                let start = ((y + row) * width + x) * 4;
                raster.rgba[start..start + source.len()].copy_from_slice(source);
            }
        }
        ImageryFrame {
            cover,
            raster,
            underlay: None,
            tiles_ready,
        }
    }

    fn request_visible(&mut self) {
        let Some(plan) = self.plan else {
            return;
        };
        self.failures
            .retain(|_, failed| failed.elapsed() < RETRY_AFTER);
        let covers = [
            self.frame.is_none().then_some(plan.preview),
            Some(plan.detail),
            Some(plan.global),
        ];
        for cover in covers.into_iter().flatten() {
            if cover.provider != Provider::Planetary(&VENUS)
                && cover.tiles().any(|tile| self.failures.contains_key(&tile))
            {
                continue;
            }
            for tile in cover.tiles() {
                if self.requests.len() >= MAX_IN_FLIGHT {
                    return;
                }
                if !self.cache.contains_key(&tile)
                    && !self.requests.contains(&tile)
                    && !self.failures.contains_key(&tile)
                {
                    let session = self
                        .session
                        .get_or_insert_with(|| Session::new(MAX_IN_FLIGHT, 5.0, 18.0));
                    let sender = self.sender.clone();
                    let timeout = if tile.provider.body() == Body::Venus {
                        14.0
                    } else {
                        5.0
                    };
                    if session.fetch(&tile.url(), None, timeout, MAX_TILE_BYTES, move |result| {
                        let size = tile.provider.tile_pixels();
                        let raster = result
                            .ok()
                            .and_then(|bytes| decode(&bytes).ok())
                            .filter(|image| image.width == size && image.height == size);
                        let _ = sender.send((tile, raster));
                    }) {
                        self.requests.insert(tile);
                    } else {
                        self.failures.insert(tile, Instant::now());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_selects_provider_and_matches_published_lake_van_tile_address() {
        let area = Rect::new(0.0, 0.0, 800.0, 600.0);
        let plan_at = |latitude, longitude| {
            Plan::for_view(
                Body::Earth,
                Camera {
                    latitude,
                    longitude,
                    zoom: 500.0,
                },
                area,
                None,
            )
            .unwrap()
        };
        let van = plan_at(39.13016, 43.41296);
        assert_eq!(van.detail.provider, Provider::Sentinel);
        assert_eq!(
            plan_at(47.3769, 8.5417).detail.provider,
            Provider::Swissimage
        );
        assert_eq!(
            plan_at(40.7128, -74.0060).detail.provider,
            Provider::NationalMap
        );
        assert!(Plan::for_view(Body::Earth, Camera::default(), area, None).is_none());
        let x = world_x(43.41296);
        let y = mercator_y(39.13016_f64.to_radians().sin());
        let tile = Cover::new(Provider::Sentinel, 14, [x, y, x, y])
            .tiles()
            .next()
            .unwrap();
        assert!(
            tile.url()
                .ends_with("GoogleMapsCompatible/14/6253/10167.jpg")
        );
    }

    #[test]
    fn maps_the_grand_canyon_visual_tile_at_its_display_sampling() {
        let (lat, lon) = (36.061_f64, -112.116);
        let x = world_x(lon);
        let y = mercator_y(lat.to_radians().sin());
        let cover = Cover::new(Provider::Macrostrat, 14, [x, y, x, y]);
        assert_eq!(
            cover.tiles().next().unwrap().url(),
            "https://tiles.macrostrat.org/carto/14/3089/6430.png"
        );
        assert_eq!(cover.pixels_across_world(), 512 * (1 << 14));
    }

    #[test]
    fn publishes_a_complete_north_up_mosaic_across_the_antimeridian() {
        let cover = Cover {
            provider: Provider::Sentinel,
            level: 2,
            left: 3,
            right: 4,
            top: 1,
            bottom: 2,
        };
        let mut atlas = OnlineImagery::new();
        atlas.plan = Some(Plan {
            preview: cover,
            global: cover,
            detail: cover,
        });
        let mut tiles = cover.tiles();
        let cache = |tile: Tile| CachedTile {
            raster: Raster::new(
                TILE_PIXELS,
                TILE_PIXELS,
                [tile.column as u8, tile.row as u8, 7, 255],
            ),
            used: Instant::now(),
        };
        let first = tiles.next().unwrap();
        atlas.cache.insert(first, cache(first));
        assert!(!atlas.select_frame());
        for tile in tiles {
            atlas.cache.insert(tile, cache(tile));
        }
        assert!(atlas.select_frame());
        let frame = atlas.frame.unwrap();
        assert_eq!(
            frame.sample(30.0, 0.5, 170.0).unwrap(),
            [3.0, 1.0, 7.0, 255.0]
        );
        assert_eq!(
            frame.sample(-30.0, -0.5, -170.0).unwrap(),
            [0.0, 2.0, 7.0, 255.0]
        );
        assert_eq!(frame.sample(30.0, 0.5, 180.0).unwrap()[0], 1.5);
    }

    #[test]
    fn maps_planetary_tiles_at_published_control_coordinates() {
        let center_tile = |provider: Provider, level, latitude: f64, longitude| {
            let u = world_x(longitude);
            let v = provider.row_position(latitude, latitude.to_radians().sin());
            Cover::new(provider, level, [u, v, u, v])
                .tiles()
                .next()
                .unwrap()
        };
        let apollo = center_tile(Provider::Planetary(&APOLLO_15), 15, 26.132, 3.633);
        assert!(apollo.url().ends_with("15/11626/33429.png"));
        let hirise = center_tile(Provider::Planetary(&JEZERO), 17, 18.4447, 77.4508);
        assert!(hirise.url().ends_with("17/52104/187469.png"));
        let ctx = center_tile(Provider::Planetary(&MARS), 11, 18.4447, 77.4508);
        assert!(ctx.url().ends_with("/11/814/2929"));
        assert_eq!(ctx.provider.tile_pixels(), 512);
        let gale = center_tile(Provider::Planetary(&GALE), 16, -4.59044, 137.44535);
        assert!(gale.url().ends_with("/16/34439/115578.png"));
        let io = center_tile(Provider::Planetary(&IO), 6, -18.7, 104.72);
        assert!(
            io.url()
                .contains("SRS=IAU2000:50100&BBOX=104.0625,-19.6875,106.875,-16.875")
        );
    }

    #[test]
    fn planetary_zoom_respects_footprints_and_body_switches() {
        let area = Rect::new(0.0, 0.0, 750.0, 600.0);
        let view = |body, latitude, longitude, zoom| {
            Plan::for_view(
                body,
                Camera {
                    latitude,
                    longitude,
                    zoom,
                },
                area,
                None,
            )
            .unwrap()
        };
        let apollo = view(Body::Moon, 26.1322, 3.6339, 1600.0);
        assert_eq!(apollo.detail.provider, Provider::Planetary(&APOLLO_15));
        assert_eq!(
            view(Body::Moon, 0.0, 0.0, 1600.0).detail.provider,
            Provider::Planetary(&MOON)
        );
        let jezero = view(Body::Mars, 18.4447, 77.4508, 5100.0);
        assert_eq!(jezero.detail.provider, Provider::Planetary(&JEZERO));
        let gale = view(Body::Mars, -4.59044, 137.44535, 7000.0);
        assert_eq!(gale.detail.provider, Provider::Planetary(&GALE));
        let other = view(Body::Mars, 26.1322, 3.6339, 1600.0);
        assert_eq!(other.detail.provider, Provider::Planetary(&MARS));
        assert!(!apollo.detail.covers(other.detail));
        let pole = view(Body::Moon, 90.0, 0.0, 35.0).detail;
        assert_eq!(pole.top, 0);
        assert!(pole.columns() as i32 >= pole.provider.matrix(pole.level).0);
        assert!(pole.columns() * pole.rows() * 256 * 256 * 4 <= MAX_FRAME_BYTES);
    }

    #[test]
    fn delayed_radar_tile_keeps_geographic_preview_coverage() {
        let bounds = [world_x(-10.0), 0.56, world_x(10.0), 0.57];
        let detail = Cover::new(Provider::Planetary(&VENUS), 2, bounds);
        let preview = Cover::new(Provider::Planetary(&VENUS_OVERVIEW), 1, bounds);
        let mut atlas = OnlineImagery::new();
        atlas.plan = Some(Plan {
            detail,
            global: detail,
            preview,
        });
        let tile = |value| CachedTile {
            raster: Raster::new(TILE_PIXELS, TILE_PIXELS, [value, value, value, 255]),
            used: Instant::now(),
        };
        for address in preview.tiles() {
            atlas.cache.insert(address, tile(40));
        }
        assert!(atlas.select_frame());
        atlas
            .cache
            .insert(detail.tiles().next().unwrap(), tile(100));
        assert!(atlas.select_frame());
        let frame = atlas.frame.as_ref().unwrap();
        assert!(frame.partial());
        let lat = -12.0_f64;
        let sine = lat.to_radians().sin();
        assert_eq!(frame.sample(lat, sine, -10.0).unwrap()[0], 100.0);
        assert_eq!(frame.sample(lat, sine, 10.0).unwrap()[0], 40.0);
        assert!(!atlas.detail_ready());
        for address in detail.tiles() {
            atlas.cache.insert(address, tile(100));
        }
        assert!(atlas.select_frame());
        assert!(atlas.detail_ready());
    }
}
