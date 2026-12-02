use super::ffi::{
    Color, NIL, Obj, Painter, Point, Pool, Rect, Sel, allocation, class, register, release,
    rust_string, selector, send, string,
};
use super::{Selection, alert, choose, panel_path, with_state};
use crate::experiment::Coordinate;
use crate::packs::profile::{Profile, elevation_grid};
use std::cell::RefCell;
use std::io::Write;

const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 250.0;
const INK: Color = Color::rgb(231, 242, 252);
const MUTED: Color = Color::rgb(173, 195, 214);
const MEASURED: Color = Color::rgb(91, 197, 180);
const NODATA: Color = Color::rgb(226, 157, 120);
const OUTSIDE: Color = Color::rgb(86, 105, 123);

thread_local! {
    static PROFILE: RefCell<Option<Profile>> = const { RefCell::new(None) };
}

fn draw_profile(p: &Painter, profile: &Profile) {
    let background = Color::rgb(24, 33, 43);
    p.rounded(Rect::new(0.0, 0.0, WIDTH, HEIGHT), 8.0, background, None);
    let graph = Rect::new(69.0, 37.0, WIDTH - 92.0, 134.0);
    let length = profile
        .samples
        .last()
        .expect("profile endpoints")
        .distance_m;
    let x = |distance: f64| graph.x() + graph.w() * distance / length;
    p.title("Elevation (m)", 17.0, 10.0, 12.0, 0.43, INK);
    let mut elevations = profile.samples.iter().filter_map(|row| row.elevation_m());
    if let Some(first) = elevations.next() {
        let (low, high) =
            elevations.fold((first, first), |(low, high), m| (low.min(m), high.max(m)));
        let padding = ((high - low) * 0.1).max(0.5);
        let (low, high) = (low - padding, high + padding);
        let y = |elevation: f64| graph.bottom() - graph.h() * (elevation - low) / (high - low);
        for altitude in [high, (low + high) / 2.0, low] {
            let y = y(altitude);
            p.line(
                Point { x: graph.x(), y },
                Point {
                    x: graph.right(),
                    y,
                },
                Color(170, 197, 224, 72),
                0.8,
            );
            p.centered(
                &format!("{altitude:.1}"),
                Rect::new(8.0, y - 8.0, 57.0, 15.0),
                10.0,
                0.2,
                MUTED,
            );
        }
        p.path(
            profile.samples.iter().map(|row| {
                row.elevation_m().map(|m| Point {
                    x: x(row.distance_m),
                    y: y(m),
                })
            }),
            MEASURED,
            1.75,
        );
        for (index, row) in profile.samples.iter().enumerate() {
            if let Some(m) = row.elevation_m()
                && (index == 0 || profile.samples[index - 1].elevation_m().is_none())
            {
                p.circle(
                    Point {
                        x: x(row.distance_m),
                        y: y(m),
                    },
                    2.25,
                    MEASURED,
                    None,
                );
            }
        }
    } else {
        p.centered(
            "No elevation samples along this section",
            graph,
            14.0,
            0.35,
            MUTED,
        );
    }

    let spacing = length / (profile.samples.len() - 1) as f64;
    let band = Rect::new(graph.x(), graph.bottom() + 12.0, graph.w(), 9.0);
    for row in &profile.samples {
        let low = x((row.distance_m - spacing * 0.5).max(0.0));
        let high = x((row.distance_m + spacing * 0.5).min(length));
        let color = match &row.cell {
            Some(cell) if cell.value.is_some() => MEASURED,
            Some(_) => NODATA,
            None => OUTSIDE,
        };
        p.fill(Rect::new(low, band.y(), high - low, band.h()), color);
    }
    p.title("0", graph.x(), band.bottom() + 3.0, 10.0, 0.2, MUTED);
    let distance = if length > 1000.0 {
        format!("{:.2} km", length / 1000.0)
    } else {
        format!("{length:.1} m")
    };
    p.centered(
        &distance,
        Rect::new(graph.right() - 68., band.bottom() + 3., 68., 14.),
        10.0,
        0.2,
        MUTED,
    );
    for (index, (title, color)) in [
        ("Observed", MEASURED),
        ("No data in cell", NODATA),
        ("Outside grid", OUTSIDE),
    ]
    .into_iter()
    .enumerate()
    {
        let x = graph.x() + index as f64 * 163.0;
        p.fill(Rect::new(x, 222.0, 9.0, 9.0), color);
        p.title(title, x + 14.0, 218.0, 11.0, 0.2, INK);
    }
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    PROFILE.with_borrow(|profile| {
        if let Some(profile) = profile {
            draw_profile(&Painter::current(), profile);
        }
    });
}

