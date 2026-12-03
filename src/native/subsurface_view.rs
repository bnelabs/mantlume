use super::ffi::{
    Color, NIL, Obj, Painter, Point, Pool, Rect, Sel, Size, allocation, class, font, register,
    release, rust_string, selector, send, string,
};
use super::terrain_view::{decimal_field, section_coordinates, section_fields};
use super::{Selection, choose, modal, panel_path, popup, with_modal, with_state};
use crate::data::Body;
use crate::packs::subsurface::{Borehole, INDEX_SCHEMA, SCHEMA, Section};
use std::fmt::Write as _;
use std::io::Write as _;

const WIDTH: f64 = 784.0;
const HEIGHT: f64 = 580.0;
const CHART: f64 = 386.0;
const INK: Color = Color::rgb(232, 240, 246);
const MUTED: Color = Color::rgb(164, 191, 209);
const GRID: Color = Color::rgb(52, 69, 83);
const ZERO: Color = Color::rgb(216, 136, 118);
const PARTIAL: Color = Color::rgb(116, 159, 208);
const FULL: Color = Color::rgb(111, 205, 181);
const PICK: Color = Color::rgb(250, 210, 135);

pub(super) struct View {
    section: Section,
    max_depth: f64,
    selection: usize,
    depth: f64,
    pick: Option<usize>,
    chart: Obj,
    chooser: Obj,
    depth_field: Obj,
    details: Obj,
}

impl View {
    fn graph() -> Rect {
        Rect::new(88.0, 89.0, WIDTH - 208.0, 214.0)
    }

    fn x(&self, distance: f64) -> f64 {
        let graph = Self::graph();
        graph.x() + graph.w() * distance / self.section.distance_m
    }

    fn y(&self, depth: f64) -> f64 {
        let graph = Self::graph();
        graph.y() + graph.h() * depth / self.max_depth
    }

