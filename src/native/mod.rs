mod app;
mod atlas_controller;
mod atlas_imagery;
mod basin_view;
mod chart_view;
mod diagram_view;
mod dialogs;
mod discipline_view;
mod ffi;
mod file_actions;
mod geochronology_view;
mod geological_time;
pub(crate) mod http;
mod ingest_view;
mod metamorphic_view;
mod modal;
mod pack_view;
mod palette;
mod paper_view;
mod public_catalog;
mod quality_view;
mod scene;
mod simulation_controller;
mod source_browser;
mod structural_view;
mod study_accessibility;
mod study_assistant;
mod study_controls;
mod study_view;
mod subsurface_view;
mod terrain_view;
mod thin_section;
mod transect_view;
mod ui;

pub use app::launch;
use app::{distance, perform, redraw, yes};
use atlas_controller::{IMAGERY_SITES, install_atlas_pack, install_iodp313};
use dialogs::{
    alert, choose, experiment_notice, open_source, panel_path, popup, show_source_records,
    text_input,
};
use simulation_controller::{present_experiment, review_project};

use crate::crystal::Crystal;
use crate::data::{self, Body, FIELD_NOTES, Site};
use crate::geometry::{Camera, Vec3};
use crate::json::Value;
use crate::packs::geochronology::DatedSample;
use crate::packs::{self, Dataset, Kind, Pack};
use crate::raster::Raster;
use crate::science::{self, Run, Scenario};
use ffi::{Point, Rect, decode};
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
    IngestPreview,
    AuditData,
    StructuralView,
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
    CommandPalette,
    CataloguedSite(usize),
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
    publisher_request: Option<public_catalog::Pending>,
    thin_section_request: Option<thin_section::Pending>,
    manuscript_job: Option<paper_view::Job>,
    assistant_job: Option<study_assistant::Job>,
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
        let crystal = Crystal::calcite()?;
        let ion = crystal.carbonate()?;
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
            publisher_request: None,
            thin_section_request: None,
            manuscript_job: None,
            assistant_job: None,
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
        // An external texture can be supplied while the app is open.
        if self
            .imagery
            .iter()
            .any(|(cached, image)| *cached == body && image.is_none())
        {
            self.imagery.retain(|(cached, _)| *cached != body);
            self.atlas_cache = None;
        }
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
                Err(error) => {
                    self.status = if matches!(self.body, Body::Mercury | Body::Ceres | Body::Vesta)
                    {
                        format!("Local {} overview unavailable", self.body.name())
                    } else {
                        error
                    };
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
        if !reconstruction {
            let error = self.active_layers().find_map(|layer| layer.dataset().err());
            if let Some(error) = error {
                self.status = error;
            }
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
            .filter(|layer| !reconstruction && layer.kind == Kind::Grid)
            .filter_map(|layer| match layer.dataset() {
                Ok(Dataset::Grid(grid)) => Some(grid),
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
        if self.surface_unavailable() {
            "Reference sphere · local surface imagery unavailable"
        } else {
            self.body.credit()
        }
    }

    fn surface_unavailable(&self) -> bool {
        self.imagery
            .iter()
            .any(|(body, image)| *body == self.body && image.is_none())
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
                        layer.dated_samples().into_iter().flatten().enumerate().map(
                            move |(sample, value)| {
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
                            },
                        )
                    })
            })
    }

    fn selected_date(&self) -> Option<(&packs::Layer, &DatedSample)> {
        match self.selection {
            Selection::Date(date) => {
                let layer = self
                    .datasets
                    .get(date.dataset)?
                    .pack
                    .layers
                    .get(date.layer)?;
                Some((layer, layer.dated_samples().ok()?.get(date.sample)?))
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

struct App {
    state: RefCell<Option<State>>,
    modals: modal::Views,
    accessibility: study_accessibility::Accessibility,
    palette: RefCell<Option<palette::Panel>>,
    assistant_form: RefCell<Option<study_assistant::form::Form>>,
    assistant_review: RefCell<Option<study_assistant::review::Inspector>>,
    quality_view: RefCell<Option<quality_view::Panel>>,
    chart_view: RefCell<Option<chart_view::Panel>>,
    ingest_view: RefCell<Option<ingest_view::Panel>>,
    study_controls: RefCell<Option<study_controls::Form>>,
}

thread_local! {
    static APP: App = const {
        App {
            state: RefCell::new(None),
            modals: modal::Views::new(),
            accessibility: study_accessibility::Accessibility::new(),
            palette: RefCell::new(None),
            assistant_form: RefCell::new(None),
            assistant_review: RefCell::new(None),
            quality_view: RefCell::new(None),
            chart_view: RefCell::new(None),
            ingest_view: RefCell::new(None),
            study_controls: RefCell::new(None),
        }
    };
}

fn with_modal<T>(f: impl FnOnce(&modal::Views) -> T) -> T {
    APP.with(|app| f(&app.modals))
}

fn try_with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    APP.with(|app| app.state.try_borrow_mut().ok()?.as_mut().map(f))
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    try_with_state(f).expect("Palikoi workspace state is available")
}