fn end(code: isize) {
    unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        send!(app, "stopModalWithCode:" => (), code => isize);
    }
}

extern "C" fn button(_: Obj, _: Sel, sender: Obj) {
    end(unsafe { send!(sender, "tag" => isize) });
}

extern "C" fn close(_: Obj, _: Sel, _: Obj) -> bool {
    end(0);
    false
}

fn endpoints(start: Coordinate) -> Result<Option<(Coordinate, Coordinate, usize)>, String> {
    let next_lon = (start.lon + 0.04 + 180.0).rem_euclid(360.0) - 180.0;
    let Some(values) = section_fields(
        "Terrain section endpoints",
        "Sample the selected grid along the shorter great-circle arc between the two coordinates.",
        [start.lat, start.lon, start.lat, next_lon, 161.0],
        "Samples including endpoints",
    ) else {
        return Ok(None);
    };
    let (start, end) = section_coordinates(&values)?;
    let count = values[4]
        .trim()
        .parse::<usize>()
        .map_err(|_| "Enter a whole-number sample count.")?;
    Ok(Some((start, end, count)))
}

const COORDINATE_NAMES: [&str; 4] = [
    "Start latitude (°)",
    "Start longitude east (°)",
    "End latitude (°)",
    "End longitude east (°)",
];

pub(super) fn section_fields(
    title: &str,
    message: &str,
    defaults: [f64; 5],
    fifth_field: &str,
) -> Option<[String; 5]> {
    let [a, b, c, d] = COORDINATE_NAMES;
    let names = [a, b, c, d, fifth_field];
    unsafe {
        let dialog = alert(title, message);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Show section") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let container = send!(allocation(class(c"NSView")), "initWithFrame:" => Obj, Rect::new(0., 0., 390., 166.) => Rect);
        let fields = std::array::from_fn::<_, 5, _>(|index| {
            let y = 137.0 - index as f64 * 32.0;
            let title = names[index];
            let label =
                send!(class(c"NSTextField"), "labelWithString:" => Obj, string(title) => Obj);
            send!(label, "setFrame:" => (), Rect::new(0., y, 212., 22.) => Rect);
            let input = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(225., y, 155., 23.) => Rect);
            let default = if index == 4 {
                defaults[index].to_string()
            } else {
                format!("{:.6}", defaults[index])
            };
            send!(input, "setStringValue:" => (), string(&default) => Obj);
            send!(input, "setAccessibilityLabel:" => (), string(title) => Obj);
            send!(container, "addSubview:" => (), label => Obj);
            send!(container, "addSubview:" => (), input => Obj);
            input
        });
        send!(dialog, "setAccessoryView:" => (), container => Obj);
        let response = send!(dialog, "runModal" => isize);
        let values = (response == 1000)
            .then(|| fields.map(|input| rust_string(send!(input, "stringValue" => Obj))));
        for field in fields {
            release(field);
        }
        release(container);
        release(dialog);
        values
    }
}

pub(super) fn decimal_field(raw: &str, title: &str) -> Result<f64, String> {
    // Ungrouped coordinates accept either decimal separator.
    raw.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("Enter an ungrouped decimal number for {title}."))
}

pub(super) fn section_coordinates(
    values: &[String; 5],
) -> Result<(Coordinate, Coordinate), String> {
    let coordinate = |index: usize| -> Result<Coordinate, String> {
        Ok(Coordinate {
            lat: decimal_field(values[index].as_str(), COORDINATE_NAMES[index])?,
            lon: decimal_field(values[index + 1].as_str(), COORDINATE_NAMES[index + 1])?,
        })
    };
    Ok((coordinate(0)?, coordinate(2)?))
}