    fn draw(&self, p: &Painter) {
        p.rounded(
            Rect::new(0.0, 0.0, WIDTH - 32.0, CHART),
            9.0,
            Color::rgb(21, 31, 42),
            None,
        );
        p.title(&self.section.title, 17.0, 12.0, 19.0, 0.45, INK);
        p.title(
            if self.section.is_index {
                "Reported borehole length (m)"
            } else {
                "Depth below local seafloor (m)"
            },
            17.0,
            41.0,
            11.0,
            0.25,
            MUTED,
        );
        let graph = Self::graph();
        for index in 0..=4 {
            let depth = self.max_depth * index as f64 / 4.0;
            let y = self.y(depth);
            p.line(
                Point {
                    x: graph.x() - 16.,
                    y,
                },
                Point {
                    x: graph.right() + 30.,
                    y,
                },
                GRID,
                0.8,
            );
            p.centered(
                &format!("{depth:.0}"),
                Rect::new(17., y - 7., 45., 14.),
                10.,
                0.2,
                MUTED,
            );
        }
        for (index, column) in self.section.columns.iter().enumerate() {
            let x = self.x(column.distance_m);
            let active = index == self.selection;
            let hole = &column.hole;
            let color = if active { INK } else { MUTED };
            let id = hole.id.strip_prefix("313-").unwrap_or(&hole.id);
            let top = graph.y();
            if active {
                p.fill(
                    Rect::new(x - 23., top, 46., graph.h()),
                    Color::rgb(32, 48, 63),
                );
            }
            if active || !self.section.is_index {
                p.centered(
                    id,
                    Rect::new(x - 57., top - 25., 114., 18.),
                    12.,
                    0.46,
                    color,
                );
            }
            if let Some(depth) = hole.penetration_m {
                p.line(
                    Point { x, y: top },
                    Point {
                        x,
                        y: self.y(depth),
                    },
                    if self.section.is_index {
                        if active { FULL } else { PARTIAL }
                    } else {
                        GRID
                    },
                    if self.section.is_index { 2.0 } else { 1.0 },
                );
            } else if self.section.is_index {
                p.circle(Point { x, y: top }, 3.0, PICK, None);
            }
            for run in &hole.runs {
                let (shift, ink) = if run.recovery_pct == 0.0 {
                    (-12.0, ZERO)
                } else if run.recovery_pct < 100.0 {
                    (-7.0, PARTIAL)
                } else {
                    (-2.0, FULL)
                };
                let top = self.y(run.top_m);
                let height = (self.y(run.bottom_m) - top).max(0.45);
                p.fill(Rect::new(x + shift, top, 4.0, height), ink);
            }
            for pick in &hole.picks {
                if let Some(depth) = pick.depth_m {
                    let y = self.y(depth);
                    p.line(Point { x: x + 7., y }, Point { x: x + 16., y }, PICK, 1.0);
                }
            }
            if active && !self.section.is_index {
                let y = self.y(self.depth);
                p.line(Point { x: x - 23., y }, Point { x: x + 23., y }, INK, 1.1);
            }
            if active || !self.section.is_index {
                p.centered(
                    &format!("{:.2}", column.distance_m / 1000.0),
                    Rect::new(x - 41.0, graph.bottom() + 6., 82.0, 16.0),
                    11.,
                    0.25,
                    color,
                );
            }
        }
        p.centered(
            "Distance along section (km)",
            Rect::new(graph.x(), graph.bottom() + 25., graph.w(), 16.),
            11.,
            0.25,
            MUTED,
        );
        if self.section.is_index {
            p.title(
                &format!(
                    "{} indexed boreholes · lengths referenced to individual borehole starts",
                    self.section.columns.len()
                ),
                26.0,
                CHART - 28.0,
                11.0,
                0.24,
                INK,
            );
            return;
        }
        for (x, name, ink) in [
            (26.0, "Zero recovery", ZERO),
            (155.0, "Partial recovery", PARTIAL),
            (296.0, "100% or more", FULL),
            (441.0, "Interpreted pick", PICK),
            (589.0, "Gap in logged runs", GRID),
        ] {
            p.fill(Rect::new(x, CHART - 24.0, 11.0, 8.0), ink);
            p.title(name, x + 16.0, CHART - 28.0, 11.0, 0.24, INK);
        }
    }

    fn selection_text(&self) -> String {
        let column = &self.section.columns[self.selection];
        let hole = &column.hole;
        let mut details = format!(
            "{}  ·  {:.6}°, {:.6}° east  ·  {:.1} m along  ·  {:+.1} m cross-track\n",
            hole.id, hole.site.lat, hole.site.lon, column.distance_m, column.cross_track_m
        );
        if let Some(record) = hole.index_record() {
            if let Some(length) = hole.penetration_m {
                let _ = writeln!(details, "{length} m reported borehole length");
            } else {
                details.push_str("Borehole length unreported\n");
            }
            let precision = record
                .get("reported_precision")
                .and_then(crate::json::Value::text)
                .unwrap_or("unreported");
            let _ = writeln!(details, "BGS position precision · {precision}");
            if let Some(url) = record
                .get("source_log_url")
                .and_then(crate::json::Value::text)
            {
                let _ = writeln!(details, "Published scan record · {url}");
            } else {
                details.push_str("Published scan link unlisted\n");
            }
            return details;
        }
        if let Some(index) = self.pick {
            let record = &hole.picks[index];
            let basis = if record.depth_m.is_some() {
                "Published depth below local seafloor"
            } else {
                "Original depth notation retained in the source row"
            };
            let _ = write!(
                details,
                "Interpreted seismic boundary · {basis}\n\n{}",
                hole.pick_details(index)
            );
            return details;
        }
        let _ = writeln!(
            details,
            "{:.2} m below seafloor · {:.2} m reported total penetration",
            self.depth,
            hole.penetration_m.unwrap_or(0.0)
        );
        let mut count = 0;
        for (index, run) in hole
            .runs
            .iter()
            .enumerate()
            .filter(|(_, run)| run.at(self.depth))
        {
            count += 1;
            let _ = write!(
                details,
                "\nObserved core run · {:.2}–{:.2} m CSF-A · {:.1}% recovered\n{}",
                run.top_m,
                run.bottom_m,
                run.recovery_pct,
                hole.run_details(index)
            );
        }
        if count == 0 {
            details.push_str("\nNo core run covers this depth in the source table.");
        }
        details
    }

