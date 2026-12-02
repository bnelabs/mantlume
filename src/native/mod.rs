mod diagram_view;
mod ffi;
mod metamorphic_view;
mod pack_view;
mod scene;
mod ui;

use crate::crystal::Crystal;
use crate::data::{self, Body, FIELD_NOTES, Site};
use crate::export::{self, Format};
use crate::geometry::{Camera, Vec3};
use crate::json::Value;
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

const PAPER: &str = "https://github.com/bnelabs/telludeck/blob/main/docs/wiki/";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Atlas,
    Simulation,
    Crystals,
    Guide,
}

impl Mode {
    const ALL: [Self; 4] = [Self::Atlas, Self::Simulation, Self::Crystals, Self::Guide];

    fn label(self) -> &'static str {
        match self {
            Self::Atlas => "Atlas",
            Self::Simulation => "Simulation",
            Self::Crystals => "Crystals",
            Self::Guide => "Guide",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Theme {
    Imagery,
    Relief,
    Bathymetry,
    Geology,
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

#[derive(Clone, Copy)]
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
    Simulation,
    Crystal(bool),
    Sketch,
    Play,
    Scrub,
    Edit,
    Experiment,
    WholeRockExample,
    MappedExperiment,
    Import,
    OfflineLayers,
    PackRecords(f64, f64),
    Export,
    Step(f64),
    Source(&'static str),
    SiteSource,
    Guide(usize),
}

#[derive(Clone, Copy)]
struct Hit {
    rect: Rect,
    action: Action,
}

#[derive(Clone, Copy)]
enum Selection {
    Site(usize),
    Note(usize),
    Point(f64, f64),
}

const DEFAULT_ORIENTATION: [f64; 2] = [0.89, -0.82];

struct MappedStudy {
    body: Body,
    site: crate::experiment::Coordinate,
    name: String,
    credit: String,
    request: Value,
}

struct State {
    mode: Mode,
    body: Body,
    camera: Camera,
    theme: Theme,
    layers: [bool; 7],
    imagery: Vec<(Body, Raster)>,
    land_relief: Option<Raster>,
    sea_relief: Option<Raster>,
    custom: Vec<(Body, Raster, String)>,
    atlas_cache: Option<(AtlasKey, Raster)>,
    datasets: Vec<Installed>,
    pack_revision: usize,
    boundaries: Vec<Vec<Vec3>>,
    lunar_structures: Vec<Vec<Vec3>>,
    tracks: Vec<data::Track>,
    earthquakes: Vec<data::Quake>,
    sites: Vec<Site>,
    imports: Vec<Site>,
    selection: Selection,
    mapped_study: Option<MappedStudy>,
    run: Run,
    scenario_name: String,
    run_index: usize,
    playback: bool,
    plate_view: bool,
    plate_age: f64,
    plate_playback: bool,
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
    qa_count: usize,
}

struct Installed {
    pack: Pack,
    active: Vec<bool>,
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
            imagery: vec![(Body::Earth, decode(Body::Earth.image())?)],
            land_relief: None,
            sea_relief: None,
            custom: Vec::new(),
            atlas_cache: None,
            datasets,
            pack_revision: 0,
            boundaries: data::boundary_lines(),
            lunar_structures: data::lunar_structures(),
            tracks: data::tracks(),
            earthquakes: data::earthquakes(),
            sites,
            imports: Vec::new(),
            selection: Selection::Site(0),
            mapped_study: None,
            run: science::simulate(Scenario::default(), 121).map_err(|e| e.to_string())?,
            scenario_name: "Buffered reference water".into(),
            run_index: 0,
            playback: false,
            plate_view: false,
            plate_age: 0.,
            plate_playback: false,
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
            qa_capture: std::env::var_os("MANTLUME_QA_CAPTURE").map(PathBuf::from),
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

    fn atlas_image(&mut self, bounds: Rect) -> Option<&Raster> {
        let dragging = self.drag.is_some_and(|drag| drag.moved);
        let key = AtlasKey {
            camera: self.camera,
            body: self.body,
            theme: self.theme,
            size: [bounds.w(), bounds.h()],
            geology: self.layer(Layer::Lithology),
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
        if !self.imagery.iter().any(|(body, _)| *body == self.body) {
            match decode(self.body.image()) {
                Ok(image) => self.imagery.push((self.body, image)),
                Err(e) => {
                    self.status = e;
                    return None;
                }
            }
        }
        if self.theme == Theme::Relief && self.land_relief.is_none() {
            self.land_relief = decode(include_bytes!("../../assets/topography.jpg")).ok();
        }
        if self.theme == Theme::Bathymetry && self.sea_relief.is_none() {
            self.sea_relief = decode(include_bytes!("../../assets/bathymetry.jpg")).ok();
        }
        let base = match self.theme {
            Theme::Relief => self.land_relief.as_ref(),
            Theme::Bathymetry => self.sea_relief.as_ref(),
            Theme::User => self
                .custom
                .iter()
                .find(|(body, _, _)| *body == self.body)
                .map(|(_, image, _)| image),
            Theme::Blank => None,
            Theme::Imagery | Theme::Geology => self
                .imagery
                .iter()
                .find(|(body, _)| *body == self.body)
                .map(|(_, image)| image),
        };
        let geology = if self.theme == Theme::Geology {
            self.body.geology()
        } else {
            None
        };
        let mut elevation = self
            .active_layers()
            .filter_map(|layer| match &layer.dataset {
                Dataset::Grid(grid) => Some(grid),
                _ => None,
            })
            .collect::<Vec<_>>();
        elevation.sort_by_key(|grid| grid.regional());
        let image = scene::globe(
            bounds,
            Projection::new(self.camera, bounds),
            self.body,
            scene::GlobeLayers {
                base,
                geology,
                lithology: key.geology,
                ocean_color: self.theme == Theme::Imagery,
                height: &elevation,
            },
            dragging,
        );
        self.atlas_cache = Some((key, image));
        self.atlas_cache.as_ref().map(|(_, image)| image)
    }

    fn active_layers(&self) -> impl Iterator<Item = &packs::Layer> {
        self.datasets
            .iter()
            .filter(|d| d.pack.body == self.body)
            .flat_map(|d| d.pack.layers.iter().zip(&d.active))
            .filter_map(|(layer, &active)| active.then_some(layer))
    }

    fn rebuild_pack_view(&mut self) {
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
        let region = ui::Layout::new(self.bounds).middle;
        let map = Projection::new(self.camera, region);
        let (x, y) = map.locate(point);
        let Some(hit) = self.camera.unproject(x, y) else {
            return;
        };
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
    STATE.with_borrow_mut(|slot| f(slot.as_mut().expect("TelluDeck view was not initialized")))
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
        .find(|h| matches!(h.action, Action::Scrub))
    {
        let t = ((point.x - hit.rect.x()) / hit.rect.w()).clamp(0., 1.);
        if state.mode == Mode::Atlas {
            state.plate_age = t * 120.;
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
        let region = ui::Layout::new(state.bounds).middle;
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
                Mode::Atlas => {
                    state
                        .camera
                        .rotate(dx, dy, Projection::new(state.camera, region).radius)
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
        if state.mode == Mode::Atlas && ui::Layout::new(state.bounds).middle.contains(point) {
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
        if ui::Layout::new(state.bounds).middle.contains(point) {
            let factor = (delta * 0.013).clamp(-0.20, 0.20).exp();
            match state.mode {
                Mode::Atlas => state.camera.zoom(factor),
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
    let action = match key.as_str() {
        "1" => Action::Mode(Mode::Atlas),
        "2" => Action::Mode(Mode::Simulation),
        "3" => Action::Mode(Mode::Crystals),
        "4" => Action::Mode(Mode::Guide),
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
        Action::Import => import(),
        Action::OfflineLayers => offline_layers(),
        Action::PackRecords(lat, lon) => pack_records(lat, lon),
        Action::Export => export(),
        Action::Locate => locate(),
        Action::Search => search(),
        Action::Edit => edit(),
        Action::Experiment => compare_experiment(),
        Action::WholeRockExample => match crate::json::parse(crate::metapelite::EXAMPLE) {
            Ok(request) => edit_experiment(request),
            Err(err) => experiment_notice("Open experiment", &err),
        },
        Action::MappedExperiment => {
            if let Some(request) =
                with_state(|state| state.selected_study().map(|study| study.request.clone()))
            {
                edit_experiment(request);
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
                Action::Note(index) => {
                    let note = &FIELD_NOTES[index];
                    state.selection = Selection::Note(index);
                    state.center(note.latitude, note.longitude);
                    state.layers[Layer::Notes as usize] = true;
                }
                Action::Zoom(by) => match state.mode {
                    Mode::Atlas => state.camera.zoom(by),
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
                    state.plate_view = !state.plate_view;
                    state.plate_playback = false;
                }
                Action::PlatePlay if state.body == Body::Earth => {
                    state.plate_view = true;
                    state.plate_playback = !state.plate_playback;
                    if state.plate_age >= 120. {
                        state.plate_age = 0.;
                    }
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
        "Enter latitude and east longitude in decimal degrees, separated by a comma.",
        &initial,
    ) else {
        return;
    };
    let point = entry
        .split_once(',')
        .and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?)));
    with_state(|state| {
        if let Some((lat, lon)) = point
            .filter(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))
        {
            state.selection = Selection::Point(lat, lon);
            state.center(lat, lon);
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
            state.center(*lat, *lon);
            state.mode = Mode::Atlas;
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
        let loaded = Pack::open(&path);
        with_state(|state| match loaded {
            Ok(pack) => {
                let title = pack.title.clone();
                let body = pack.body;
                state
                    .datasets
                    .retain(|old| old.pack.id != pack.id || old.pack.body != body);
                state.datasets.push(Installed::new(pack));
                state.choose_body(body);
                state.mode = Mode::Atlas;
                state.rebuild_pack_view();
                state.status = format!("Loaded {title}");
                state.remember_packs();
            }
            Err(e) => state.status = e,
        });
    } else if extension == "json" {
        let result = crate::project::read(&path).and_then(|saved| {
            with_state(|state| {
                let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                crate::project::reopen(&saved, &installed)
            })
        });
        match result {
            Ok(document) => {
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

fn offline_layers() {
    let (body, mut labels, mut actions) = with_state(|state| {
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
    labels.push("Import an offline pack…".into());
    let message = format!(
        "Layers for {}. Select a layer to toggle it. Imported files remain in their original folders.",
        body.name()
    );
    let Some(index) = choose("Offline layers", &message, &labels) else {
        return;
    };
    if index >= actions.len() {
        import();
        return;
    }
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
            .map(|p| p.pack.inspect(lat, lon))
            .collect();
        (
            crate::json::Value::Array(data).encode_pretty(),
            format!("{:.5}° latitude, {:.5}° east longitude", lat, lon),
        )
    });
    let _pool = Pool::new();
    unsafe {
        let dialog = alert("Offline source records", &summary);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Copy JSON") => Obj);
        let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        let text = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        send!(text, "setEditable:" => (), false => bool);
        send!(text, "setString:" => (), string(&report) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        send!(dialog, "setAccessoryView:" => (), scroll => Obj);
        if send!(dialog, "runModal" => isize) == 1001 {
            let pasteboard = send!(class(c"NSPasteboard"), "generalPasteboard" => Obj);
            send!(pasteboard, "clearContents" => isize);
            send!(pasteboard, "setString:forType:" => bool, string(&report) => Obj, string("public.utf8-plain-text") => Obj);
        }
        release(text);
        release(scroll);
        release(dialog);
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
        9 => {
            let project = crate::json::parse(coupled::PROJECT_EXAMPLE).and_then(|setup| {
                with_state(|state| {
                    let installed: Vec<_> = state.datasets.iter().map(|item| &item.pack).collect();
                    crate::project::create(&setup, &installed)
                })
            });
            if let Err(error) = project.and_then(|document| review_project(&document, true)) {
                experiment_notice("Whetstone Lake burial and extraction", &error);
            }
            return;
        }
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
        });
        state.mode = Mode::Atlas;
        state.plate_view = false;
        state.plate_playback = false;
        state.status = format!("{title} · survey and assay verified");
    });
    let actions = if allow_save {
        vec!["Save offline project".into(), "View simulation".into()]
    } else {
        vec!["View simulation".into()]
    };
    if let Some(choice) = choose(title, &message, &actions) {
        if allow_save && choice == 0 {
            let panel = unsafe { send!(class(c"NSSavePanel"), "savePanel" => Obj) };
            unsafe {
                send!(panel, "setNameFieldStringValue:" => (), string("project.json") => Obj);
            }
            if let Some(path) = panel_path(panel) {
                crate::experiment::save(&path, document)?;
            }
        } else {
            present_experiment(simulation);
        }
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
            "Acebuches amphibolite · calibrated fixed bulk\nFour capsule experiments constrain the plotted P–T waypoints.".into()
        } else if format == Some(coupled::RESULT_FORMAT) {
            let mass = |key| {
                1000.0
                    * result
                        .get("final_inventory")
                        .and_then(|inventory| inventory.get(key))
                        .and_then(Value::number)
                        .unwrap_or_default()
            };
            let flags = result
                .get("search_limit_frames")
                .and_then(Value::number)
                .unwrap_or_default();
            let caution = if flags == 0.0 {
                String::new()
            } else {
                format!("\n{flags:.0} frames reached the search limit.")
            };
            format!(
                "{formation} · {bulk_id}\nRetained {:.3} g · Fluid {:.3} g · Melt {:.3} g per initial kg\nPhase modes shown before each extraction.{caution}",
                mass("total_retained_kg"),
                mass("total_extracted_fluid_kg"),
                mass("total_extracted_melt_kg"),
            )
        } else if format == Some(whole_rock::RESULT_FORMAT) {
            format!(
                "{formation} · Durham University XRF mean\nModeled equilibrium using the pinned water and oxidation assumptions."
            )
        } else {
            format!(
                "{formation} · {sample} · {mode:.2} vol% {mineral}\nEquilibrium in a closed Al₂SiO₅ pool along the prescribed path."
            )
        };
        let action = loop {
            match metamorphic_view::show(result, &note) {
                metamorphic_view::Action::Diagram => {
                    if let Err(error) = diagram_view::show(result) {
                        experiment_notice("Open phase diagram", &error);
                    }
                }
                action => break action,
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
                        state.mapped_study = Some(MappedStudy {
                            body: Body::Earth,
                            site,
                            name: formation.to_owned(),
                            credit,
                            request: request.clone(),
                        });
                        state.mode = Mode::Atlas;
                        state.plate_view = false;
                        state.plate_playback = false;
                        state.status = "Mapped metamorphic scenario".into();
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
            send!(panel, "setNameFieldStringValue:" => (), string("mantlume-experiment.json") => Obj);
            panel
        };
        if let Some(path) = panel_path(panel) {
            let saved = experiment::save(&path, &result);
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
        send!(panel, "setTitle:" => (), string("Save TelluDeck export") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(&format!("mantlume.{}", format.extension())) => Obj);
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
        if state.playback {
            state.run_index = (state.run_index + 1).min(state.run.points.len() - 1);
            state.playback = state.run_index + 1 < state.run.points.len();
            changed = true;
        }
        if state.plate_playback {
            state.plate_age = (state.plate_age + 0.5).min(120.);
            state.plate_playback = state.plate_age < 120.;
            changed = true;
        }
        let qa = state.qa_capture.as_ref().and_then(|path| {
            state.qa_count += 1;
            (state.qa_count % 9 == 0).then(|| (state.qa_count / 9, path.clone()))
        });
        (changed, qa)
    });
    if changed {
        redraw(view);
    }
    if let Some((step, path)) = qa {
        let name = match step {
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

pub fn launch() -> Result<(), String> {
    let _pool = Pool::new();
    let state = State::new()?;
    STATE.with_borrow_mut(|slot| *slot = Some(state));
    let view_class = register(
        c"TelluDeckWorkspaceView",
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
            (selector("tick:\0"), tick as *const (), c"v@:@"),
        ],
    );
    let delegate_class = register(
        c"TelluDeckApplicationDelegate",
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
        let frame = Rect::new(0., 0., 1340., 840.);
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            frame => Rect, 1usize | 2 | 4 | 8 => usize, 2usize => usize, false => bool);
        let view = send!(allocation(view_class), "initWithFrame:" => Obj, frame => Rect);
        let appearance = send!(class(c"NSAppearance"), "appearanceNamed:" => Obj, string("NSAppearanceNameDarkAqua") => Obj);
        send!(app, "setAppearance:" => (), appearance => Obj);
        send!(window, "setTitle:" => (), string("TelluDeck") => Obj);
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
