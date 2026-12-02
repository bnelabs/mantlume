mod atlas_imagery;
mod diagram_view;
mod discipline_view;
mod ffi;
mod geological_time;
mod http;
mod metamorphic_view;
mod pack_view;
mod paper_view;
mod public_catalog;
mod scene;
mod study_accessibility;
mod study_assistant;
mod study_view;
mod subsurface_view;
mod terrain_view;
mod thin_section;
mod transect_view;
mod ui;

use crate::crystal::Crystal;
use crate::data::{self, Body, FIELD_NOTES, Site};
use crate::export::{self, Format};
use crate::geometry::{Camera, Vec3};
use crate::json::Value;
use crate::packs::catalog::{DATABASES, PRESETS, Preset};
use crate::packs::geochronology::DatedSample;
use crate::packs::{self, Dataset, Pack};
use crate::raster::Raster;
use crate::science::{self, Run, Scenario};
use ffi::{
    NIL, Obj, Point, Pool, Rect, Sel, Size, allocation, class, decode, register, release,
    rust_string, selector, send, string,
};
use scene::Projection;
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;

const PAPER: &str = "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Atlas,
    Simulation,
    Crystals,
    Guide,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme {
    Imagery,
    Relief,
    Bathymetry,
    Geology,
    Macrostrat,
    Aster(atlas_imagery::Aster),
    User,
    Blank,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Boundaries,
    Lithology,
    Earthquakes,
    Catalog,
    Notes,
    Grid,
    Structures,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlateBoundary {
    Subduction,
    Ridge,
    Other,
}

impl PlateBoundary {
    fn from_feature(feature_type: &str) -> Self {
        match feature_type {
            "gpml:SubductionZone" => Self::Subduction,
            "gpml:MidOceanRidge" => Self::Ridge,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Mode(Mode),
    Body(Body),
    Theme(Theme),
    Layer(Layer),
    Note(usize),
    Zoom(f64),
    Reset,
    Locate,
    Search,
    Plate,
    PlatePlay,
    PlateAge,
    PlateSource,
    PlateDataset,
    PlateRecords,
    PlateBoundary(PlateBoundary),
    Simulation,
    Crystal(bool),
    Sketch,
    Play,
    Scrub,
    Edit,
    Experiment,
    WholeRockExample,
    AmphiboliteBenchmark,
    MappedExperiment,
    Import,
    OfflineLayers,
    OnlineImagery,
    Aster,
    PackRecords(f64, f64),
    DisciplineRecords,
    ThinSections,
    DatedRecord,
    DatedSamples,
    Export,
    Step(f64),
    Source(&'static str),
    SiteSource,
    StudyWorkspace,
    Study(study_view::Action),
    Guide(usize),
}

struct Hit {
    rect: Rect,
    action: Action,
    label: Option<String>,
}

#[derive(Clone, Copy)]
enum Selection {
    Site(usize),
    Note(usize),
    Point(f64, f64),
    Date(DateSelection),
}

#[derive(Clone, Copy)]
struct DateSelection {
    site: crate::experiment::Coordinate,
    dataset: usize,
    layer: usize,
    sample: usize,
}

const DEFAULT_ORIENTATION: [f64; 2] = [0.89, -0.82];

struct MappedStudy {
    body: Body,
    site: crate::experiment::Coordinate,
    name: String,
    credit: String,
    request: Value,
    transect_step: usize,
}

struct State {
    mode: Mode,
    body: Body,
    camera: Camera,
    theme: Theme,
    layers: [bool; 7],
    imagery: Vec<(Body, Option<Raster>)>,
    land_relief: Option<Raster>,
    sea_relief: Option<Raster>,
    custom: Vec<(Body, Raster, String)>,
    atlas_cache: Option<(AtlasKey, Raster)>,
    online_imagery: atlas_imagery::OnlineImagery,
    datasets: Vec<Installed>,
    pack_revision: usize,
    boundaries: Vec<Vec<Vec3>>,
    lunar_structures: Vec<Vec<Vec3>>,
    tracks: Vec<data::Track>,
    earthquakes: Vec<data::Quake>,
    sites: Vec<Site>,
    imports: Vec<Site>,
    selection: Selection,
    study: study_view::Workspace,
    mapped_study: Option<MappedStudy>,
    run: Run,
    scenario_name: String,
    run_index: usize,
    playback: bool,
    plate_view: bool,
    plate_age: f64,
    plate_playback: bool,
    plate_boundaries: [bool; 3],
    plate_choice: Option<PathBuf>,
    plate_frame: Option<PlateFrame>,
    crystal: Crystal,
    ion: Crystal,
    show_ion: bool,
    sketch: bool,
    orientation: [f64; 2],
    crystal_zoom: f64,
    guide: usize,
    hits: Vec<Hit>,
    bounds: Rect,
    drag: Option<Drag>,
    status: String,
    qa_capture: Option<PathBuf>,
    qa_site: Option<usize>,
    qa_count: usize,
}

struct Installed {
    pack: Pack,
    active: Vec<bool>,
}

struct PlateFrame {
    manifest: PathBuf,
    age: u32,
    snapshot: Result<crate::packs::plate_topology::Snapshot, String>,
}

impl Installed {
    fn new(pack: Pack) -> Self {
        let active = pack
            .layers
            .iter()
            .map(|layer| layer.default_enabled)
            .collect();
        Self { pack, active }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct AtlasKey {
    camera: Camera,
    body: Body,
    theme: Theme,
    size: [f64; 2],
    geology: bool,
    reconstruction: bool,
    dragging: bool,
    pack_revision: usize,
}

#[derive(Clone, Copy)]
struct Drag {
    start: Point,
    last: Point,
    moved: bool,
}

impl State {
    fn new() -> Result<Self, String> {
        let crystal = Crystal::calcite();
        let ion = crystal.carbonate();
        let mut sites = data::sites();
        sites.sort_by(|a, b| {
            b.diameter_km
                .unwrap_or_default()
                .total_cmp(&a.diameter_km.unwrap_or_default())
        });
        let first = sites
            .iter()
            .position(|site| site.name == "Etna")
            .unwrap_or_default();
        if first < sites.len() {
            sites.swap(0, first);
        }
        let mut datasets = Vec::new();
        let mut status = String::new();
        match packs::configured_manifests() {
            Ok(manifests) => {
                for path in manifests {
                    match Pack::open(&path) {
                        Ok(pack) => datasets.push(Installed::new(pack)),
                        Err(e) => status = format!("Could not open an offline pack. {e}"),
                    }
                }
            }
            Err(e) => status = e,
        }
        Ok(Self {
            mode: Mode::Atlas,
            body: Body::Earth,
            camera: Camera::default(),
            theme: Theme::Imagery,
            layers: [true, false, false, true, true, false, false],
            imagery: vec![(Body::Earth, Some(decode(&Body::Earth.image()?)?))],
            land_relief: None,
            sea_relief: None,
            custom: Vec::new(),
            atlas_cache: None,
            online_imagery: atlas_imagery::OnlineImagery::new(),
            datasets,
            pack_revision: 0,
            boundaries: data::boundary_lines(),
            lunar_structures: data::lunar_structures(),
            tracks: data::tracks(),
            earthquakes: data::earthquakes(),
            sites,
            imports: Vec::new(),
            selection: Selection::Site(0),
            study: study_view::Workspace::new(),
            mapped_study: None,
            run: science::simulate(Scenario::default(), 121).map_err(|e| e.to_string())?,
            scenario_name: "Buffered reference water".into(),
            run_index: 0,
            playback: false,
            plate_view: false,
            plate_age: 0.,
            plate_playback: false,
            plate_boundaries: [true; 3],
            plate_choice: None,
            plate_frame: None,
            crystal,
            ion,
            show_ion: false,
            sketch: false,
            orientation: DEFAULT_ORIENTATION,
            crystal_zoom: 1.,
            guide: 0,
            hits: Vec::new(),
            bounds: Rect::default(),
            drag: None,
            status,
            qa_capture: std::env::var_os("PALIKOI_QA_CAPTURE")
                .or_else(|| std::env::var_os("MANTLUME_QA_CAPTURE"))
                .map(PathBuf::from),
            qa_site: std::env::var("PALIKOI_QA_SITE")
                .or_else(|_| std::env::var("MANTLUME_QA_SITE"))
                .ok()
                .and_then(|site| site.parse::<usize>().ok())
                .filter(|&site| site < IMAGERY_SITES.len()),
            qa_count: 0,
        })
    }

    fn layer(&self, layer: Layer) -> bool {
        self.layers[layer as usize]
    }

    fn all_sites(&self) -> impl Iterator<Item = &Site> {
        self.sites
            .iter()
            .chain(&self.imports)
            .filter(move |site| site.body == self.body)
    }

    fn center(&mut self, latitude: f64, longitude: f64) {
        self.camera.latitude = latitude.clamp(-90., 90.);
        self.camera.longitude = longitude;
    }

    fn choose_body(&mut self, body: Body) {
        if body == self.body {
            return;
        }
        self.body = body;
        self.theme = Theme::Imagery;
        self.plate_view = false;
        self.plate_playback = false;
        self.plate_frame = None;
        self.reset_view();
        self.selection = match body {
            Body::Earth => Selection::Site(0),
            _ => Selection::Point(self.camera.latitude, self.camera.longitude),
        };
        self.mode = Mode::Atlas;
    }

    fn reset_view(&mut self) {
        self.camera = match self.body {
            Body::Earth => Camera::default(),
            Body::Moon => Camera {
                latitude: 12.,
                longitude: 8.,
                zoom: 1.,
            },
            Body::Mars => Camera {
                latitude: 10.,
                longitude: -54.,
                zoom: 1.,
            },
            Body::Venus => Camera {
                latitude: 12.,
                longitude: 23.,
                zoom: 1.,
            },
            Body::Mercury => Camera {
                latitude: 11.,
                longitude: 150.,
                zoom: 1.,
            },
            Body::Ceres => Camera {
                latitude: 16.,
                longitude: -119.,
                zoom: 1.,
            },
            Body::Vesta => Camera {
                latitude: -17.,
                longitude: -68.,
                zoom: 1.,
            },
            Body::Io => Camera {
                latitude: -5.,
                longitude: 88.,
                zoom: 1.,
            },
        };
    }

    fn set_run(&mut self, input: Scenario, label: String) {
        match science::simulate(input, 121) {
            Ok(run) => {
                self.run = run;
                self.scenario_name = label;
                self.run_index = 0;
                self.playback = false;
                self.mode = Mode::Simulation;
                self.status.clear();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn plate_pack(&self) -> Option<&Pack> {
        self.datasets
            .iter()
            .map(|entry| &entry.pack)
            .filter(|pack| pack.plate_model.is_some())
            .max_by_key(|pack| self.plate_choice.as_ref() == Some(&pack.path))
    }

    fn plate_model(&self) -> Option<&crate::packs::plate_model::Model> {
        self.plate_pack()?.plate_model.as_ref()
    }

    fn plate_limits(&self) -> (f64, f64) {
        self.plate_model().map_or((0.0, 120.0), |model| {
            let range = model.age_range();
            (f64::from(*range.start()), f64::from(*range.end()))
        })
    }

    fn plate_display_age(&self) -> f64 {
        let (min, max) = self.plate_limits();
        let age = self.plate_age.clamp(min, max);
        if self.plate_model().is_some() {
            age.round()
        } else {
            age
        }
    }

    fn set_plate_view(&mut self, view: bool) {
        self.plate_playback = false;
        if view && !self.plate_view && self.plate_model().is_some() {
            self.camera.zoom = self.camera.zoom.min(3.0);
        }
        self.plate_view = view;
        if !view {
            self.plate_frame = None;
        }
    }

    fn update_plate_frame(&mut self) {
        let Some(pack) = self.plate_pack().filter(|_| self.plate_view) else {
            self.plate_frame = None;
            return;
        };
        let age = self.plate_display_age() as u32;
        if self
            .plate_frame
            .as_ref()
            .is_some_and(|frame| frame.age == age && frame.manifest == pack.path)
        {
            return;
        }
        let snapshot = pack
            .reconstruction_model()
            .and_then(|model| model.snapshot(age));
        self.plate_frame = Some(PlateFrame {
            manifest: pack.path.clone(),
            age,
            snapshot,
        });
    }

    fn atlas_projection(&self, bounds: Rect) -> Projection {
        let frame = if self.plate_view && self.plate_model().is_some() {
            Rect::new(
                bounds.x(),
                bounds.y(),
                bounds.w(),
                (bounds.h() - 112.0).max(1.0),
            )
        } else {
            bounds
        };
        Projection::new(self.camera, frame)
    }

    fn atlas_image(&mut self, bounds: Rect) -> Option<&Raster> {
        let dragging = self.drag.is_some_and(|drag| drag.moved);
        let reconstruction = self.plate_view && self.plate_model().is_some();
        let viewport = self.uses_online_imagery().then_some((
            self.body,
            self.camera,
            bounds,
            match self.theme {
                Theme::Macrostrat => Some(atlas_imagery::Provider::Macrostrat),
                Theme::Aster(product) => Some(atlas_imagery::Provider::Aster(product)),
                _ => None,
            },
        ));
        self.online_imagery.update(viewport, dragging);
        let key = AtlasKey {
            camera: self.camera,
            body: self.body,
            theme: self.theme,
            size: [bounds.w(), bounds.h()],
            geology: !reconstruction && self.layer(Layer::Lithology),
            reconstruction,
            dragging,
            pack_revision: self.pack_revision,
        };
        if self
            .atlas_cache
            .as_ref()
            .is_some_and(|(cached, _)| *cached == key)
        {
            return self.atlas_cache.as_ref().map(|(_, image)| image);
        }
        if !reconstruction && !self.imagery.iter().any(|(body, _)| *body == self.body) {
            match self.body.image().and_then(|bytes| decode(&bytes)) {
                Ok(image) => self.imagery.push((self.body, Some(image))),
                Err(e) => {
                    self.status = e;
                    self.imagery.push((self.body, None));
                }
            }
        }
        if self.theme == Theme::Relief && self.land_relief.is_none() {
            self.land_relief = decode(include_bytes!("../../assets/topography.jpg")).ok();
        }
        if self.theme == Theme::Bathymetry && self.sea_relief.is_none() {
            self.sea_relief = decode(include_bytes!("../../assets/bathymetry.jpg")).ok();
        }
        let base = if reconstruction {
            None
        } else {
            match self.theme {
                Theme::Imagery | Theme::Macrostrat | Theme::Aster(_)
                    if self.uses_local_site_map() =>
                {
                    None
                }
                Theme::Relief => self.land_relief.as_ref(),
                Theme::Bathymetry => self.sea_relief.as_ref(),
                Theme::User => self
                    .custom
                    .iter()
                    .find(|(body, _, _)| *body == self.body)
                    .map(|(_, image, _)| image),
                Theme::Blank => None,
                Theme::Imagery | Theme::Geology | Theme::Macrostrat | Theme::Aster(_) => self
                    .imagery
                    .iter()
                    .find(|(body, _)| *body == self.body)
                    .and_then(|(_, image)| image.as_ref()),
            }
        };
        let geology = if !reconstruction && self.theme == Theme::Geology {
            self.body.geology()
        } else {
            None
        };
        let mut elevation = self
            .active_layers()
            .filter(|_| !reconstruction)
            .filter_map(|layer| match &layer.dataset {
                Dataset::Grid(grid) => Some(grid),
                _ => None,
            })
            .collect::<Vec<_>>();
        elevation.sort_by_key(|grid| grid.regional());
        let image = scene::globe(
            bounds,
            self.atlas_projection(bounds),
            self.body,
            scene::GlobeLayers {
                base,
                imagery: self
                    .online_imagery
                    .frame
                    .as_ref()
                    .filter(|_| !reconstruction),
                geology,
                lithology: key.geology,
                ocean_color: self.theme == Theme::Imagery && !reconstruction,
                height: &elevation,
            },
            dragging,
        );
        self.atlas_cache = Some((key, image));
        self.atlas_cache.as_ref().map(|(_, image)| image)
    }

    fn surface_credit(&self) -> &'static str {
        if self
            .imagery
            .iter()
            .any(|(body, image)| *body == self.body && image.is_none())
        {
            "Reference sphere · local surface imagery unavailable"
        } else {
            self.body.credit()
        }
    }

    fn uses_online_imagery(&self) -> bool {
        self.mode == Mode::Atlas
            && matches!(
                self.theme,
                Theme::Imagery | Theme::Macrostrat | Theme::Aster(_)
            )
            && !self.plate_view
    }

    fn uses_local_site_map(&self) -> bool {
        self.uses_online_imagery()
            && !self.study.open
            && self.camera.zoom >= 12.0
            && (self.online_imagery.frame.is_none() || matches!(self.theme, Theme::Aster(_)))
    }

    fn zoom_atlas(&mut self, factor: f64) {
        if self.plate_view && self.plate_model().is_some() {
            self.camera.zoom = (self.camera.zoom * factor).clamp(0.72, 12.0);
        } else if self.uses_online_imagery() && self.online_imagery.enabled {
            let maximum = atlas_imagery::maximum_zoom(self.body, self.camera);
            self.camera.zoom = (self.camera.zoom * factor).clamp(0.72, maximum);
        } else {
            self.camera.zoom(factor);
        }
    }

    fn center_imagery_site(&mut self, latitude: f64, longitude: f64, minimum_zoom: f64) {
        self.center(latitude, longitude);
        if self.uses_online_imagery() {
            let maximum = if self.online_imagery.enabled {
                atlas_imagery::maximum_zoom(self.body, self.camera)
            } else {
                2500.0
            };
            self.camera.zoom = self.camera.zoom.clamp(minimum_zoom.min(maximum), maximum);
        }
    }

    fn active_layers(&self) -> impl Iterator<Item = &packs::Layer> {
        self.datasets
            .iter()
            .filter(|d| d.pack.body == self.body)
            .flat_map(|d| d.pack.layers.iter().zip(&d.active))
            .filter_map(|(layer, &active)| active.then_some(layer))
    }

    fn dated_samples(&self) -> impl Iterator<Item = (DateSelection, &packs::Layer, &DatedSample)> {
        self.datasets
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pack.body == self.body)
            .flat_map(|(dataset, item)| {
                item.pack
                    .layers
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| item.active[*index])
                    .flat_map(move |(index, layer)| {
                        layer
                            .dated_samples
                            .iter()
                            .enumerate()
                            .map(move |(sample, value)| {
                                (
                                    DateSelection {
                                        site: value.site,
                                        dataset,
                                        layer: index,
                                        sample,
                                    },
                                    layer,
                                    value,
                                )
                            })
                    })
            })
    }

    fn selected_date(&self) -> Option<(&packs::Layer, &DatedSample)> {
        match self.selection {
            Selection::Date(date) => {
                let layer = &self.datasets[date.dataset].pack.layers[date.layer];
                Some((layer, &layer.dated_samples[date.sample]))
            }
            Selection::Point(lat, lon) => self.dated_samples().find_map(|(_, layer, sample)| {
                ((sample.site.lat - lat).abs() < 1e-8 && (sample.site.lon - lon).abs() < 1e-8)
                    .then_some((layer, sample))
            }),
            _ => None,
        }
    }

    fn rebuild_pack_view(&mut self) {
        if let Selection::Date(date) = self.selection {
            self.selection = Selection::Point(date.site.lat, date.site.lon);
        }
        self.pack_revision = self.pack_revision.wrapping_add(1);
        self.atlas_cache = None;
    }

    fn remember_packs(&mut self) {
        if let Err(e) = packs::save_manifests(self.datasets.iter().map(|d| d.pack.path.clone())) {
            self.status = format!("Loaded for this session. {e}");
        }
    }

    fn selection_site(&self) -> Option<&Site> {
        let Selection::Site(index) = self.selection else {
            return None;
        };
        self.all_sites().nth(index)
    }

    fn selected_study(&self) -> Option<&MappedStudy> {
        let Selection::Point(lat, lon) = self.selection else {
            return None;
        };
        self.mapped_study.as_ref().filter(|study| {
            self.body == study.body && lat == study.site.lat && lon == study.site.lon
        })
    }

    fn layout(&self) -> ui::Layout {
        ui::Layout::for_state(self, self.bounds)
    }

    fn selected_coordinate(&self) -> crate::experiment::Coordinate {
        use crate::experiment::Coordinate;
        let (lat, lon) = match self.selection {
            Selection::Point(lat, lon) => (lat, lon),
            Selection::Date(date) => return date.site,
            Selection::Note(index) => (FIELD_NOTES[index].latitude, FIELD_NOTES[index].longitude),
            Selection::Site(_) => self
                .selection_site()
                .map_or((self.camera.latitude, self.camera.longitude), |site| {
                    (site.latitude, site.longitude)
                }),
        };
        Coordinate { lat, lon }
    }

    fn catalog_points(&self, region: Rect) -> Vec<(usize, &Site, Point)> {
        let map = Projection::new(self.camera, region);
        let show_catalog = self.layer(Layer::Catalog);
        let mut occupied = HashSet::new();
        let spacing = if self.body == Body::Earth { 4. } else { 13. };
        self.all_sites()
            .enumerate()
            .filter(|(_, site)| site.user || show_catalog)
            .filter_map(|(index, site)| {
                let position = map.project(site.point())?;
                let bin = ((position.x / spacing) as i32, (position.y / spacing) as i32);
                (region.contains(position) && (site.user || occupied.insert(bin)))
                    .then_some((index, site, position))
            })
            .collect()
    }

    fn select_at(&mut self, point: Point) {
        let region = self.layout().middle;
        let map = Projection::new(self.camera, region);
        let (x, y) = map.locate(point);
        let Some(hit) = self.camera.unproject(x, y) else {
            return;
        };
        if self.study.open {
            let (lat, lon) = hit.geo();
            let site = study_view::map_pick(
                self,
                point,
                crate::experiment::Coordinate { lat, lon },
                region,
            );
            self.selection = Selection::Point(site.lat, site.lon);
            return;
        }
        if !self.plate_view && self.camera.zoom >= 7.0 {
            let sample = self
                .dated_samples()
                .filter_map(|(selection, _, sample)| {
                    let site = sample.site;
                    let marker = map.project(Vec3::from_geo(site.lat, site.lon))?;
                    Some((selection, distance(marker, point)))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((selection, pixels)) = sample
                && pixels < 7.0
            {
                self.selection = Selection::Date(selection);
                return;
            }
        }
        if self.layer(Layer::Notes)
            && let Some(index) = FIELD_NOTES.iter().position(|note| {
                note.body == self.body
                    && map
                        .project(Vec3::from_geo(note.latitude, note.longitude))
                        .is_some_and(|p| distance(p, point) < 9.)
            })
        {
            self.selection = Selection::Note(index);
            return;
        }
        let selected = self
            .catalog_points(region)
            .into_iter()
            .map(|(index, _, marker)| (index, distance(marker, point)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, d)) = selected
            && d < 9.
        {
            self.selection = Selection::Site(index);
        } else {
            self.selection = Selection::Point(hit.geo().0, hit.geo().1);
        }
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(|slot| f(slot.as_mut().expect("Palikoi view was not initialized")))
}

fn redraw(view: Obj) {
    unsafe {
        send!(view, "setNeedsDisplay:" => (), true => bool);
    }
}
extern "C" fn yes(_: Obj, _: Sel) -> bool {
    true
}
extern "C" fn should_terminate(_: Obj, _: Sel, _: Obj) -> bool {
    true
}

extern "C" fn draw(view: Obj, _: Sel, _: Rect) {
    let bounds = unsafe { view_bounds(view) };
    with_state(|state| ui::draw(state, &ffi::Painter::current(), bounds));
    study_accessibility::synchronize(view);
}

#[cfg(target_arch = "aarch64")]
unsafe fn view_bounds(view: Obj) -> Rect {
    unsafe { send!(view, "bounds" => Rect) }
}

#[cfg(target_arch = "x86_64")]
unsafe fn view_bounds(view: Obj) -> Rect {
    unsafe extern "C" {
        fn objc_msgSend_stret(out: *mut Rect, object: Obj, selector: Sel);
    }
    let mut result = Rect::default();
    unsafe {
        objc_msgSend_stret(&mut result, view, selector("bounds\0"));
    }
    result
}

fn mouse_point(view: Obj, event: Obj) -> Point {
    unsafe {
        let location = send!(event, "locationInWindow" => Point);
        send!(view, "convertPoint:fromView:" => Point, location => Point, NIL => Obj)
    }
}

extern "C" fn mouse_down(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    with_state(|state| {
        state.drag = Some(Drag {
            start: point,
            last: point,
            moved: false,
        });
        if state
            .hits
            .iter()
            .any(|h| h.rect.contains(point) && matches!(h.action, Action::Scrub))
        {
            scrub(state, point);
        }
    });
    redraw(view);
}

fn scrub(state: &mut State, point: Point) {
    if let Some(hit) = state
        .hits
        .iter()
        .filter(|h| matches!(h.action, Action::Scrub))
        .find(|h| h.rect.contains(state.drag.map_or(point, |drag| drag.start)))
    {
        let t = ((point.x - hit.rect.x()) / hit.rect.w()).clamp(0., 1.);
        if state.mode == Mode::Atlas {
            let (first, last) = state.plate_limits();
            state.plate_age = first + t * (last - first);
            state.plate_age = state.plate_display_age();
            state.plate_playback = false;
        } else {
            state.run_index = (t * (state.run.points.len() - 1) as f64).round() as usize;
            state.playback = false;
        }
    }
}

extern "C" fn mouse_drag(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    with_state(|state| {
        let Some(mut drag) = state.drag else { return };
        drag.moved |= distance(drag.start, point) > 3.;
        let region = state.layout().middle;
        let slider = state
            .hits
            .iter()
            .any(|hit| hit.rect.contains(drag.start) && matches!(hit.action, Action::Scrub));
        if slider {
            scrub(state, point);
        } else if drag.moved
            && region.contains(drag.start)
            && !state.hits.iter().any(|hit| hit.rect.contains(drag.start))
        {
            let (dx, dy) = (point.x - drag.last.x, point.y - drag.last.y);
            match state.mode {
                Mode::Atlas if !state.study.open || !state.study.section => {
                    state
                        .camera
                        .rotate(dx, dy, state.atlas_projection(region).radius)
                }
                Mode::Crystals => {
                    state.orientation[0] += dx * 0.013;
                    state.orientation[1] = (state.orientation[1] + dy * 0.013).clamp(-1.55, 1.55);
                }
                _ => {}
            }
        }
        drag.last = point;
        state.drag = Some(drag);
    });
    redraw(view);
}

extern "C" fn mouse_up(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    let action = with_state(|state| {
        if state.drag.take().is_some_and(|drag| drag.moved) {
            return None;
        }
        if let Some(hit) = state.hits.iter().rev().find(|hit| hit.rect.contains(point)) {
            return Some(hit.action);
        }
        if state.mode == Mode::Atlas
            && !state.plate_view
            && (!state.study.open || !state.study.section)
            && state.layout().middle.contains(point)
        {
            state.select_at(point);
        }
        None
    });
    if let Some(action) = action {
        perform(view, action);
    }
    redraw(view);
}

extern "C" fn scroll(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    let delta = unsafe { send!(event, "scrollingDeltaY" => f64) };
    with_state(|state| {
        if state.layout().middle.contains(point) {
            let factor = (delta * 0.013).clamp(-0.20, 0.20).exp();
            match state.mode {
                Mode::Atlas if !state.study.open || !state.study.section => {
                    state.zoom_atlas(factor)
                }
                Mode::Crystals => {
                    state.crystal_zoom = (state.crystal_zoom * factor).clamp(0.45, 3.2)
                }
                _ => {}
            }
        }
    });
    redraw(view);
}

extern "C" fn keyboard(view: Obj, _: Sel, event: Obj) {
    let key = unsafe { rust_string(send!(event, "charactersIgnoringModifiers" => Obj)) };
    if study_accessibility::keyboard(view, event, &key) {
        return;
    }
    let action = match key.as_str() {
        "1" => Action::Mode(Mode::Atlas),
        "2" => Action::Mode(Mode::Simulation),
        "3" => Action::Mode(Mode::Crystals),
        "4" => Action::Mode(Mode::Guide),
        "s" | "S" => Action::StudyWorkspace,
        "+" | "=" => Action::Zoom(1.27),
        "-" => Action::Zoom(1. / 1.27),
        "0" => Action::Reset,
        " " if with_state(|s| s.mode == Mode::Atlas) => Action::PlatePlay,
        " " => Action::Play,
        "f" | "F" => Action::Search,
        "c" | "C" if with_state(|s| s.mode == Mode::Simulation) => Action::Experiment,
        "g" | "G" if with_state(|s| s.mode == Mode::Simulation) => Action::WholeRockExample,
        "c" | "C" if with_state(|s| s.mode == Mode::Atlas && s.selected_study().is_some()) => {
            Action::MappedExperiment
        }
        _ => return,
    };
    perform(view, action);
}

fn perform(view: Obj, action: Action) {
    match action {
        Action::StudyWorkspace => with_state(study_view::open),
        Action::Study(action) => study_view::perform(action),
        Action::Import => import(),
        Action::OfflineLayers => data_sources(),
        Action::PlateAge => choose_plate_age(),
        Action::PlateSource => choose_plate_model(),
        Action::PlateDataset => plate_dataset(),
        Action::PlateRecords => plate_records(),
        Action::PackRecords(lat, lon) => pack_records(lat, lon),
        Action::DisciplineRecords => discipline_view::open(),
        Action::ThinSections => thin_section::browse(),
        Action::Aster => browse_aster(),
        Action::DatedRecord => dated_record(),
        Action::DatedSamples => browse_dated_samples(),
        Action::Export => export(),
        Action::Locate => locate(),
        Action::Search => search(),
        Action::Edit => edit(),
        Action::Experiment => compare_experiment(),
        Action::WholeRockExample => match crate::json::parse(crate::metapelite::EXAMPLE) {
            Ok(request) => edit_experiment(request),
            Err(err) => experiment_notice("Open experiment", &err),
        },
        Action::AmphiboliteBenchmark => {
            let benchmark = crate::json::parse(crate::metabasite::HELD_OUT_EXAMPLE)
                .and_then(|request| crate::metabasite::run(&request, &[]));
            match benchmark {
                Ok(result) => present_experiment(&result),
                Err(error) => experiment_notice("Amphibolite capsule benchmark", &error),
            }
        }
        Action::MappedExperiment => {
            if let Some(request) =
                with_state(|state| state.selected_study().map(|study| study.request.clone()))
            {
                if request.get("format").and_then(Value::text)
                    == Some(crate::metapelite::coupled::FORMAT)
                {
                    let replay = with_state(|state| {
                        crate::experiment::run(
                            &request,
                            state.datasets.iter().map(|item| &item.pack),
                        )
                    });
                    match replay {
                        Ok(result) => present_experiment(&result),
                        Err(error) => experiment_notice("Review coupled transect", &error),
                    }
                } else {
                    edit_experiment(request);
                }
            }
        }
        Action::Source(url) => open_source(url),
        Action::SiteSource => {
            let url = with_state(|state| state.selection_site().map(|site| site.url.clone()));
            if let Some(url) = url.filter(|url| !url.is_empty()) {
                open_source(&url);
            }
        }
        action => with_state(|state| {
            state.status.clear();
            match action {
                Action::Mode(mode) => {
                    state.mode = mode;
                    state.study.open = false;
                    state.playback = false;
                    state.plate_playback = false;
                }
                Action::Body(body) => state.choose_body(body),
                Action::Theme(theme) => {
                    state.theme = if state.theme == theme {
                        Theme::Blank
                    } else {
                        theme
                    }
                }
                Action::Layer(layer) => state.layers[layer as usize] = !state.layer(layer),
                Action::OnlineImagery => {
                    state.online_imagery.toggle();
                    state.atlas_cache = None;
                }
                Action::Note(index) => {
                    let note = &FIELD_NOTES[index];
                    state.selection = Selection::Note(index);
                    state.center(note.latitude, note.longitude);
                    state.layers[Layer::Notes as usize] = true;
                }
                Action::Zoom(by) => match state.mode {
                    Mode::Atlas => state.zoom_atlas(by),
                    Mode::Crystals => {
                        state.crystal_zoom = (state.crystal_zoom * by).clamp(0.45, 3.2)
                    }
                    _ => {}
                },
                Action::Reset => {
                    state.reset_view();
                    state.orientation = DEFAULT_ORIENTATION;
                    state.crystal_zoom = 1.;
                }
                Action::Guide(page) => {
                    state.guide = page;
                    state.mode = Mode::Guide;
                }
                Action::Plate => {
                    state.set_plate_view(!state.plate_view);
                }
                Action::PlatePlay if state.body == Body::Earth => {
                    if !state.plate_view {
                        state.set_plate_view(true);
                    }
                    state.plate_playback = !state.plate_playback;
                    let (first, last) = state.plate_limits();
                    state.plate_age = state.plate_age.clamp(first, last);
                    if state.plate_playback && state.plate_age >= last {
                        state.plate_age = first;
                    }
                }
                Action::PlateBoundary(kind) => {
                    state.plate_boundaries[kind as usize] = !state.plate_boundaries[kind as usize];
                }
                Action::Simulation => {
                    if let Some(site) = state.selection_site()
                        && let Some(input) = site.scenario
                    {
                        let name = site.name.clone();
                        state.set_run(input, name);
                    } else {
                        state.set_run(Scenario::default(), "Buffered reference water".into());
                    }
                }
                Action::Crystal(ion) => state.show_ion = ion,
                Action::Sketch => state.sketch = !state.sketch,
                Action::Play if state.mode == Mode::Simulation => {
                    if state.run_index + 1 == state.run.points.len() {
                        state.run_index = 0;
                    }
                    state.playback = !state.playback;
                }
                Action::Step(step) => {
                    state.playback = false;
                    let last = (state.run.points.len() - 1) as f64;
                    state.run_index = (state.run_index as f64 + last * step)
                        .round()
                        .clamp(0., last) as usize;
                }
                _ => {}
            }
        }),
    }
    redraw(view);
}

fn open_source(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    unsafe {
        let workspace = send!(class(c"NSWorkspace"), "sharedWorkspace" => Obj);
        let url = send!(class(c"NSURL"), "URLWithString:" => Obj, string(url) => Obj);
        send!(workspace, "openURL:" => bool, url => Obj);
    }
}

fn text_input(title: &str, message: &str, initial: &str) -> Option<String> {
    let _pool = Pool::new();
    unsafe {
        let alert = alert(title, message);
        send!(alert, "addButtonWithTitle:" => Obj, string("Continue") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(0., 0., 405., 25.) => Rect);
        send!(field, "setStringValue:" => (), string(initial) => Obj);
        send!(alert, "setAccessoryView:" => (), field => Obj);
        let window = send!(alert, "window" => Obj);
        send!(window, "setInitialFirstResponder:" => (), field => Obj);
        let response = send!(alert, "runModal" => isize);
        let result = (response == 1000).then(|| rust_string(send!(field, "stringValue" => Obj)));
        release(field);
        release(alert);
        result
    }
}

fn choose_plate_age() {
    let (age, min, max, whole) = with_state(|state| {
        let (min, max) = state.plate_limits();
        (
            state.plate_display_age(),
            min,
            max,
            state.plate_model().is_some(),
        )
    });
    let instruction = if whole {
        "Enter a whole age"
    } else {
        "Enter an age"
    };
    let message = format!("{instruction} between {min} and {max} Ma.");
    let Some(value) = text_input("Reconstruction age", &message, &age.to_string()) else {
        return;
    };
    match value.trim().replace(',', ".").parse::<f64>() {
        Ok(age) if (min..=max).contains(&age) && (!whole || age.fract() == 0.0) => {
            with_state(|state| {
                state.plate_age = age;
                state.plate_playback = false;
                state.status.clear();
            });
        }
        _ => experiment_notice("Reconstruction age", &message),
    }
}

fn choose_plate_model() {
    let (manifests, labels) = with_state(|state| {
        let active = state.plate_pack();
        state
            .datasets
            .iter()
            .map(|entry| &entry.pack)
            .filter(|pack| pack.plate_model.is_some())
            .map(|pack| {
                let mark = if active.is_some_and(|current| current.path == pack.path) {
                    "✓ "
                } else {
                    ""
                };
                (
                    pack.path.clone(),
                    format!("{mark}{} · {}", pack.title, pack.version),
                )
            })
            .unzip::<_, _, Vec<_>, Vec<_>>()
    });
    let Some(index) = choose(
        "Plate models",
        "Select a model installed in the offline atlas.",
        &labels,
    ) else {
        return;
    };
    with_state(|state| {
        state.plate_choice = Some(manifests[index].clone());
        state.plate_age = state.plate_display_age();
        state.plate_playback = false;
        state.status.clear();
    });
}

fn plate_dataset() {
    let source = with_state(|state| {
        state
            .plate_model()
            .and_then(|model| model.metadata().get("source_url"))
            .and_then(Value::text)
            .map(str::to_owned)
    });
    if let Some(source) = source {
        open_source(&source);
    }
}

fn plate_records() {
    let result = with_state(|state| {
        let pack = state
            .plate_pack()
            .ok_or("Install an Earth plate reconstruction pack.")?;
        let age = state.plate_display_age() as u32;
        pack.reconstruction_model()?
            .topology_report(age, false, pack.content_pin())
    });
    match result {
        Ok(report) => show_source_records(
            "Plate frame provenance",
            "Model, source checksums, age and independently measured geometry totals",
            &report.encode_pretty(),
        ),
        Err(error) => experiment_notice("Plate frame provenance", &error),
    }
}

fn alert(title: &str, message: &str) -> Obj {
    unsafe {
        let alert = send!(allocation(class(c"NSAlert")), "init" => Obj);
        send!(alert, "setMessageText:" => (), string(title) => Obj);
        send!(alert, "setInformativeText:" => (), string(message) => Obj);
        alert
    }
}

fn locate() {
    let initial = with_state(|state| {
        format!(
            "{:.4}, {:.4}",
            state.camera.latitude, state.camera.longitude
        )
    });
    let Some(entry) = text_input(
        "Go to coordinates",
        "Enter latitude and east longitude. Use 26.13, 3.63 or 26,13; 3,63 for decimal commas.",
        &initial,
    ) else {
        return;
    };
    let point = if let Some((a, b)) = entry.split_once(';') {
        let decimal = if entry.contains(',') { ',' } else { '.' };
        crate::packs::age_table::number(a, decimal).zip(crate::packs::age_table::number(b, decimal))
    } else {
        entry.split_once(',').and_then(|(a, b)| {
            a.trim()
                .parse::<f64>()
                .ok()
                .zip(b.trim().parse::<f64>().ok())
        })
    };
    with_state(|state| {
        if let Some((lat, lon)) = point
            .filter(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))
        {
            if !state.plate_view || state.plate_model().is_none() {
                state.selection = Selection::Point(lat, lon);
            }
            state.study.section = false;
            state.center_imagery_site(lat, lon, 35.0);
            state.status.clear();
        } else {
            state.status = "Enter latitude within ±90° and longitude within ±180°.".into();
        }
    });
}

fn search() {
    let body = with_state(|state| state.body);
    let message = format!(
        "Search the {} catalogue and imported points by name. Use Go to coordinates for any location.",
        body.name()
    );
    let Some(query) = text_input("Find a place", &message, "") else {
        return;
    };
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return;
    }
    let items = with_state(|state| {
        state
            .all_sites()
            .enumerate()
            .filter(|(_, site)| site.name.to_lowercase().contains(&query))
            .map(|(i, site)| (i, site.name.clone(), site.latitude, site.longitude))
            .take(100)
            .collect::<Vec<_>>()
    });
    if items.is_empty() {
        with_state(|s| s.status = format!("No matches for “{query}” in the loaded catalogue."));
        return;
    }
    let selected = if items.len() == 1 {
        Some(0)
    } else {
        let labels = items
            .iter()
            .map(|(_, name, lat, lon)| format!("{name}  ·  {lat:.2}°, {lon:.2}°"))
            .collect::<Vec<_>>();
        choose("Matching places", "Select a catalogue entry.", &labels)
    };
    if let Some(i) = selected {
        let (index, _, lat, lon) = &items[i];
        with_state(|state| {
            state.selection = Selection::Site(*index);
            state.mode = Mode::Atlas;
            state.center_imagery_site(*lat, *lon, 35.0);
            state.status.clear();
        });
    }
}

fn popup(origin: Rect, labels: &[String]) -> Obj {
    unsafe {
        let picker = send!(allocation(class(c"NSPopUpButton")), "initWithFrame:pullsDown:" => Obj, origin => Rect, false => bool);
        for label in labels {
            send!(picker, "addItemWithTitle:" => (), string(label) => Obj);
        }
        picker
    }
}

fn choose(title: &str, message: &str, labels: &[String]) -> Option<usize> {
    let _pool = Pool::new();
    unsafe {
        let alert = alert(title, message);
        send!(alert, "addButtonWithTitle:" => Obj, string("Continue") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let picker = popup(Rect::new(0., 0., 405., 28.), labels);
        send!(alert, "setAccessoryView:" => (), picker => Obj);
        let response = send!(alert, "runModal" => isize);
        let result =
            (response == 1000).then(|| send!(picker, "indexOfSelectedItem" => isize) as usize);
        release(picker);
        release(alert);
        result
    }
}

fn panel_path(panel: Obj) -> Option<PathBuf> {
    unsafe {
        if send!(panel, "runModal" => isize) != 1 {
            return None;
        }
        let url = send!(panel, "URL" => Obj);
        let path = rust_string(send!(url, "path" => Obj));
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

fn import() {
    let _pool = Pool::new();
    let panel = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Import data") => Obj);
        send!(panel, "setMessage:" => (), string("Choose a saved project, extracted atlas pack, sample CSV, or north-up 2:1 image.") => Obj);
        send!(panel, "setCanChooseDirectories:" => (), true => bool);
        panel
    };
    let Some(path) = panel_path(panel) else {
        return;
    };
    let extension = path
        .extension()
        .and_then(|a| a.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let body = with_state(|s| s.body);
    if path.is_dir() || path.file_name().is_some_and(|name| name == "manifest.json") {
        match Pack::open(&path) {
            Ok(pack) => install_atlas_pack(pack, None),
            Err(error) => with_state(|state| state.status = error),
        }
    } else if extension == "json" {
        let result = crate::project::read(&path).and_then(|saved| {
            with_state(|state| {
                let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                if matches!(
                    saved.get("format").and_then(Value::text),
                    Some(crate::project::study::RECEIPT | crate::project::study::OBSERVATIONS)
                ) {
                    crate::project::study::replay(&saved, &installed)
                } else {
                    crate::project::reopen(&saved, &installed)
                }
            })
        });
        match result {
            Ok(document) => {
                if document.get("format").and_then(Value::text)
                    == Some(crate::project::study::OBSERVATIONS)
                {
                    if let Err(error) =
                        with_state(|state| study_view::restore_observations(state, &document))
                    {
                        experiment_notice("Open study observations", &error);
                    }
                    return;
                }
                if let Some(project) = document.get("original_project") {
                    let result = review_project(project, false);
                    match result {
                        Ok(()) => with_state(|state| study_view::restore(state, document)),
                        Err(error) => experiment_notice("Open study", &error),
                    }
                    return;
                }
                if let Err(error) = review_project(&document, false) {
                    experiment_notice("Open project", &error);
                }
            }
            Err(error) => experiment_notice("Open project", &error),
        }
    } else if extension == "csv" {
        let result = data::import_sites(&path);
        with_state(|state| match result {
            Ok(mut sites) => {
                for site in &mut sites {
                    site.body = body;
                }
                let start = state.all_sites().count();
                let length = sites.len();
                let lat = sites[0].latitude;
                let lon = sites[0].longitude;
                state.imports.extend(sites);
                state.selection = Selection::Site(start);
                state.center(lat, lon);
                state.mode = Mode::Atlas;
                state.status = format!(
                    "Imported {length} points · {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                );
            }
            Err(e) => state.status = e,
        });
    } else if matches!(extension.as_str(), "png" | "tif" | "tiff" | "jpg" | "jpeg") {
        let result = std::fs::metadata(&path)
            .map_err(|e| e.to_string())
            .and_then(|meta| {
                if meta.len() <= 40_000_000 {
                    Ok(())
                } else {
                    Err("Choose an image file up to 40 MB.".into())
                }
            })
            .and_then(|()| std::fs::read(&path).map_err(|e| e.to_string()))
            .and_then(|bytes| decode(&bytes))
            .and_then(|image| {
                if image.width == image.height * 2 {
                    Ok(image)
                } else {
                    Err("Use a 2:1 equirectangular image with −180° at its left edge.".into())
                }
            });
        with_state(|state| match result {
            Ok(image) => {
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                state.custom.retain(|(b, _, _)| *b != body);
                state.custom.push((body, image, name));
                state.theme = Theme::User;
                state.atlas_cache = None;
                state.mode = Mode::Atlas;
                state.status = "Image attached to current session.".into();
            }
            Err(e) => state.status = e,
        });
    } else {
        with_state(|s| {
            s.status =
                "Choose a project JSON, extracted pack, sample CSV, PNG, JPEG or TIFF.".into()
        });
    }
}

fn install_atlas_pack(pack: Pack, preset: Option<&Preset>) {
    with_state(|state| {
        let title = pack.title.clone();
        let body = pack.body;
        let model = pack.plate_model.as_ref().map(|_| pack.path.clone());
        if model.is_some() {
            state.plate_frame = None;
        }
        state
            .datasets
            .retain(|old| old.pack.id != pack.id || old.pack.body != body);
        state.datasets.push(Installed::new(pack));
        if let Some(preset) = preset {
            focus_source(state, preset);
        } else {
            state.choose_body(body);
            state.mode = Mode::Atlas;
            state.rebuild_pack_view();
            if let Some(model) = model {
                state.plate_choice = Some(model);
                state.set_plate_view(true);
            }
        }
        state.status = format!("Added {title}");
        state.remember_packs();
    });
}

fn focus_source(state: &mut State, preset: &Preset) {
    let (lat, lon, zoom) = preset.view;
    state.choose_body(preset.body);
    state.center(lat, lon);
    state.camera.zoom = zoom;
    state.selection = Selection::Point(lat, lon);
    state.mode = Mode::Atlas;
    let model = state
        .datasets
        .iter()
        .find(|entry| entry.pack.id == preset.id && entry.pack.plate_model.is_some())
        .map(|entry| entry.pack.path.clone());
    if let Some(model) = model {
        state.plate_choice = Some(model);
        state.set_plate_view(true);
    } else {
        state.set_plate_view(false);
    }
    state.rebuild_pack_view();
    state.status = format!("{} · {} · {}", preset.name, preset.scale, preset.publisher);
}

fn add_atlas_pack(preset: Option<&Preset>) {
    let _pool = Pool::new();
    let panel = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Add data source") => Obj);
        let message = preset.map_or_else(
            || "Choose an extracted Palikoi atlas pack folder or its manifest.json.".to_owned(),
            |source| {
                format!(
                    "Choose the extracted {} pack or its manifest.json.",
                    source.name
                )
            },
        );
        send!(panel, "setMessage:" => (), string(&message) => Obj);
        send!(panel, "setPrompt:" => (), string("Add source") => Obj);
        send!(panel, "setCanChooseDirectories:" => (), true => bool);
        let formats = send!(class(c"NSArray"), "arrayWithObject:" => Obj, string("json") => Obj);
        send!(panel, "setAllowedFileTypes:" => (), formats => Obj);
        panel
    };
    if let Some(path) = panel_path(panel) {
        let pack = match preset {
            Some(source) => source.open(&path),
            None => Pack::open(&path),
        };
        match pack {
            Ok(pack) => install_atlas_pack(pack, preset),
            Err(error) => experiment_notice("Add data source", &error),
        }
    }
}

fn browse_atlas_sources() {
    let installed = with_state(|state| {
        PRESETS
            .iter()
            .map(|source| {
                state
                    .datasets
                    .iter()
                    .any(|dataset| dataset.pack.id == source.id && dataset.pack.body == source.body)
            })
            .collect::<Vec<_>>()
    });
    let labels = PRESETS
        .iter()
        .zip(&installed)
        .map(|(source, &installed)| {
            let mark = if installed { "✓  " } else { "" };
            format!("{mark}{} · {}", source.name, source.scale)
        })
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Source catalog",
        "Choose a survey, terrain product, or mission pack to view its coverage and add it to the offline atlas.",
        &labels,
    ) else {
        return;
    };
    browse_atlas_preset(&PRESETS[index]);
}

fn browse_atlas_preset(source: &Preset) {
    let bundled = source.id == packs::subsurface::PACK_ID;
    let is_installed = with_state(|state| {
        state
            .datasets
            .iter()
            .any(|item| item.pack.id == source.id && item.pack.body == source.body)
    });
    let mut options = vec![
        if is_installed {
            "Show coverage on map"
        } else if bundled {
            "Add bundled observations…"
        } else {
            "Add extracted pack…"
        }
        .into(),
        "Open publisher page ↗".into(),
    ];
    if source.release_url.is_some() {
        options.push("Open pack download page ↗".into());
    } else if bundled && is_installed {
        options.push("Open subsurface section…".into());
    }
    let availability = match (is_installed, source.release_url) {
        (true, _) => "Installed in this atlas.",
        (false, None) if bundled => {
            "The six cited PANGAEA tables are bundled and can be added offline."
        }
        (false, Some(_)) => "Download the prepared pack, extract it, then add its local folder.",
        (false, None) => {
            "Choose a prepared Palikoi pack. The source recipe uses the publisher's archive."
        }
    };
    let message = format!(
        "{} · {}\n{}\n\n{}\n\n{availability}",
        source.body.name(),
        source.scale,
        source.publisher,
        source.coverage
    );
    match choose(source.name, &message, &options) {
        Some(0) if is_installed => with_state(|state| focus_source(state, source)),
        Some(0) if bundled => {
            if let Err(error) = install_iodp313() {
                experiment_notice("Add New Jersey boreholes", &error);
            }
        }
        Some(0) => add_atlas_pack(Some(source)),
        Some(1) => open_source(source.source_url),
        Some(2) => {
            if let Some(url) = source.release_url {
                open_source(url);
            } else if bundled && let Err(error) = subsurface_view::from_atlas() {
                experiment_notice("Subsurface section", &error);
            }
        }
        _ => {}
    }
}

fn install_iodp313() -> Result<bool, String> {
    let preset = PRESETS
        .iter()
        .find(|item| item.id == packs::subsurface::PACK_ID)
        .expect("bundled Expedition 313 preset");
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save New Jersey boreholes as an atlas pack") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(preset.id) => Obj);
        panel
    };
    let Some(destination) = panel_path(panel) else {
        return Ok(false);
    };
    install_atlas_pack(packs::subsurface::install(&destination)?, Some(preset));
    Ok(true)
}

fn data_sources() {
    let options = [
        "Browse atlas packs…",
        "Browse public databases…",
        "Explore planetary imagery…",
        "Search literature and cited measurements…",
        "Add local pack…",
        "Import a dated sample table…",
        "Manage layers…",
        "Terrain section…",
        "Subsurface section…",
    ]
    .map(String::from);
    match choose(
        "Data sources",
        "Choose a source or work with installed data.",
        &options,
    ) {
        Some(0) => browse_atlas_sources(),
        Some(1) => browse_public_databases(),
        Some(2) => browse_planetary_imagery(),
        Some(3) => browse_literature(),
        Some(4) => add_atlas_pack(None),
        Some(5) => import_age_table(),
        Some(6) => offline_layers(),
        Some(7) => {
            if let Err(error) = terrain_view::from_atlas() {
                experiment_notice("Terrain section", &error);
            }
        }
        Some(8) => {
            if let Err(error) = subsurface_view::from_atlas() {
                experiment_notice("Subsurface section", &error);
            }
        }
        _ => {}
    }
}

fn browse_aster() {
    use atlas_imagery::Aster;
    let products = Aster::PRODUCTS;
    let names = products.map(|product| product.name().into());
    let Some(index) = choose(
        "Australian ASTER mineral groups",
        "Select a National ASTER spectral indicator. Open the layer legend from the map for its color interpretation.",
        &names,
    ) else {
        return;
    };
    with_state(|state| {
        state.choose_body(Body::Earth);
        state.set_plate_view(false);
        state.theme = Theme::Aster(products[index]);
        if !Aster::covers(state.camera.latitude, state.camera.longitude) || state.camera.zoom < 4.0
        {
            state.center_imagery_site(-20.725, 139.52, 125.0);
            state.selection = Selection::Point(-20.725, 139.52);
        }
        state.rebuild_pack_view();
    });
}

fn browse_literature() {
    use crate::packs::literature::{array, field_text, keskin, keskin_report, search};
    let levels = [
        "Search screened papers by author, title or DOI…",
        "Türkiye · Erzurum–Kars · Keskin K–Ar measurements…",
        "Türkiye · North Lake Van · Dated specimen map pack…",
        "Global zircon literature · Dated specimen map pack…",
        "Browse and search ranked researchers…",
        "Mexico · Nevado de Toluca · Whole-rock assays and mixing…",
        "Browse and search cited datasets…",
    ]
    .map(String::from);
    match choose(
        "Literature and observations",
        "Choose a bibliography search or a cited data collection.",
        &levels,
    ) {
        Some(0) => {
            let Some(query) = text_input(
                "Find a paper",
                "Enter an indexed author, title or DOI. Leave blank for archive matches and linked data products.",
                "",
            ) else {
                return;
            };
            let results = search(&query);
            if results.is_empty() {
                experiment_notice(
                    "Find a paper",
                    "No papers matched the query in the frozen screen.",
                );
                return;
            }
            let names = results
                .iter()
                .map(|item| {
                    let paper = item.get("paper").expect("screened paper");
                    field_text(paper, "title").to_owned()
                })
                .collect::<Vec<_>>();
            let Some(index) = choose_literature_row("Screened papers", &names) else {
                return;
            };
            let item = &results[index];
            show_literature_paper(item);
        }
        Some(1) => {
            let study = match keskin() {
                Ok(study) => study,
                Err(error) => {
                    experiment_notice("Cited K–Ar observations", &error);
                    return;
                }
            };
            let rows = array(study, "records");
            let labels = rows
                .iter()
                .map(|row| {
                    let numbers = row.get("source_values").expect("reported measurement");
                    format!(
                        "{} · {} ± {} Ma (1σ) · {}",
                        field_text(row, "sample_id"),
                        field_text(numbers, "age_ma"),
                        field_text(numbers, "age_error_1sigma_ma"),
                        field_text(row, "reported_locality")
                    )
                })
                .collect::<Vec<_>>();
            if let Some(index) = choose(
                field_text(study, "title"),
                field_text(study, "coordinate_status"),
                &labels,
            ) {
                let id = field_text(&rows[index], "sample_id");
                match keskin_report(Some(id)) {
                    Ok(data) => show_source_records(
                        "Cited K–Ar observation and Earth timescale",
                        &labels[index],
                        &data.encode_pretty(),
                    ),
                    Err(error) => experiment_notice("Read K–Ar observation", &error),
                }
            }
        }
        Some(index @ (2 | 3)) => {
            let id = if index == 2 {
                "earth-turkiye-lake-van-ages"
            } else {
                "earth-literature-zircon-ages"
            };
            if let Some(preset) = PRESETS.iter().find(|preset| preset.id == id) {
                browse_atlas_preset(preset);
            }
        }
        Some(4) => browse_researchers(),
        Some(5) => browse_toluca_mixing(),
        Some(6) => {
            let Some(query) = text_input(
                "Cited dataset inventory",
                "Search title, DOI, creator, publisher or terms. Leave blank to browse all records.",
                "",
            ) else {
                return;
            };
            if let Value::Array(datasets) = packs::literature::datasets(Some(&query)) {
                browse_literature_datasets(datasets.iter());
            }
        }
        _ => {}
    }
}

fn browse_toluca_mixing() {
    use crate::packs::literature::{array, field_text};
    let report = match crate::toluca_mixing::report(None) {
        Ok(report) => report,
        Err(error) => {
            experiment_notice("Nevado de Toluca", &error);
            return;
        }
    };
    let records = array(&report, "records");
    let names: Vec<_> = records
        .iter()
        .map(|record| {
            format!(
                "{} · {}",
                field_text(record, "sample_id"),
                field_text(record, "sample_comment")
            )
        })
        .collect();
    let Some(first) = choose_literature_row("Nevado de Toluca whole-rock assays", &names) else {
        return;
    };
    let id = field_text(&records[first], "sample_id");
    let options = [
        "Inspect source assay…",
        "Mix with another measured assay…",
        "Open publisher dataset ↗",
    ]
    .map(String::from);
    match choose(
        &names[first],
        "Cai et al. (2016) · PANGAEA 857521 · CC BY 3.0",
        &options,
    ) {
        Some(0) => {
            if let Ok(record) = crate::toluca_mixing::report(Some(id)) {
                show_source_records("Published assay", &names[first], &record.encode_pretty());
            }
        }
        Some(1) => {
            let others = names
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != first)
                .collect::<Vec<_>>();
            let labels = others
                .iter()
                .map(|(_, name)| (*name).clone())
                .collect::<Vec<_>>();
            if let Some(second) = choose_literature_row("Select the second endmember", &labels) {
                let other = field_text(&records[others[second].0], "sample_id");
                match crate::toluca_mixing::run(&crate::toluca_mixing::preset(id, other)) {
                    Ok(model) => show_source_records(
                        "Whole-rock mixing",
                        &format!("{id} and {other} · 11 prescribed mass fractions"),
                        &model.encode_pretty(),
                    ),
                    Err(error) => experiment_notice("Whole-rock mixing", &error),
                }
            }
        }
        Some(2) => open_source("https://doi.org/10.1594/PANGAEA.857521"),
        _ => {}
    }
}

fn choose_literature_row(title: &str, names: &[String]) -> Option<usize> {
    const PER_PAGE: usize = 24;
    let mut start = 0;
    if names.is_empty() {
        experiment_notice(title, "No records match the query.");
        return None;
    }
    loop {
        let end = (start + PER_PAGE).min(names.len());
        let mut options = names[start..end].to_vec();
        let count = options.len();
        if end < names.len() {
            options.push("Next page…".into());
        }
        if start > 0 {
            options.push("Previous page…".into());
        }
        let message = format!("Records {}–{} of {}.", start + 1, end, names.len());
        let selected = choose(title, &message, &options)?;
        if selected < count {
            return Some(start + selected);
        }
        if selected == count && end < names.len() {
            start = end;
        } else {
            start = start.saturating_sub(PER_PAGE);
        }
    }
}

fn show_literature_paper(item: &Value) {
    use crate::packs::literature::{array, field_text};
    let Some(paper) = item.get("paper") else {
        return;
    };
    let title = field_text(paper, "title");
    let links = array(item, "dataset_links");
    let linked = item
        .get("related_data_product")
        .and_then(|entry| entry.get("resource_url"))
        .and_then(Value::text);
    let mut options = vec![
        "Inspect data and citations…".into(),
        "Open publication ↗".into(),
    ];
    if !links.is_empty() {
        options.push("Browse linked datasets…".into());
    }
    if linked.is_some() {
        options.push("Open verified provider source ↗".into());
    }
    match choose(title, field_text(item, "status"), &options) {
        Some(0) => show_source_records("Paper evidence", title, &item.encode_pretty()),
        Some(1) => open_source(field_text(paper, "doi")),
        Some(2) if !links.is_empty() => browse_literature_datasets(links.iter()),
        Some(_) => {
            if let Some(url) = linked {
                open_source(url);
            }
        }
        None => {}
    }
}

fn browse_literature_datasets<'a>(datasets: impl IntoIterator<Item = &'a Value>) {
    use crate::packs::literature::field_text;
    let datasets: Vec<_> = datasets.into_iter().collect();
    let names: Vec<_> = datasets
        .iter()
        .map(|record| field_text(record, "title").to_owned())
        .collect();
    let Some(index) = choose_literature_row("Publisher datasets", &names) else {
        return;
    };
    let record = datasets[index];
    let doi = field_text(record, "doi");
    let mut options = vec![
        "Inspect metadata and licence…".into(),
        "Open dataset DOI ↗".into(),
    ];
    if doi == "https://doi.org/10.1594/pangaea.857521" {
        options.push("Choose assays for mixing…".into());
    }
    let description = format!(
        "{}\n\n{}",
        field_text(record, "reuse_status"),
        field_text(record, "model_status")
    );
    match choose(&names[index], &description, &options) {
        Some(0) => show_source_records("Dataset metadata", &names[index], &record.encode_pretty()),
        Some(1) => open_source(doi),
        Some(2) => browse_toluca_mixing(),
        _ => {}
    }
}

fn browse_researchers() {
    use crate::packs::literature::{array, field_text, researcher_datasets, researchers, search};
    let Some(query) = text_input(
        "Researcher inventory",
        "Search name, ORCID, institution, subfield or rank:N. Leave blank to browse all ranks.",
        "",
    ) else {
        return;
    };
    let Value::Array(profiles) = researchers(Some(&query)) else {
        return;
    };
    let names: Vec<_> = profiles
        .iter()
        .map(|profile| {
            let rank = profile
                .get("rank")
                .and_then(Value::number)
                .unwrap_or_default();
            format!(
                "{rank:.0} · {} · {}",
                field_text(profile, "name"),
                field_text(profile, "leading_topic_subfield")
            )
        })
        .collect();
    let Some(index) = choose_literature_row("Ranked researchers", &names) else {
        return;
    };
    let profile = &profiles[index];
    let datasets = researcher_datasets(profile);
    let mut options = vec![
        "Inspect source profile and citations…".into(),
        "Browse screened articles…".into(),
        "Open OpenAlex profile ↗".into(),
    ];
    if !datasets.is_empty() {
        options.push(format!("Browse {} linked datasets…", datasets.len()));
    }
    match choose(
        &names[index],
        "Ranked by career citations within the dated OpenAlex screen.",
        &options,
    ) {
        Some(0) => show_source_records(
            "Researcher profile",
            &names[index],
            &profile.encode_pretty(),
        ),
        Some(1) => {
            let papers = array(profile, "papers");
            let titles: Vec<_> = papers
                .iter()
                .map(|paper| field_text(paper, "title").to_owned())
                .collect();
            if let Some(paper) = choose_literature_row("Screened articles", &titles)
                && let Some(found) = search(field_text(&papers[paper], "doi")).first()
            {
                show_literature_paper(found);
            }
        }
        Some(2) => open_source(field_text(profile, "openalex")),
        Some(3) => browse_literature_datasets(datasets),
        _ => {}
    }
}

fn browse_public_databases() {
    let names = DATABASES
        .iter()
        .map(|source| source.name.to_owned())
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Public databases",
        "Choose a publisher to collect supported records or browse its data catalog.",
        &names,
    ) else {
        return;
    };
    let source = &DATABASES[index];
    let message = format!(
        "{}\n{}\n\nRecords\n{}\n\nMetadata\n{}",
        source.publisher, source.coverage, source.records, source.metadata
    );
    let mut options = vec![
        "Open publisher’s catalog ↗".into(),
        "Add prepared atlas pack…".into(),
    ];
    if source.age_table {
        options.push("Import selected ages from a prepared table…".into());
    }
    let direct = crate::packs::public_data::PRODUCTS
        .iter()
        .any(|product| product.database == source.id);
    let first_direct = options.len();
    if direct {
        options.push("Collect records from the publisher…".into());
        options.push("Open a saved publisher response…".into());
    }
    let georoc = source.id == "georoc";
    let georoc_index = options.len();
    if georoc {
        options.push("Anatolia–Iran Belt · versioned files…".into());
    }
    match choose(source.name, &message, &options) {
        Some(0) => open_source(source.url),
        Some(1) => add_atlas_pack(None),
        Some(2) if source.age_table => import_age_table(),
        Some(index) if georoc && index == georoc_index => public_catalog::browse_georoc(),
        Some(index) if direct => public_catalog::browse(source.id, index == first_direct),
        _ => {}
    }
}

const IMAGERY_SITES: &[(&str, Body, f64, f64, f64)] = &[
    (
        "Moon · Apollo 15 · Hadley Rille",
        Body::Moon,
        26.1322,
        3.6339,
        1600.0,
    ),
    (
        "Moon · Apollo 17 · Taurus–Littrow",
        Body::Moon,
        20.1908,
        30.7717,
        1600.0,
    ),
    (
        "Mars · Jezero · Perseverance",
        Body::Mars,
        18.4447,
        77.4508,
        5100.0,
    ),
    (
        "Mars · Gale · Curiosity",
        Body::Mars,
        -4.59044,
        137.44535,
        7_000.0,
    ),
    ("Mercury · Caloris", Body::Mercury, 30.5, 162.7, 58.0),
    ("Venus · Maat Mons", Body::Venus, 0.5, -165.4, 380.0),
    ("Ceres · Occator", Body::Ceres, 19.82, -120.67, 27.0),
    ("Vesta · Rheasilvia", Body::Vesta, -72.0, 0.0, 37.0),
    ("Io · Pele", Body::Io, -18.7, 104.72, 32.0),
];

fn focus_imagery_site(state: &mut State, index: usize) {
    let (_, body, lat, lon, zoom) = IMAGERY_SITES[index];
    state.choose_body(body);
    state.theme = Theme::Imagery;
    state.plate_view = false;
    state.mode = Mode::Atlas;
    state.center(lat, lon);
    state.camera.zoom = zoom;
    state.selection = Selection::Point(lat, lon);
    state.status.clear();
}

fn browse_planetary_imagery() {
    let names = IMAGERY_SITES
        .iter()
        .map(|(name, ..)| (*name).into())
        .collect::<Vec<_>>();
    if let Some(index) = choose(
        "Planetary imagery",
        "Choose a site to zoom into the published mission imagery. Use the atlas switch to control online access.",
        &names,
    ) {
        with_state(|state| focus_imagery_site(state, index));
    }
}

fn import_age_table() {
    use crate::packs::age_table;
    let _pool = Pool::new();
    let source = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Choose a dated sample table") => Obj);
        panel_path(panel)
    };
    let Some(source) = source else { return };
    let options = age_table::FORMATS
        .iter()
        .map(|(_, name)| (*name).into())
        .collect::<Vec<_>>();
    let message = "Select the table’s field separator and decimal mark. The table needs sample ID, WGS84 coordinates, age, units, method, material and citation columns.";
    let Some(format) = choose("Table format", message, &options) else {
        return;
    };
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save dated samples as an atlas pack") => Obj);
        let title = source.file_stem().unwrap_or_default().to_string_lossy();
        send!(panel, "setNameFieldStringValue:" => (), string(&format!("{title} – atlas pack")) => Obj);
        panel
    };
    let Some(destination) = panel_path(panel) else {
        return;
    };
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let label = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let id = format!(
        "earth-ages-{}",
        label
            .to_ascii_lowercase()
            .chars()
            .take(64)
            .collect::<String>()
    );
    match age_table::import(&source, &destination, &id, age_table::FORMATS[format].0) {
        Ok(pack) => {
            let first = pack
                .layers
                .iter()
                .flat_map(|layer| &layer.dated_samples)
                .next()
                .map(|sample| sample.site);
            install_atlas_pack(pack, None);
            if let Some(point) = first {
                with_state(|state| {
                    state.center_imagery_site(point.lat, point.lon, 62.0);
                    state.selection = Selection::Point(point.lat, point.lon);
                });
            }
        }
        Err(error) => experiment_notice("Could not import dated samples", &error),
    }
}

fn offline_layers() {
    let (body, labels, mut actions) = with_state(|state| {
        let mut labels = Vec::new();
        let mut actions = Vec::new();
        for (p, installed) in state
            .datasets
            .iter()
            .enumerate()
            .filter(|(_, d)| d.pack.body == state.body)
        {
            for (i, layer) in installed.pack.layers.iter().enumerate() {
                let mark = if installed.active[i] { "✓" } else { "○" };
                labels.push(format!("{mark}  {}  ·  {}", layer.title, layer.scale));
                actions.push((p, Some(i)));
            }
            labels.push(format!("Detach {}", installed.pack.title));
            actions.push((p, None));
        }
        (state.body, labels, actions)
    });
    if labels.is_empty() {
        experiment_notice(
            "Installed layers",
            &format!("No atlas packs are installed for {}.", body.name()),
        );
        return;
    }
    let message = format!(
        "Layers for {}. Select a layer to toggle it. Atlas packs open from their original folders.",
        body.name()
    );
    let Some(index) = choose("Installed layers", &message, &labels) else {
        return;
    };
    let (pack, layer) = actions.swap_remove(index);
    with_state(|state| {
        if let Some(layer) = layer {
            let d = &mut state.datasets[pack];
            d.active[layer] = !d.active[layer];
            state.status = format!(
                "{} · {}",
                if d.active[layer] { "Showing" } else { "Hidden" },
                d.pack.layers[layer].title
            );
        } else {
            let removed = state.datasets.remove(pack);
            state.status = format!("Detached {}", removed.pack.title);
            if removed.pack.plate_model.is_some() && state.plate_model().is_none() {
                state.set_plate_view(false);
            }
            state.remember_packs();
        }
        state.rebuild_pack_view();
    });
}

fn pack_records(lat: f64, lon: f64) {
    let (report, summary) = with_state(|state| {
        let data = state
            .datasets
            .iter()
            .filter(|p| p.pack.body == state.body)
            .map(|p| {
                Value::object([
                    ("query", p.pack.inspect(lat, lon)),
                    (
                        "source_layers",
                        Value::Array(p.pack.layers.iter().map(packs::Layer::metadata).collect()),
                    ),
                ])
            })
            .collect();
        (
            crate::json::Value::Array(data).encode_pretty(),
            format!("{:.5}° latitude, {:.5}° east longitude", lat, lon),
        )
    });
    show_source_records("Offline source records", &summary, &report);
}

fn dated_record() {
    let report = with_state(|state| {
        let (layer, sample) = state.selected_date()?;
        let Dataset::Vector(vector) = &layer.dataset else {
            return None;
        };
        let feature = vector.features.iter().find(|f| f.id == sample.feature_id)?;
        Some((
            sample.sample_id.clone(),
            Value::object([
                ("layer", layer.metadata()),
                ("record", vector.properties(feature)),
            ])
            .encode_pretty(),
        ))
    });
    if let Some((sample, report)) = report {
        show_source_records("Dated specimen source record", &sample, &report);
    }
}

fn show_source_records(title: &str, summary: &str, report: &str) {
    let _pool = Pool::new();
    unsafe {
        let dialog = alert(title, summary);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Copy JSON") => Obj);
        let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        let text = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        send!(text, "setEditable:" => (), false => bool);
        send!(text, "setString:" => (), string(report) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        send!(dialog, "setAccessoryView:" => (), scroll => Obj);
        if send!(dialog, "runModal" => isize) == 1001 {
            let pasteboard = send!(class(c"NSPasteboard"), "generalPasteboard" => Obj);
            send!(pasteboard, "clearContents" => isize);
            send!(pasteboard, "setString:forType:" => bool, string(report) => Obj, string("public.utf8-plain-text") => Obj);
        }
        release(text);
        release(scroll);
        release(dialog);
    }
}

fn browse_dated_samples() {
    const PAGE_SIZE: usize = 100;
    let count = with_state(|state| state.dated_samples().count());
    let query = if count > PAGE_SIZE {
        let Some(query) = text_input(
            "Find dated specimens",
            "Filter by sample, analysis, method, material, or citation. Results are ordered by distance from the map center.",
            "",
        ) else {
            return;
        };
        query.trim().to_lowercase()
    } else {
        String::new()
    };
    let records = with_state(|state| {
        let mut samples = state
            .dated_samples()
            .map(|(selection, _, sample)| (selection, sample))
            .filter(|(_, sample)| {
                query.is_empty()
                    || [
                        sample.sample_id.as_str(),
                        sample.analysis_id.as_deref().unwrap_or(""),
                        sample.method.as_str(),
                        sample.material.as_str(),
                        sample.citation.as_deref().unwrap_or(""),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        if count > PAGE_SIZE {
            let center = Vec3::from_geo(state.camera.latitude, state.camera.longitude);
            let distance = |sample: &DatedSample| {
                -center.dot(Vec3::from_geo(sample.site.lat, sample.site.lon))
            };
            samples.sort_by_cached_key(|(_, sample)| (distance(sample) * 1e12).round() as i64);
        } else {
            samples.sort_by(|a, b| b.1.age_ma.total_cmp(&a.1.age_ma));
        }
        samples
            .into_iter()
            .map(|(selection, sample)| {
                let label = format!(
                    "{} · {} · {}",
                    sample.caption(),
                    sample.age_label(),
                    sample.method
                );
                (selection, label)
            })
            .collect::<Vec<_>>()
    });
    if records.is_empty() {
        experiment_notice(
            "Dated specimens",
            "No matching records in the active layers.",
        );
        return;
    }
    let mut page = 0;
    let pages = records.len().div_ceil(PAGE_SIZE);
    loop {
        let start = page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(records.len());
        let previous = page > 0;
        let next = page + 1 < pages;
        let mut choices = Vec::new();
        if previous {
            choices.push("‹ Previous page".into());
        }
        if next {
            choices.push("Next page ›".into());
        }
        let navigation = choices.len();
        choices.extend(records[start..end].iter().map(|(_, label)| label.clone()));
        let message = if pages > 1 {
            format!(
                "Showing results {}–{} of {}. Select a date to locate its specimen.",
                start + 1,
                end,
                records.len()
            )
        } else {
            "Choose an age to locate its specimen and compare it with the geological timescale."
                .into()
        };
        let Some(index) = choose("Dated specimens", &message, &choices) else {
            return;
        };
        if index < navigation {
            if previous && index == 0 {
                page -= 1;
            } else {
                page += 1;
            }
            continue;
        }
        let date = records[start + index - navigation].0;
        with_state(|state| {
            state.center_imagery_site(date.site.lat, date.site.lon, 62.0);
            state.camera.zoom = state.camera.zoom.max(62.0);
            state.selection = Selection::Date(date);
        });
        return;
    }
}

fn compare_experiment() {
    use crate::metapelite::coupled;
    use crate::{experiment, metabasite, metamorphic, petrology, sulfate, whole_rock};
    let _pool = Pool::new();
    let Some(choice) = choose(
        "Compare geochemical scenarios",
        "Choose an aqueous, igneous or metamorphic experiment. You can edit the inputs before running it.",
        &[
            "Buffered calcite".into(),
            "Sulfate mixing and mineral equilibrium".into(),
            "Apollo trace-element petrology".into(),
            "Glen Roy whole-rock reference grid".into(),
            "Metamorphic pressure–temperature path".into(),
            "Use current calcite water inputs".into(),
            "Whetstone Lake G2 · local bulk".into(),
            "Build a project from a mapped assay".into(),
            "Acebuches amphibolite equilibrium".into(),
            "Whetstone Lake burial and extraction".into(),
            "16LZWX2 garnet amphibolite · capsule benchmark".into(),
            "West Buchan · Kinnairdy–Maunderlea transect".into(),
            "Open an experiment JSON".into(),
        ],
    ) else {
        return;
    };
    let request = match choice {
        0 => crate::json::parse(experiment::EXAMPLE),
        1 => crate::json::parse(sulfate::EXAMPLE),
        2 => crate::json::parse(petrology::EXAMPLE),
        3 => crate::json::parse(whole_rock::EXAMPLE),
        4 => crate::json::parse(metamorphic::EXAMPLE),
        5 => crate::json::parse(experiment::EXAMPLE).map(|mut request| {
            let (inputs, source) = with_state(|state| {
                let input = state.run.input;
                let source = state
                    .selection_site()
                    .filter(|site| site.scenario == Some(input) && !site.source.is_empty())
                    .map_or_else(
                        || state.scenario_name.clone(),
                        |site| format!("{} · {}", site.name, site.source),
                    );
                (export::scenario_fields(input), source)
            });
            if let Value::Object(fields) = &mut request {
                fields.insert(
                    "water".into(),
                    Value::object([("inputs", inputs), ("source", source.into())]),
                );
            }
            request
        }),
        6 => crate::json::parse(include_str!("../../examples/whetstone-g2-made.json")),
        7 => {
            if let Err(error) = build_mapped_project() {
                experiment_notice("Mapped assay project", &error);
            }
            return;
        }
        8 => crate::json::parse(metabasite::EXAMPLE),
        9 | 11 => {
            let (input, title) = if choice == 9 {
                (
                    coupled::PROJECT_EXAMPLE,
                    "Whetstone Lake burial and extraction",
                )
            } else {
                (
                    include_str!("../../examples/buchan-kinnairdy-coupled-setup.json"),
                    "West Buchan transect",
                )
            };
            let project = crate::json::parse(input).and_then(|setup| {
                with_state(|state| {
                    let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                    crate::project::create(&setup, &installed)
                })
            });
            if let Err(error) = project.and_then(|document| review_project(&document, true)) {
                experiment_notice(title, &error);
            }
            return;
        }
        10 => crate::json::parse(metabasite::HELD_OUT_EXAMPLE),
        _ => {
            let panel = unsafe { send!(class(c"NSOpenPanel"), "openPanel" => Obj) };
            let Some(path) = panel_path(panel) else {
                return;
            };
            experiment::read_request(&path)
        }
    };
    let request = match request {
        Ok(request) => request,
        Err(err) => {
            experiment_notice("Open experiment", &err);
            return;
        }
    };
    edit_experiment(request);
}

fn build_mapped_project() -> Result<(), String> {
    use crate::experiment::{field, label};
    use crate::project;
    let Value::Array(assays) = with_state(|state| {
        project::assays(
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    }) else {
        unreachable!("assay listing is always an array");
    };
    let assays: Vec<_> = assays
        .iter()
        .filter_map(|item| {
            let assay = item.get("assay")?;
            let measurement = assay.get("measurements")?;
            (item.get("body")?.text()? == "Earth"
                && measurement.get("kind")?.text()? == "whole-rock-oxides")
                .then_some((item.get("selection")?, assay.get("sample_id")?.text()?))
        })
        .collect();
    if assays.is_empty() {
        return Err(
            "Import an Earth atlas pack with whole-rock assays and a bedrock survey pack.".into(),
        );
    }
    let names: Vec<_> = assays
        .iter()
        .map(|(selection, id)| {
            let pack = selection.get("pack").and_then(Value::text).unwrap_or("");
            format!("{id} · {pack}")
        })
        .collect();
    let Some(choice) = choose(
        "Select a measured assay",
        "The selected laboratory chemistry supplies the equilibrium model.",
        &names,
    ) else {
        return Ok(());
    };
    let (selection, sample_id) = assays[choice];
    let units = with_state(|state| {
        project::formations_for_assay(
            selection,
            Body::Earth,
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    })?;
    if units.is_empty() {
        return Err(format!(
            "Install a source geology pack with a polygon covering {sample_id}."
        ));
    }
    let names: Vec<_> = units.iter().map(|(name, _)| name.clone()).collect();
    let Some(unit) = choose(
        "Select the mapped unit",
        "These survey polygons contain the collection location.",
        &names,
    ) else {
        return Ok(());
    };
    let mut template = crate::json::parse(crate::metapelite::EXAMPLE)?;
    let Value::Object(values) = &mut template else {
        unreachable!("embedded metapelite request");
    };
    for key in ["site", "formation", "bulk"] {
        values.remove(key);
    }
    values.insert(
        "conditions".into(),
        Value::object([
            ("h2o_g_per_100g_dry", 4.0.into()),
            (
                "source",
                "Illustrative retained water and Fe³⁺/ΣFe from the selected speciated assay."
                    .into(),
            ),
        ]),
    );
    if let Some(Value::Object(path)) = values.get_mut("path") {
        path.insert(
            "source".into(),
            "Illustrative P–T path for testing the selected chemistry.".into(),
        );
    }
    let setup = Value::object([
        ("format", project::SETUP_FORMAT.into()),
        (
            "title",
            format!("Mapped assay {}", label(selection, "sample_id")?).into(),
        ),
        ("body", "Earth".into()),
        ("assay", selection.clone()),
        ("formation", units[unit].1.clone()),
        ("experiment", template),
    ]);
    let document = with_state(|state| {
        project::create(
            &setup,
            &state
                .datasets
                .iter()
                .map(|item| &item.pack)
                .collect::<Vec<_>>(),
        )
    })?;
    field(&document, "simulation")?;
    review_project(&document, true)
}

fn review_project(document: &Value, allow_save: bool) -> Result<(), String> {
    use crate::experiment::{field, label, locate};
    let setup = field(document, "setup")?;
    let body_name = label(setup, "body")?;
    let body = Body::ALL
        .into_iter()
        .find(|body| body.name().eq_ignore_ascii_case(body_name))
        .ok_or("Unsupported project body.")?;
    let title = label(setup, "title")?;
    let assay = field(document, "assay")?;
    let site = locate(field(assay, "location")?)?;
    let assay_record = field(field(field(assay, "record")?, "attributes")?, "assay")?;
    let id = label(assay_record, "sample_id")?;
    let method = label(assay_record, "analysis_method")?;
    let uncertainty = label(field(assay_record, "uncertainty")?, "status")?;
    let formation = field(document, "formation")?;
    let formation_name = label(formation, "name")?;
    let layer = field(field(formation, "source")?, "layer")?;
    let scale = label(layer, "scale")?;
    let source = label(layer, "title")?;
    let units = label(field(assay_record, "measurements")?, "units")?;
    let simulation = field(document, "simulation")?;
    let mut regional_zoom = 12.0;
    let terrain_note = if let Some(terrain) = document.get("terrain") {
        let layer = field(field(terrain, "source")?, "layer")?;
        if let Some(Value::Array(bounds)) = field(layer, "stats")?.get("bounds_east_degrees")
            && let [west, south, east, north] = bounds.as_slice()
            && let [Some(west), Some(south), Some(east), Some(north)] =
                [west, south, east, north].map(Value::number)
        {
            regional_zoom = (60.0 / (east - west).max(north - south)).clamp(12.0, 2300.0);
        }
        format!(
            "\n{:.2} m · {} · {}",
            crate::experiment::number(terrain, "elevation_m")?,
            label(terrain, "datum")?,
            label(layer, "scale")?
        )
    } else {
        String::new()
    };
    let message = format!(
        "{formation_name} · {scale}\n{id} · {method} · {units}\nAnalytical uncertainty {uncertainty}\n{:.5}°, {:.5}°{terrain_note}",
        site.lat, site.lon
    );
    with_state(|state| {
        state.choose_body(body);
        state.center(site.lat, site.lon);
        state.camera.zoom = if body == Body::Earth {
            state.camera.zoom.max(regional_zoom)
        } else {
            regional_zoom
        };
        state.selection = Selection::Point(site.lat, site.lon);
        state.mapped_study = Some(MappedStudy {
            body,
            site,
            name: formation_name.to_owned(),
            credit: format!("{source} · {scale} · {id}"),
            request: field(simulation, "request")
                .expect("verified experiment request")
                .clone(),
            transect_step: 0,
        });
        state.mode = Mode::Atlas;
        state.plate_view = false;
        state.plate_playback = false;
        state.status = format!("{title} · survey and assay verified");
    });
    if simulation.get("format").and_then(Value::text)
        == Some(crate::metapelite::coupled::RESULT_FORMAT)
    {
        with_state(|state| study_view::mount(state, document.clone()));
        return Ok(());
    }
    let choice = unsafe {
        let dialog = alert(title, &message);
        send!(dialog, "addButtonWithTitle:" => Obj, string("View simulation") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Research paper…") => Obj);
        if allow_save {
            send!(dialog, "addButtonWithTitle:" => Obj, string("Save offline project") => Obj);
        }
        send!(dialog, "addButtonWithTitle:" => Obj, string("Close") => Obj);
        let response = send!(dialog, "runModal" => isize);
        release(dialog);
        response
    };
    match choice {
        1000 => present_experiment(simulation),
        1001 => paper_view::open(document)?,
        1002 if allow_save => {
            let panel = unsafe { send!(class(c"NSSavePanel"), "savePanel" => Obj) };
            unsafe {
                send!(panel, "setNameFieldStringValue:" => (), string("project.json") => Obj);
            }
            if let Some(path) = panel_path(panel) {
                crate::experiment::save(&path, document)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn edit_experiment(mut request: Value) {
    use crate::{experiment, metapelite};
    let _pool = Pool::new();
    let result = loop {
        let live = request.get("format").and_then(Value::text) == Some(metapelite::FORMAT);
        let Some(next) = edit_request(request) else {
            return;
        };
        match with_state(|state| {
            experiment::run(&next, state.datasets.iter().map(|item| &item.pack))
        }) {
            Ok(result) => break result,
            Err(err) => {
                experiment_notice("Review experiment inputs", &err);
                if !live {
                    return;
                }
                request = next;
            }
        }
    };
    present_experiment(&result);
}

fn present_experiment(result: &Value) {
    use crate::metapelite::coupled;
    use crate::{experiment, metabasite, metamorphic, metapelite, whole_rock};
    let _pool = Pool::new();
    let format = result.get("format").and_then(Value::text);
    let save = if matches!(
        format,
        Some(
            metamorphic::RESULT_FORMAT
                | whole_rock::RESULT_FORMAT
                | metapelite::RESULT_FORMAT
                | metabasite::RESULT_FORMAT
                | coupled::RESULT_FORMAT
        )
    ) {
        let bulk_id = result
            .get("bulk")
            .and_then(|bulk| bulk.get("id"))
            .and_then(Value::text)
            .unwrap_or("Assay site");
        let formation = result
            .get("formation")
            .and_then(|value| value.get("name"))
            .and_then(Value::text)
            .unwrap_or(bulk_id);
        let material = result.get("material");
        let sample = material
            .and_then(|value| value.get("id").or_else(|| value.get("sample_id")))
            .and_then(Value::text)
            .unwrap_or("Sample");
        let mode = material
            .and_then(|value| value.get("volume_percent"))
            .and_then(Value::number)
            .unwrap_or_default();
        let mineral = material
            .and_then(|value| value.get("mineral"))
            .and_then(Value::text)
            .unwrap_or("Al₂SiO₅");
        let note = if format == Some(metapelite::RESULT_FORMAT) {
            let preparation = result.get("bulk_preparation");
            let condition = |key| {
                preparation
                    .and_then(|v| v.get(key))
                    .and_then(Value::number)
                    .unwrap_or_default()
            };
            let water = condition("h2o_g_per_100g_dry");
            let ferric = condition("input_fe3_fraction");
            let flagged = result
                .get("search_limit_frames")
                .and_then(Value::number)
                .unwrap_or_default();
            let caution = if flagged == 0.0 {
                String::new()
            } else {
                format!(" · {flagged:.0} frames reached the search limit")
            };
            format!(
                "{bulk_id} · {water:.2} g H₂O/100 g dry · {:.2}% ferric Fe\nClosed-system Gibbs equilibrium{caution}",
                ferric * 100.0
            )
        } else if format == Some(metabasite::RESULT_FORMAT) {
            let bulk = result.get("bulk");
            let material = bulk
                .and_then(|v| v.get("material"))
                .and_then(Value::text)
                .unwrap_or("Metabasite experimental bulk");
            let interpretation = bulk
                .and_then(|v| v.get("interpretation"))
                .and_then(Value::text)
                .unwrap_or("Calibrated fixed bulk. The waypoints represent separate capsules.");
            format!("{material}\n{interpretation}")
        } else if format == Some(coupled::RESULT_FORMAT) {
            format!("{bulk_id} · {formation}")
        } else if format == Some(whole_rock::RESULT_FORMAT) {
            format!(
                "{formation} · Durham University XRF mean\nModeled equilibrium using the pinned water and oxidation assumptions."
            )
        } else {
            format!(
                "{formation} · {sample} · {mode:.2} vol% {mineral}\nEquilibrium in a closed Al₂SiO₅ pool along the prescribed path."
            )
        };
        let mut transect_step = 0;
        let action = if format == Some(coupled::RESULT_FORMAT) {
            let request = result.get("request");
            let selected = with_state(|state| {
                state
                    .mapped_study
                    .as_ref()
                    .filter(|study| Some(&study.request) == request)
                    .map_or(0, |study| study.transect_step)
            });
            match transect_view::show(result, &note, selected) {
                Ok((action, step)) => {
                    transect_step = step;
                    with_state(|state| {
                        if let Some(study) = state
                            .mapped_study
                            .as_mut()
                            .filter(|study| Some(&study.request) == request)
                        {
                            study.transect_step = step;
                        }
                    });
                    action
                }
                Err(error) => {
                    experiment_notice("Review coupled transect", &error);
                    metamorphic_view::Action::Done
                }
            }
        } else {
            loop {
                match metamorphic_view::show(result, &note) {
                    metamorphic_view::Action::Diagram => {
                        if let Err(error) = diagram_view::show(result) {
                            experiment_notice("Open phase diagram", &error);
                        }
                    }
                    action => break action,
                }
            }
        };
        match action {
            metamorphic_view::Action::Save => true,
            metamorphic_view::Action::Site => {
                if let Some(request) = result.get("request")
                    && let Some(site) = request.get("site")
                    && let Ok(site) = experiment::locate(site)
                {
                    let layer = result.get("formation").and_then(|value| {
                        value
                            .get("record")
                            .filter(|record| record.get("scale").is_some())
                            .or_else(|| value.get("source")?.get("layer"))
                    });
                    let scale = layer
                        .and_then(|value| value.get("scale"))
                        .and_then(Value::text)
                        .unwrap_or("");
                    let source = layer
                        .and_then(|value| value.get("title").or_else(|| value.get("source")))
                        .and_then(Value::text)
                        .unwrap_or("Assay coordinates");
                    let credit = if scale.is_empty() {
                        source.to_owned()
                    } else {
                        format!("{source} · {scale}")
                    };
                    with_state(|state| {
                        state.choose_body(Body::Earth);
                        state.center(site.lat, site.lon);
                        state.camera.zoom = state.camera.zoom.max(4.0);
                        state.selection = Selection::Point(site.lat, site.lon);
                        if !state
                            .mapped_study
                            .as_ref()
                            .is_some_and(|study| &study.request == request)
                        {
                            state.mapped_study = Some(MappedStudy {
                                body: Body::Earth,
                                site,
                                name: formation.to_owned(),
                                credit,
                                request: request.clone(),
                                transect_step,
                            });
                        }
                        state.mode = Mode::Atlas;
                        state.plate_view = false;
                        state.plate_playback = false;
                        state.status = if format == Some(coupled::RESULT_FORMAT) {
                            format!(
                                "Measured assay {bulk_id} · modeled step {}",
                                transect_step + 1
                            )
                        } else {
                            "Mapped metamorphic scenario".into()
                        };
                    });
                }
                false
            }
            _ => false,
        }
    } else {
        let summary = experiment_summary(result);
        choose(
            "Scenario comparison",
            &format!(
                "{summary}\nThe JSON result includes full compositions, balance checks and source observations."
            ),
            &["Save results as JSON".into(), "Done".into()],
        ) == Some(0)
    };
    if save {
        let panel = unsafe {
            let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
            send!(panel, "setNameFieldStringValue:" => (), string("palikoi-experiment.json") => Obj);
            panel
        };
        if let Some(path) = panel_path(panel) {
            let saved = experiment::save(&path, result);
            with_state(|state| {
                state.status = match saved {
                    Ok(()) => "Saved the experiment report.".into(),
                    Err(err) => err,
                }
            });
        }
    }
}

fn experiment_summary(result: &crate::json::Value) -> String {
    use crate::json::Value;
    use std::fmt::Write as _;
    let mut summary = String::new();
    if result.get("format").and_then(Value::text) == Some(crate::mars_norm::RESULT_FORMAT)
        && let Some(Value::Array(frames)) = result.get("frames")
    {
        for frame in frames {
            let Some(iron) = frame.get("ferric_iron_fraction").and_then(Value::number) else {
                continue;
            };
            let Some(norm) = frame.get("norm_wt_percent") else {
                continue;
            };
            let weights = ["nepheline", "clinopyroxene", "olivine"]
                .iter()
                .filter_map(|mineral| {
                    Some(format!("{mineral} {:.2} wt%", norm.get(mineral)?.number()?))
                })
                .collect::<Vec<_>>();
            let _ = writeln!(
                summary,
                "{:.0}% ferric Fe · {}",
                iron * 100.0,
                weights.join(" · ")
            );
        }
        return summary;
    }
    let Some(Value::Array(cases)) = result.get("cases") else {
        return summary;
    };
    for case in cases {
        let name = case.get("name").and_then(Value::text).unwrap_or("Case");
        if let Some(values) = case.get("summary") {
            let temperature = case
                .get("temperature_c")
                .and_then(Value::number)
                .unwrap_or_default();
            let process = values
                .get("net_process")
                .and_then(Value::text)
                .unwrap_or("");
            let change = values
                .get("net_dissolution_molkg")
                .and_then(Value::number)
                .unwrap_or_default();
            let _ = writeln!(
                summary,
                "{name}  |  {temperature:.2} °C  |  {process}  |  {:+.4} mmol/kg net calcite dissolution",
                change * 1000.
            );
        } else if let Some(Value::Array(phases)) = case.get("phases") {
            let changes: Vec<_> = phases
                .iter()
                .filter_map(|phase| {
                    let mineral = phase.get("name")?.text()?;
                    let amount = phase.get("net_precipitation_molkg")?.number()?;
                    (amount.abs() > 1e-12).then(|| {
                        let reaction = if amount > 0.0 {
                            "precipitates"
                        } else {
                            "dissolves"
                        };
                        format!("{mineral} {reaction} {:.4} mmol/kg", amount.abs() * 1000.0)
                    })
                })
                .collect();
            let description = if changes.is_empty() {
                "No resolved mineral change".into()
            } else {
                changes.join(", ")
            };
            let _ = writeln!(summary, "{name}  |  {description}");
        } else if let Some(Value::Array(elements)) = case.get("elements") {
            let concentrations: Vec<_> = elements
                .iter()
                .take(4)
                .filter_map(|element| {
                    Some(format!(
                        "{} {:.3} ppm",
                        element.get("element")?.text()?,
                        element.get("melt_ppm")?.number()?
                    ))
                })
                .collect();
            let _ = writeln!(summary, "{name}  |  Melt {}", concentrations.join(", "));
        }
    }
    summary
}

fn experiment_notice(title: &str, message: &str) {
    unsafe {
        let dialog = alert(title, message);
        send!(dialog, "runModal" => isize);
        release(dialog);
    }
}

const METAPELITE_SETTINGS: [(&str, &str); 2] = [
    ("h2o_g_per_100g_dry", "H₂O (g per 100 g dry oxides)"),
    ("fe3_fraction", "Ferric Fe fraction (0–1)"),
];

struct ExperimentEdit {
    text: String,
    import_csv: bool,
    settings: Option<[String; 2]>,
}

fn edit_request(mut request: Value) -> Option<Value> {
    let live = request.get("format").and_then(Value::text) == Some(crate::metapelite::FORMAT);
    if !live {
        let edit = experiment_editor(&request.encode_pretty(), None)?;
        return match crate::json::parse(&edit.text) {
            Ok(value) => Some(value),
            Err(err) => {
                experiment_notice("Review experiment inputs", &err);
                None
            }
        };
    }

    let conditions = match &mut request {
        Value::Object(fields) => fields.remove("conditions"),
        _ => None,
    };
    let mut settings = match conditions {
        Some(Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    let mut text = request.encode_pretty();
    let mut controls =
        METAPELITE_SETTINGS.map(|(key, _)| settings.get(key).map_or(String::new(), Value::encode));
    loop {
        let edit = experiment_editor(&text, Some(&controls))?;
        text = edit.text;
        controls = edit
            .settings
            .expect("whole-rock editor returns its controls");
        let candidate: Result<Value, String> = (|| {
            let Value::Object(mut fields) = crate::json::parse(&text)? else {
                return Err("Enter a whole-rock experiment JSON object.".into());
            };
            if fields.contains_key("conditions") {
                return Err("Set water and oxidation in the two fields above the JSON.".into());
            }
            let mut updated = settings.clone();
            for (i, (key, label)) in METAPELITE_SETTINGS.iter().enumerate() {
                let value = controls[i].trim();
                if i == 1 && value.is_empty() {
                    updated.remove(*key);
                } else {
                    let number = value
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| format!("{label} needs a number."))?;
                    updated.insert((*key).to_owned(), number.into());
                }
            }
            if updated != settings || !updated.contains_key("source") {
                updated.insert(
                    "source".to_owned(),
                    "User-entered whole-rock experiment settings".into(),
                );
            }
            fields.insert("conditions".to_owned(), Value::Object(updated));
            Ok(Value::Object(fields))
        })();
        let mut candidate = match candidate {
            Ok(value) => value,
            Err(error) => {
                experiment_notice("Review whole-rock inputs", &error);
                continue;
            }
        };
        if !edit.import_csv {
            return Some(candidate);
        }
        let panel = unsafe { send!(class(c"NSOpenPanel"), "openPanel" => Obj) };
        let Some(path) = panel_path(panel) else {
            continue;
        };
        if let Err(error) = crate::metapelite::import_assay(&mut candidate, &path) {
            experiment_notice("Import whole-rock assay", &error);
        } else if let Value::Object(fields) = &mut candidate
            && let Some(Value::Object(imported)) = fields.remove("conditions")
        {
            settings = imported;
            controls = METAPELITE_SETTINGS
                .map(|(key, _)| settings.get(key).map_or(String::new(), Value::encode));
            text = candidate.encode_pretty();
        }
    }
}

fn experiment_editor(source: &str, settings: Option<&[String; 2]>) -> Option<ExperimentEdit> {
    unsafe {
        let live = settings.is_some();
        let dialog = if live {
            alert(
                "Whole-rock phase equilibrium",
                "Import an assay or edit the dry oxide weights and path knots in the JSON. Leave ferric Fe blank to use measured FeO and Fe₂O₃.",
            )
        } else {
            alert(
                "Edit experiment",
                "Edit the cases and their source data. The experiment guide lists the units, supported processes and atlas input fields.",
            )
        };
        let run = if live {
            "Calculate assemblages"
        } else {
            "Run comparison"
        };
        send!(dialog, "addButtonWithTitle:" => Obj, string(run) => Obj);
        if live {
            send!(dialog, "addButtonWithTitle:" => Obj, string("Import assay CSV…") => Obj);
        }
        send!(dialog, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let frame = Rect::new(0., 0., 630., if live { 305. } else { 372. });
        let scroll =
            send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, frame => Rect);
        let text = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, frame => Rect);
        send!(text, "setRichText:" => (), false => bool);
        send!(text, "setAutomaticQuoteSubstitutionEnabled:" => (), false => bool);
        send!(text, "setAutomaticDashSubstitutionEnabled:" => (), false => bool);
        send!(text, "setString:" => (), string(source) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        let mut controls = [NIL; 2];
        let container = settings.map_or(NIL, |values| {
            let layout = Rect::new(0., 0., frame.w(), frame.h() + 76.);
            let container = send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, layout => Rect);
            send!(container, "addSubview:" => (), scroll => Obj);
            for (i, (_, title)) in METAPELITE_SETTINGS.iter().enumerate() {
                let x = i as f64 * frame.w() * 0.5;
                let name = send!(class(c"NSTextField"), "labelWithString:" => Obj, string(title) => Obj);
                send!(name, "setFrame:" => (), Rect::new(x, frame.h() + 51., 300., 20.) => Rect);
                let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj,
                    Rect::new(x, frame.h() + 20., frame.w() * 0.5 - 14., 24.) => Rect);
                send!(field, "setAccessibilityLabel:" => (), string(title) => Obj);
                send!(field, "setStringValue:" => (), string(&values[i]) => Obj);
                if i == 1 {
                    send!(field, "setPlaceholderString:" => (), string("Use measured speciation") => Obj);
                }
                send!(container, "addSubview:" => (), name => Obj);
                send!(container, "addSubview:" => (), field => Obj);
                controls[i] = field;
            }
            container
        });
        let accessory = if live { container } else { scroll };
        send!(dialog, "setAccessoryView:" => (), accessory => Obj);
        let response = send!(dialog, "runModal" => isize);
        let content = (response == 1000 || (live && response == 1001)).then(|| ExperimentEdit {
            text: rust_string(send!(text, "string" => Obj)),
            import_csv: response == 1001,
            settings: settings
                .map(|_| controls.map(|field| rust_string(send!(field, "stringValue" => Obj)))),
        });
        if live {
            for field in controls {
                release(field);
            }
            release(container);
        }
        release(text);
        release(scroll);
        release(dialog);
        content
    }
}

fn edit() {
    let _pool = Pool::new();
    let scenario = with_state(|state| state.run.input);
    unsafe {
        let alert = alert(
            "Calcite reaction inputs",
            "Buffered water at 25 °C. Enter molal values per kilogram of water.",
        );
        send!(alert, "addButtonWithTitle:" => Obj, string("Run model") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let container = send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, Rect::new(0., 0., 430., 240.) => Rect);
        let mut controls = Vec::new();
        for (index, (_, title, getter)) in export::PARAMETERS.iter().enumerate() {
            let y = 211. - index as f64 * 29.;
            let label =
                send!(class(c"NSTextField"), "labelWithString:" => Obj, string(title) => Obj);
            send!(label, "setFrame:" => (), Rect::new(0., y + 2., 257., 21.) => Rect);
            let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(266., y, 161., 23.) => Rect);
            send!(field, "setStringValue:" => (), string(&getter(&scenario).to_string()) => Obj);
            send!(container, "addSubview:" => (), label => Obj);
            send!(container, "addSubview:" => (), field => Obj);
            controls.push(field);
        }
        for pair in controls.windows(2) {
            send!(pair[0], "setNextKeyView:" => (), pair[1] => Obj);
        }
        send!(alert, "setAccessoryView:" => (), container => Obj);
        let response = send!(alert, "runModal" => isize);
        if response == 1000 {
            let numbers = controls
                .iter()
                .map(|&field| {
                    rust_string(send!(field, "stringValue" => Obj))
                        .trim()
                        .parse::<f64>()
                })
                .collect::<Result<Vec<_>, _>>();
            with_state(|state| match numbers {
                Ok(values) => {
                    let value = crate::json::Value::Object(
                        export::PARAMETERS
                            .iter()
                            .zip(values)
                            .map(|((key, _, _), value)| ((*key).into(), value.into()))
                            .collect(),
                    );
                    match export::parse_scenario(&value) {
                        Ok(input) => state.set_run(input, "Custom buffered water".into()),
                        Err(e) => state.status = e,
                    }
                }
                Err(_) => state.status = "Every simulation input requires a number.".into(),
            });
        }
        for field in controls {
            release(field);
        }
        release(container);
        release(alert);
    }
}

fn export() {
    let _pool = Pool::new();
    let formats = [
        ("CSV · results table", Format::Csv),
        ("Excel · results and model inputs", Format::Xlsx),
        ("PDF · reaction report", Format::Pdf),
        ("JSON · replayable run", Format::Json),
        ("AVI · reaction chart video", Format::Avi),
        ("OBJ · calcite unit cell", Format::Obj),
    ];
    let labels = formats
        .iter()
        .map(|(label, _)| (*label).into())
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Export scientific results",
        "Choose a format for the last completed run or the calcite unit cell.",
        &labels,
    ) else {
        return;
    };
    let format = formats[index].1;
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save Palikoi export") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(&format!("palikoi.{}", format.extension())) => Obj);
        panel
    };
    let Some(path) = panel_path(panel) else {
        return;
    };
    if Format::for_path(&path).ok() != Some(format) {
        with_state(|state| {
            state.status = format!(
                "Use the .{} extension for the chosen format.",
                format.extension()
            )
        });
        return;
    }
    let (run, crystal) = with_state(|state| (state.run.clone(), state.crystal.clone()));
    let result = export::save(&path, format, &run, &crystal);
    with_state(|state| {
        state.status = match result {
            Ok(()) => format!(
                "Saved {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Err(e) => e.to_string(),
        }
    });
}

fn capture(view: Obj, path: &std::path::Path) -> bool {
    let _pool = Pool::new();
    unsafe {
        let bounds = view_bounds(view);
        let bitmap = send!(view, "bitmapImageRepForCachingDisplayInRect:" => Obj, bounds => Rect);
        if bitmap.is_null() {
            return false;
        }
        send!(view, "cacheDisplayInRect:toBitmapImageRep:" => (), bounds => Rect, bitmap => Obj);
        let empty = send!(class(c"NSDictionary"), "dictionary" => Obj);
        let image = send!(bitmap, "representationUsingType:properties:" => Obj, 4usize => usize, empty => Obj);
        send!(image, "writeToFile:atomically:" => bool, string(&path.to_string_lossy()) => Obj, true => bool)
    }
}

extern "C" fn tick(view: Obj, _: Sel, _: Obj) {
    let (changed, qa) = with_state(|state| {
        let mut changed = false;
        if !state.uses_online_imagery() {
            state.online_imagery.update(None, false);
        }
        let dragging = state.drag.is_some_and(|drag| drag.moved);
        if state.online_imagery.poll(dragging) && state.uses_online_imagery() {
            state.atlas_cache = None;
            changed = true;
        }
        if state.playback {
            state.run_index = (state.run_index + 1).min(state.run.points.len() - 1);
            state.playback = state.run_index + 1 < state.run.points.len();
            changed = true;
        }
        if state.plate_playback {
            let age = state.plate_display_age();
            let (_, last) = state.plate_limits();
            let step = if state.plate_model().is_some() {
                0.2
            } else {
                0.5
            };
            state.plate_age = (state.plate_age + step).min(last);
            state.plate_playback = state.plate_age < last;
            changed |= state.plate_display_age() != age || !state.plate_playback;
        }
        let qa = state.qa_capture.as_ref().and_then(|path| {
            state.qa_count += 1;
            if state.qa_site.is_some() {
                let ready = state.online_imagery.detail_ready() || !state.online_imagery.enabled;
                ((ready && state.qa_count > 12) || state.qa_count >= 870).then(|| (0, path.clone()))
            } else {
                (state.qa_count % 9 == 0).then(|| (state.qa_count / 9, path.clone()))
            }
        });
        (changed, qa)
    });
    let catalog_changed = public_catalog::poll();
    let paper_changed = paper_view::poll();
    let thin_section_changed = thin_section::poll();
    let assistant_changed = study_assistant::poll();
    if changed || catalog_changed || paper_changed || thin_section_changed || assistant_changed {
        redraw(view);
    }
    if let Some((step, path)) = qa {
        let name = match step {
            0 => "site",
            1 => "atlas-earth",
            2 => "simulation",
            3 => "crystal",
            4 => "moon",
            5 => "mars",
            6 => "venus",
            7 => "mercury",
            8 => "ceres",
            9 => "vesta",
            10 => "io",
            11 => "guide",
            12 => "earth-unit-detail",
            _ => "",
        };
        if !name.is_empty() {
            let target = path.join(format!("{name}.png"));
            if !capture(view, &target) {
                eprintln!("Capture failed for {}", target.display());
            }
        }
        if step == 0 {
            with_state(|state| {
                let source = state
                    .online_imagery
                    .frame
                    .as_ref()
                    .map(|frame| frame.provider().name());
                let coverage = if state
                    .online_imagery
                    .frame
                    .as_ref()
                    .is_some_and(|frame| frame.partial())
                {
                    " · partial tile coverage"
                } else {
                    ""
                };
                eprintln!(
                    "{} · {}{coverage}",
                    state.body.name(),
                    source.unwrap_or("local map")
                );
            });
        }
        match step {
            1 => {
                perform(view, Action::Mode(Mode::Simulation));
                perform(view, Action::Step(0.62));
            }
            2 => {
                perform(view, Action::Mode(Mode::Crystals));
            }
            3 => {
                perform(view, Action::Body(Body::Moon));
                if Body::Moon.geology().is_some()
                    && with_state(|s| s.active_layers().next().is_none())
                {
                    perform(view, Action::Theme(Theme::Geology));
                }
            }
            4 => {
                perform(view, Action::Body(Body::Mars));
                if Body::Mars.geology().is_some()
                    && with_state(|s| s.active_layers().next().is_none())
                {
                    perform(view, Action::Theme(Theme::Geology));
                }
            }
            5 => {
                perform(view, Action::Body(Body::Venus));
            }
            6 => {
                perform(view, Action::Body(Body::Mercury));
            }
            7 => {
                perform(view, Action::Body(Body::Ceres));
            }
            8 => {
                perform(view, Action::Body(Body::Vesta));
            }
            9 => {
                perform(view, Action::Body(Body::Io));
            }
            10 => {
                perform(view, Action::Mode(Mode::Guide));
            }
            11 => {
                perform(view, Action::Body(Body::Earth));
                with_state(|state| {
                    state.center(37.748, 14.999);
                    state.camera.zoom = 28.;
                });
                redraw(view);
            }
            _ => unsafe {
                let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
                send!(app, "terminate:" => (), NIL => Obj);
            },
        }
    }
}

fn migrate_panel_preferences() {
    unsafe {
        let bundle = send!(class(c"NSBundle"), "mainBundle" => Obj);
        let bundle_id = send!(bundle, "bundleIdentifier" => Obj);
        if rust_string(bundle_id) != "com.bnelabs.palikoi" {
            return;
        }
        let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
        let marker = string("PalikoiMigratedPanelPreferencesV1");
        if send!(defaults, "boolForKey:" => i8, marker => Obj) != 0 {
            return;
        }

        let old_id = string("com.bnelabs.mantlume");
        let previous = send!(defaults, "persistentDomainForName:" => Obj, old_id => Obj);
        let current = send!(defaults, "persistentDomainForName:" => Obj, bundle_id => Obj);
        for name in [
            "NSOSPLastRootDirectory",
            "NSWindow Frame GoToSheet",
            "NSNavPanelExpandedSizeForOpenMode",
            "NSNavPanelExpandedSizeForSaveMode",
            "NSNavPanelExpandedStateForSaveMode",
            "NSNavLastUserSetHideExtensionButtonState",
        ] {
            let key = string(name);
            let existing = send!(current, "objectForKey:" => Obj, key => Obj);
            let saved = send!(previous, "objectForKey:" => Obj, key => Obj);
            if existing.is_null() && !saved.is_null() {
                send!(defaults, "setObject:forKey:" => (), saved => Obj, key => Obj);
            }
        }
        send!(defaults, "setBool:forKey:" => (), 1_i8 => i8, marker => Obj);
    }
}

pub fn launch() -> Result<(), String> {
    let _pool = Pool::new();
    migrate_panel_preferences();
    let mut state = State::new()?;
    if let Some(site) = state.qa_site.filter(|_| state.qa_capture.is_some()) {
        focus_imagery_site(&mut state, site);
    }
    STATE.with_borrow_mut(|slot| *slot = Some(state));
    study_accessibility::register_elements();
    let view_class = register(
        c"PalikoiWorkspaceView",
        class(c"NSView"),
        &[
            (selector("isFlipped\0"), yes as *const (), c"B@:"),
            (selector("isOpaque\0"), yes as *const (), c"B@:"),
            (
                selector("acceptsFirstResponder\0"),
                yes as *const (),
                c"B@:",
            ),
            (
                selector("drawRect:\0"),
                draw as *const (),
                c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
            ),
            (selector("mouseDown:\0"), mouse_down as *const (), c"v@:@"),
            (
                selector("mouseDragged:\0"),
                mouse_drag as *const (),
                c"v@:@",
            ),
            (selector("mouseUp:\0"), mouse_up as *const (), c"v@:@"),
            (selector("scrollWheel:\0"), scroll as *const (), c"v@:@"),
            (selector("keyDown:\0"), keyboard as *const (), c"v@:@"),
            (
                selector("isAccessibilityElement\0"),
                yes as *const (),
                c"B@:",
            ),
            (
                selector("accessibilityRole\0"),
                study_accessibility::role as *const (),
                c"@@:",
            ),
            (
                selector("accessibilityLabel\0"),
                study_accessibility::label as *const (),
                c"@@:",
            ),
            (
                selector("accessibilityChildren\0"),
                study_accessibility::children as *const (),
                c"@@:",
            ),
            (selector("tick:\0"), tick as *const (), c"v@:@"),
        ],
    );
    let delegate_class = register(
        c"PalikoiApplicationDelegate",
        class(c"NSObject"),
        &[(
            selector("applicationShouldTerminateAfterLastWindowClosed:\0"),
            should_terminate as *const (),
            c"B@:@",
        )],
    );
    unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        send!(app, "setActivationPolicy:" => bool, 0isize => isize);
        let delegate = send!(allocation(delegate_class), "init" => Obj);
        send!(app, "setDelegate:" => (), delegate => Obj);
        let frame = if std::env::var_os("PALIKOI_QA_COMPACT")
            .or_else(|| std::env::var_os("MANTLUME_QA_COMPACT"))
            .is_some()
        {
            Rect::new(0., 0., 1000., 665.)
        } else {
            Rect::new(0., 0., 1340., 840.)
        };
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            frame => Rect, 1usize | 2 | 4 | 8 => usize, 2usize => usize, false => bool);
        let view = send!(allocation(view_class), "initWithFrame:" => Obj, frame => Rect);
        let appearance = send!(class(c"NSAppearance"), "appearanceNamed:" => Obj, string("NSAppearanceNameDarkAqua") => Obj);
        send!(app, "setAppearance:" => (), appearance => Obj);
        send!(window, "setTitle:" => (), string("Palikoi") => Obj);
        send!(window, "setContentMinSize:" => (), Size { width: 1000., height: 665. } => Size);
        send!(window, "setContentView:" => (), view => Obj);
        send!(window, "makeFirstResponder:" => bool, view => Obj);
        send!(window, "center" => ());
        send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
        send!(app, "activateIgnoringOtherApps:" => (), true => bool);
        send!(class(c"NSTimer"), "scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:" => Obj,
            1. / 30. => f64, view => Obj, selector("tick:\0") => Sel, NIL => Obj, true => bool);
        send!(app, "run" => ());
    }
    Ok(())
}