    fn refresh(&self) -> impl FnOnce() + use<> {
        let (chooser, depth_field, details, chart) =
            (self.chooser, self.depth_field, self.details, self.chart);
        let selection = self.selection as isize;
        let depth = format!("{:.2}", self.depth);
        let description = self.selection_text();
        move || unsafe {
            send!(chooser, "selectItemAtIndex:" => (), selection => isize);
            send!(depth_field, "setStringValue:" => (), string(&depth) => Obj);
            send!(details, "setString:" => (), string(&description) => Obj);
            send!(details, "scrollRangeToVisible:" => (), Range { location: 0, length: 0 } => Range);
            send!(chart, "setNeedsDisplay:" => (), true => bool);
        }
    }
}

#[repr(C)]
struct Range {
    location: usize,
    length: usize,
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| views.subsurface.read(|view| view.draw(&Painter::current())));
}

extern "C" fn inspect_point(view: Obj, _: Sel, event: Obj) {
    let local = unsafe {
        let point = send!(event, "locationInWindow" => Point);
        send!(view, "convertPoint:fromView:" => Point, point => Point, NIL => Obj)
    };
    let graph = View::graph();
    if !(graph.y()..=graph.bottom()).contains(&local.y) {
        return;
    }
    let refresh = with_modal(|views| {
        views
            .subsurface
            .update(|view| {
                let (index, _) = view
                    .section
                    .columns
                    .iter()
                    .enumerate()
                    .map(|(index, column)| (index, (view.x(column.distance_m) - local.x).abs()))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .filter(|(_, distance)| *distance <= 25.0)?;
                view.selection = index;
                view.depth =
                    ((local.y - graph.y()) * view.max_depth / graph.h() * 100.0).round() / 100.0;
                view.pick = None;
                Some(view.refresh())
            })
            .flatten()
    });
    if let Some(refresh) = refresh {
        refresh();
    }
}

extern "C" fn inspect_field(_: Obj, _: Sel, _: Obj) {
    let Some((chooser, depth_field)) = with_modal(|views| {
        views
            .subsurface
            .read(|view| (view.chooser, view.depth_field))
    }) else {
        return;
    };
    let index = unsafe { send!(chooser, "indexOfSelectedItem" => isize) };
    let input = unsafe { rust_string(send!(depth_field, "stringValue" => Obj)) };
    let refresh = with_modal(|views| {
        views.subsurface.update(|view| {
            if let Ok(index) = usize::try_from(index)
                && index < view.section.columns.len()
            {
                if view.section.is_index {
                    view.selection = index;
                    return Ok(view.refresh());
                }
                if let Ok(depth) = decimal_field(&input, "depth")
                    && (0.0..=view.max_depth).contains(&depth)
                {
                    view.selection = index;
                    view.depth = depth;
                    view.pick = None;
                    return Ok(view.refresh());
                }
            }
            Err((
                view.details,
                format!(
                    "Enter a depth from 0 to {:.0} metres below the seafloor.",
                    view.max_depth
                ),
            ))
        })
    });
    match refresh {
        Some(Ok(refresh)) => refresh(),
        Some(Err((details, message))) => unsafe {
            send!(details, "setString:" => (), string(&message) => Obj);
        },
        None => {}
    }
}