fn show(profile: Profile) -> Result<(), String> {
    let mut chart_class = class(c"PalikoiTerrainSection");
    if chart_class.is_null() {
        chart_class = register(
            c"PalikoiTerrainSection",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), super::yes as *const (), c"B@:"),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
                (
                    selector("pressTerrainButton:\0"),
                    button as *const (),
                    c"v@:@",
                ),
                (
                    selector("windowShouldClose:\0"),
                    close as *const (),
                    c"B@:@",
                ),
            ],
        );
    }
    let (observed, missing, outside) = profile.coverage();
    let summary = format!(
        "{} · {}\nVertical datum · {}\n{observed} observed · {missing} missing in grid · {outside} outside grid",
        profile.title, profile.scale, profile.datum
    );
    PROFILE.with_borrow_mut(|state| *state = Some(profile));
    let save = unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        let parent = send!(app, "mainWindow" => Obj);
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            Rect::new(0.0, 0.0, WIDTH + 32.0, HEIGHT + 136.0) => Rect, 3usize => usize, 2usize => usize, false => bool);
        send!(window, "setReleasedWhenClosed:" => (), false => bool);
        send!(window, "setTitle:" => (), string("Terrain section") => Obj);
        let container = send!(window, "contentView" => Obj);
        let label = send!(class(c"NSTextField"), "wrappingLabelWithString:" => Obj, string(&summary) => Obj);
        send!(label, "setFrame:" => (), Rect::new(16., HEIGHT + 64., WIDTH, 60.) => Rect);
        let chart = send!(allocation(chart_class), "initWithFrame:" => Obj, Rect::new(16.0, 52.0, WIDTH, HEIGHT) => Rect);
        send!(window, "setDelegate:" => (), chart => Obj);
        for (title, x, tag) in [
            ("Save CSV…", WIDTH - 188.0, 1isize),
            ("Done", WIDTH - 82.0, 0),
        ] {
            let control = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string(title) => Obj, chart => Obj, selector("pressTerrainButton:\0") => Sel);
            send!(control, "setFrame:" => (), Rect::new(x, 14., 98., 27.) => Rect);
            send!(control, "setTag:" => (), tag => isize);
            send!(container, "addSubview:" => (), control => Obj);
        }
        send!(container, "addSubview:" => (), label => Obj);
        send!(container, "addSubview:" => (), chart => Obj);
        send!(window, "center" => ());
        send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
        let response = send!(app, "runModalForWindow:" => isize, window => Obj);
        send!(window, "orderOut:" => (), NIL => Obj);
        send!(window, "setDelegate:" => (), NIL => Obj);
        if !parent.is_null() {
            send!(parent, "makeKeyAndOrderFront:" => (), NIL => Obj);
        }
        release(chart);
        release(window);
        response == 1
    };
    let profile = PROFILE
        .with_borrow_mut(Option::take)
        .expect("shown terrain profile");
    if save {
        let panel = unsafe {
            let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
            send!(panel, "setNameFieldStringValue:" => (), string("terrain-section.csv") => Obj);
            panel
        };
        if let Some(path) = panel_path(panel) {
            crate::export::atomic_write(&path, |writer| writer.write_all(profile.csv().as_bytes()))
                .map_err(|error| format!("Save {}: {error}", path.display()))?;
        }
    }
    Ok(())
}

pub(super) fn from_atlas() -> Result<(), String> {
    let _pool = Pool::new();
    let (start, options, names) = with_state(|state| {
        let (lat, lon) = match state.selection {
            Selection::Point(lat, lon) => (lat, lon),
            Selection::Date(date) => (date.site.lat, date.site.lon),
            Selection::Note(index) => {
                let note = &crate::data::FIELD_NOTES[index];
                (note.latitude, note.longitude)
            }
            Selection::Site(_) => state
                .selection_site()
                .map_or((state.camera.latitude, state.camera.longitude), |site| {
                    (site.latitude, site.longitude)
                }),
        };
        let mut layers = Vec::new();
        let mut names = Vec::new();
        for (p, installed) in state
            .datasets
            .iter()
            .enumerate()
            .filter(|(_, item)| item.pack.body == state.body)
        {
            for (l, layer) in installed.pack.layers.iter().enumerate() {
                if elevation_grid(&installed.pack, layer).is_some() {
                    layers.push((p, l));
                    names.push(format!("{} · {}", layer.title, layer.scale));
                }
            }
        }
        (Coordinate { lat, lon }, layers, names)
    });
    if options.is_empty() {
        return Err("Add a numerical elevation pack for this body through Data sources. The catalog includes Earth, Apollo 15 and Gale terrain packs.".into());
    }
    let Some(index) = choose(
        "Terrain section",
        "Choose the source elevation grid for this section.",
        &names,
    ) else {
        return Ok(());
    };
    let Some((start, finish, count)) = endpoints(start)? else {
        return Ok(());
    };
    let profile = with_state(|state| {
        let (p, l) = options[index];
        let pack = &state.datasets[p].pack;
        Profile::sample(pack, &pack.layers[l], start, finish, count)
    })?;
    show(profile)
}
