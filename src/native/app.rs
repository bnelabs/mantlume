use super::atlas_controller::{
    browse_dated_samples, choose_plate_age, choose_plate_model, dated_record, focus_imagery_site,
    locate, pack_records, plate_dataset, plate_records, search,
};
use super::dialogs::{experiment_notice, open_source};
use super::ffi::{
    NIL, Obj, Painter, Point, Pool, Rect, Sel, Size, allocation, class, register, rust_string,
    selector, send, string,
};
use super::file_actions::{export, import};
use super::simulation_controller::{compare_experiment, edit, edit_experiment, present_experiment};
use super::source_browser::{browse_aster, data_sources};
use super::{
    APP, Action, DEFAULT_ORIENTATION, Drag, Layer, Mode, Selection, State, Theme, discipline_view,
    paper_view, public_catalog, study_accessibility, study_assistant, study_view, thin_section,
    try_with_state, ui, with_state,
};
use crate::data::{Body, FIELD_NOTES};
use crate::json::Value;
use crate::science::Scenario;

pub(super) fn distance(a: Point, b: Point) -> f64 {
    (a.x - b.x).hypot(a.y - b.y)
}

pub(super) fn redraw(view: Obj) {
    unsafe {
        send!(view, "setNeedsDisplay:" => (), true => bool);
    }
}
pub(super) extern "C" fn yes(_: Obj, _: Sel) -> bool {
    true
}
extern "C" fn should_terminate(_: Obj, _: Sel, _: Obj) -> bool {
    true
}

extern "C" fn draw(view: Obj, _: Sel, _: Rect) {
    let bounds = unsafe { view_bounds(view) };
    let painter = Painter::current();
    if try_with_state(|state| ui::draw(state, &painter, bounds)).is_some() {
        study_accessibility::synchronize(view);
    }
}

unsafe fn view_bounds(view: Obj) -> Rect {
    unsafe { send!(view, "bounds" => Rect) }
}

fn mouse_point(view: Obj, event: Obj) -> Point {
    unsafe {
        let location = send!(event, "locationInWindow" => Point);
        send!(view, "convertPoint:fromView:" => Point, location => Point, NIL => Obj)
    }
}

extern "C" fn mouse_down(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    try_with_state(|state| {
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
    try_with_state(|state| {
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
    let action = try_with_state(|state| {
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
    })
    .flatten();
    if let Some(action) = action {
        perform(view, action);
    }
    redraw(view);
}

extern "C" fn scroll(view: Obj, _: Sel, event: Obj) {
    let point = mouse_point(view, event);
    let delta = unsafe { send!(event, "scrollingDeltaY" => f64) };
    try_with_state(|state| {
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
    let Some(mode) = try_with_state(|state| state.mode) else {
        return;
    };
    let key = unsafe { rust_string(send!(event, "charactersIgnoringModifiers" => Obj)) };
    let modifiers = unsafe { send!(event, "modifierFlags" => usize) };
    if key.eq_ignore_ascii_case("k") && modifiers & (1 << 20) != 0 {
        perform(view, Action::CommandPalette);
        return;
    }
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
        " " if mode == Mode::Atlas => Action::PlatePlay,
        " " => Action::Play,
        "f" | "F" => Action::Search,
        "c" | "C" if mode == Mode::Simulation => Action::Experiment,
        "g" | "G" if mode == Mode::Simulation => Action::WholeRockExample,
        "c" | "C" if mode == Mode::Atlas && with_state(|s| s.selected_study().is_some()) => {
            Action::MappedExperiment
        }
        _ => return,
    };
    perform(view, action);
}

pub(super) fn perform(view: Obj, action: Action) {
    match action {
        Action::StudyWorkspace => with_state(study_view::open),
        Action::CommandPalette => super::palette::show(view),
        Action::CataloguedSite(index) => with_state(|state| {
            let Some(site) = state.sites.get(index) else {
                return;
            };
            let (body, latitude, longitude) = (site.body, site.latitude, site.longitude);
            state.choose_body(body);
            state.mode = Mode::Atlas;
            state.selection = Selection::Site(index);
            state.center(latitude, longitude);
            state.study.section = false;
        }),
        Action::Study(action) => study_view::perform(view, action),
        Action::Import => import(),
        Action::AuditData => super::quality_view::open(),
        Action::StructuralView => super::structural_view::open_reference(),
        Action::IngestPreview => super::ingest_view::open(),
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

pub(super) fn capture(view: Obj, path: &std::path::Path) -> bool {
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
    let Some((changed, qa)) = try_with_state(|state| {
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
    }) else {
        return;
    };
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
    APP.with(|app| app.state.replace(Some(state)));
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
            (
                selector("draggingEntered:\0"),
                super::ingest_view::drag_enter as *const (),
                c"Q@:@",
            ),
            (
                selector("performDragOperation:\0"),
                super::ingest_view::drag_drop as *const (),
                c"B@:@",
            ),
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
        super::ingest_view::register_drop(view);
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