extern "C" fn button(_: Obj, _: Sel, sender: Obj) {
    let tag = unsafe { send!(sender, "tag" => isize) };
    if tag == 4 {
        let Some((id, record)) = with_modal(|views| {
            views
                .subsurface
                .read(|view| {
                    let hole = &view.section.columns.get(view.selection)?.hole;
                    Some((hole.id.clone(), hole.index_record()?.clone()))
                })
                .flatten()
        }) else {
            return;
        };
        let links = super::discipline_view::links(&record).collect::<Vec<_>>();
        let mut options = vec!["View or copy original metadata…".into()];
        options.extend(links.iter().map(|(label, _)| (*label).into()));
        match choose(&id, "BGS borehole index and source links", &options) {
            Some(0) => {
                super::show_source_records("Borehole index record", &id, &record.encode_pretty())
            }
            Some(index) => super::open_source(links[index - 1].1),
            None => {}
        }
        return;
    }
    if tag != 3 {
        modal::stop(tag);
        return;
    }
    let Some((selected, name, labels)) = with_modal(|views| {
        views.subsurface.read(|view| {
            let hole = &view.section.columns[view.selection].hole;
            let labels = hole
                .picks
                .iter()
                .enumerate()
                .map(|(index, pick)| {
                    let name = if pick.label.is_empty() {
                        "Unnamed pick"
                    } else {
                        &pick.label
                    };
                    let depth = if pick.depth_text.is_empty() {
                        "No depth given"
                    } else {
                        &pick.depth_text
                    };
                    format!("{}   {name} · {depth}", index + 1)
                })
                .collect::<Vec<_>>();
            (view.selection, hole.id.clone(), labels)
        })
    }) else {
        return;
    };
    if let Some(index) = choose(
        &name,
        "Choose a publisher seismic boundary record. Depth notation follows the source.",
        &labels,
    ) {
        let refresh = with_modal(|views| {
            views
                .subsurface
                .update(|view| {
                    if view.selection != selected {
                        return None;
                    }
                    let pick = view.section.columns[selected].hole.picks.get(index)?;
                    view.pick = Some(index);
                    if let Some(depth) = pick.depth_m {
                        view.depth = depth;
                    }
                    Some(view.refresh())
                })
                .flatten()
        });
        if let Some(refresh) = refresh {
            refresh();
        }
    }
}

fn show(section: Section) -> Result<(), String> {
    let start = section
        .columns
        .first()
        .ok_or("The subsurface section has no boreholes.")?;
    let depth = start.hole.runs.first().map_or(0.0, |run| run.top_m);
    let deepest = section
        .columns
        .iter()
        .map(|column| column.hole.extent_m())
        .fold(1.0, f64::max);
    let increment = (deepest / 4.0).log10().floor();
    let increment = 10_f64.powf(increment);
    let max_depth = (deepest / (4.0 * increment)).ceil() * 4.0 * increment;
    let mut view_class = class(c"PalikoiSubsurfaceView");
    if view_class.is_null() {
        view_class = register(
            c"PalikoiSubsurfaceView",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), super::yes as *const (), c"B@:"),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
                (
                    selector("mouseDown:\0"),
                    inspect_point as *const (),
                    c"v@:@",
                ),
                (
                    selector("inspectSubsurfaceDepth:\0"),
                    inspect_field as *const (),
                    c"v@:@",
                ),
                (
                    selector("pressSubsurfaceButton:\0"),
                    button as *const (),
                    c"v@:@",
                ),
                (
                    selector("windowShouldClose:\0"),
                    modal::close as *const (),
                    c"B@:@",
                ),
            ],
        );
    }
    let outcome = unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        let parent = send!(app, "mainWindow" => Obj);
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            Rect::new(0., 0., WIDTH, HEIGHT) => Rect, 3usize => usize, 2usize => usize, false => bool);
        send!(window, "setReleasedWhenClosed:" => (), false => bool);
        send!(window, "setTitle:" => (), string("Subsurface section") => Obj);
        let container = send!(window, "contentView" => Obj);
        let chart = send!(allocation(view_class), "initWithFrame:" => Obj,
            Rect::new(16., HEIGHT - CHART - 14., WIDTH - 32., CHART) => Rect);
        send!(window, "setDelegate:" => (), chart => Obj);
        let labels = section
            .columns
            .iter()
            .map(|column| column.hole.id.clone())
            .collect::<Vec<_>>();
        let chooser = popup(Rect::new(16., 147., 160., 29.), &labels);
        send!(chooser, "setAccessibilityLabel:" => (), string("Borehole") => Obj);
        let depth_label =
            send!(class(c"NSTextField"), "labelWithString:" => Obj, string("Depth (m)") => Obj);
        send!(depth_label, "setFrame:" => (), Rect::new(184., 149., 68., 20.) => Rect);
        let depth_field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(255., 149., 78., 23.) => Rect);
        send!(depth_field, "setAccessibilityLabel:" => (), string("Depth in metres below local seafloor") => Obj);
        let action = selector("inspectSubsurfaceDepth:\0");
        for control in [chooser, depth_field] {
            send!(control, "setTarget:" => (), chart => Obj);
            send!(control, "setAction:" => (), action => Sel);
        }
        let depth_button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
            string("Inspect") => Obj, chart => Obj, action => Sel);
        send!(depth_button, "setFrame:" => (), Rect::new(341., 147., 74., 27.) => Rect);
        for control in [depth_label, depth_field, depth_button] {
            send!(control, "setHidden:" => (), section.is_index => bool);
        }
        let text_rect = Rect::new(16., 48., WIDTH - 32., 92.);
        let scroll =
            send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, text_rect => Rect);
        let details = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj,
            Rect::new(0., 0., text_rect.w(), text_rect.h()) => Rect);
        send!(details, "setEditable:" => (), false => bool);
        send!(details, "setFont:" => (), font(12.0, 0.0) => Obj);
        send!(details, "setTextContainerInset:" => (), Size { width: 7.0, height: 5.0 } => Size);
        send!(details, "setAccessibilityLabel:" => (), string("Selected borehole source record and depth") => Obj);
        send!(scroll, "setDocumentView:" => (), details => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        for control in [
            chart,
            chooser,
            depth_label,
            depth_field,
            depth_button,
            scroll,
        ] {
            send!(container, "addSubview:" => (), control => Obj);
        }
        for (title, x, y, width, tag) in [
            (
                if section.is_index {
                    "Borehole source record…"
                } else {
                    "Seismic boundary records…"
                },
                WIDTH - 216.,
                147.,
                200.,
                if section.is_index { 4isize } else { 3isize },
            ),
            ("Show borehole on map", 16., 12., 168., 2),
            ("Save CSV…", WIDTH - 209., 12., 104., 1),
            ("Done", WIDTH - 96., 12., 80., 0),
        ] {
            let control = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string(title) => Obj, chart => Obj, selector("pressSubsurfaceButton:\0") => Sel);
            send!(control, "setFrame:" => (), Rect::new(x, y, width, 27.0) => Rect);
            send!(control, "setTag:" => (), tag => isize);
            send!(control, "setAccessibilityLabel:" => (), string(title) => Obj);
            send!(container, "addSubview:" => (), control => Obj);
        }
        let state = View {
            section,
            max_depth,
            selection: 0,
            depth,
            pick: None,
            chart,
            chooser,
            depth_field,
            details,
        };
        state.refresh()();
        let outcome = with_modal(|views| {
            views.subsurface.present(state, || {
                send!(window, "center" => ());
                send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
                send!(app, "runModalForWindow:" => isize, window => Obj)
            })
        });
        send!(window, "orderOut:" => (), NIL => Obj);
        send!(window, "setDelegate:" => (), NIL => Obj);
        if !parent.is_null() {
            send!(parent, "makeKeyAndOrderFront:" => (), NIL => Obj);
        }
        for element in [chooser, depth_field, details, scroll, chart, window] {
            release(element);
        }
        outcome?
    };
    match outcome {
        (1, view) => {
            let panel = unsafe {
                let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
                send!(panel, "setNameFieldStringValue:" => (), string("subsurface-section.csv") => Obj);
                panel
            };
            if let Some(path) = panel_path(panel) {
                crate::export::atomic_write(&path, |writer| {
                    writer.write_all(view.section.csv().as_bytes())
                })
                .map_err(|error| format!("Save {}: {error}", path.display()))?;
            }
        }
        (2, view) => {
            let site = view.section.columns[view.selection].hole.site;
            with_state(|state| {
                state.choose_body(Body::Earth);
                state.set_plate_view(false);
                state.center_imagery_site(site.lat, site.lon, 560.0);
                state.selection = Selection::Point(site.lat, site.lon);
                state.rebuild_pack_view();
            });
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn from_atlas() -> Result<(), String> {
    let _pool = Pool::new();
    let options = with_state(|state| {
        let mut options = Vec::new();
        for (p, item) in state.datasets.iter().enumerate() {
            for (l, layer) in item.pack.layers.iter().enumerate() {
                let schema = layer.record_schema.as_deref();
                if !matches!(schema, Some(SCHEMA | INDEX_SCHEMA)) {
                    continue;
                }
                let holes = layer.boreholes()?;
                let Some((start, end)) = holes.first().zip(holes.last()) else {
                    continue;
                };
                let defaults = if schema == Some(INDEX_SCHEMA) {
                    index_endpoints(holes)
                } else {
                    [
                        start.site.lat,
                        start.site.lon,
                        end.site.lat,
                        end.site.lon,
                        1000.0,
                    ]
                };
                options.push((
                    (p, l),
                    format!("{} · {}", layer.title, item.pack.version),
                    defaults,
                ));
            }
        }
        Ok::<_, String>(options)
    })?;
    if options.is_empty() {
        let actions = ["Add the New Jersey boreholes…".into()];
        if choose(
            "Subsurface section",
            "Add the bundled Expedition 313 records to choose a borehole section.",
            &actions,
        )
        .is_some()
            && super::install_iodp313()?
        {
            return from_atlas();
        }
        return Ok(());
    }
    let index = if options.len() == 1 {
        0
    } else {
        let labels = options
            .iter()
            .map(|(_, title, _)| title.clone())
            .collect::<Vec<_>>();
        let Some(index) = choose(
            "Subsurface section",
            "Choose the source borehole layer.",
            &labels,
        ) else {
            return Ok(());
        };
        index
    };
    let ((p, l), _, defaults) = &options[index];
    let Some(fields) = section_fields(
        "Subsurface section endpoints",
        "Choose a section line and maximum distance from it. The chart places each borehole at its projected position.",
        *defaults,
        "Maximum cross-track distance (m)",
    ) else {
        return Ok(());
    };
    let (start, end) = section_coordinates(&fields)?;
    let offset = decimal_field(&fields[4], "maximum cross-track distance")?;
    let section = with_state(|state| {
        let pack = &state.datasets[*p].pack;
        Section::sample(pack, &pack.layers[*l], start, end, offset)
    })?;
    if section.columns.is_empty() {
        return Err(
            "No boreholes fall on this section. Check the endpoints and cross-track limit.".into(),
        );
    }
    show(section)
}

fn index_endpoints(holes: &[Borehole]) -> [f64; 5] {
    let first = holes[0].site;
    let [west, south, east, north] = holes.iter().fold(
        [first.lon, first.lat, first.lon, first.lat],
        |[west, south, east, north], hole| {
            [
                west.min(hole.site.lon),
                south.min(hole.site.lat),
                east.max(hole.site.lon),
                north.max(hole.site.lat),
            ]
        },
    );
    let lat = (south + north) * 0.5;
    let lon = (west + east) * 0.5;
    let height = (north - south) * 111_195.0;
    let width = (east - west) * 111_195.0 * lat.to_radians().cos();
    let pad = 0.0005;
    if width >= height {
        [
            lat,
            (west - pad).max(-180.0),
            lat,
            (east + pad).min(180.0),
            (height + 10.0).max(1000.0),
        ]
    } else {
        [
            (south - pad).max(-90.0),
            lon,
            (north + pad).min(90.0),
            lon,
            (width + 10.0).max(1000.0),
        ]
    }
}
