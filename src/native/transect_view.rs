use super::ffi::{
    Color, NIL, Obj, Painter, Point, Pool, Rect, Sel, Size, allocation, class, font, register,
    release, selector, send, string,
};
use super::geological_time::ribbon;
use super::metamorphic_view::{Action, ModePlot, PHASE_COLORS, mode_plot};
use super::{modal, with_modal};
use crate::experiment::{field, label, number};
use crate::json::Value;
use crate::timescale::{self, Rank};

const WIDTH: f64 = 852.0;
const HEIGHT: f64 = 566.0;
const CHART_WIDTH: f64 = WIDTH - 32.0;
const CHART_HEIGHT: f64 = 332.0;
const BACK: Color = Color::rgb(22, 28, 37);
const PANEL: Color = Color::rgb(32, 41, 52);
const INK: Color = Color::rgb(238, 245, 251);
const MUTED: Color = Color::rgb(175, 192, 206);
const GRID: Color = Color(195, 218, 239, 56);
const FLUID: Color = Color::rgb(108, 202, 225);
const MELT: Color = Color::rgb(252, 180, 125);

struct Frame {
    elapsed: f64,
    age: f64,
    depth: f64,
    temperature: f64,
    pressure: f64,
    retained: f64,
    fluid: f64,
    melt: f64,
    energetics: Option<FrameEnergetics>,
    phases: String,
    status: String,
    waypoint: Option<String>,
}

struct FrameEnergetics {
    cores_g_kg: f64,
    temperature_after_c: f64,
    residual_j_m2: f64,
}

impl Frame {
    fn read(frame: &Value) -> Result<Self, String> {
        let inventory = field(frame, "inventory_after_extraction")?;
        let mass = |key| number(inventory, key).map(|kg| 1000.0 * kg);
        let Value::Array(phases) = field(frame, "phases")? else {
            return Err("The transect needs its equilibrium phases.".into());
        };
        let phases = phases
            .iter()
            .map(|phase| {
                Ok(format!(
                    "{} {:.2} wt%",
                    label(phase, "name")?,
                    number(phase, "wt_percent")?
                ))
            })
            .collect::<Result<Vec<_>, String>>()?
            .join("  ·  ");
        let energetics = frame
            .get("energy")
            .map(|energy| {
                Ok::<_, String>(FrameEnergetics {
                    cores_g_kg: mass("total_sequestered_core_kg")?,
                    temperature_after_c: number(energy, "parcel_temperature_after_source_c")?,
                    residual_j_m2: number(energy, "residual_j_m2")?,
                })
            })
            .transpose()?;
        Ok(Self {
            elapsed: number(frame, "elapsed_myr")?,
            age: number(frame, "age_ma")?,
            depth: number(frame, "depth_km")?,
            temperature: number(frame, "temperature_c")?,
            pressure: number(frame, "pressure_gpa")?,
            retained: mass("total_retained_kg")?,
            fluid: mass("total_extracted_fluid_kg")?,
            melt: mass("total_extracted_melt_kg")?,
            energetics,
            phases,
            status: label(frame, "equilibrium")?.into(),
            waypoint: frame
                .get("waypoint")
                .and_then(Value::text)
                .map(str::to_owned),
        })
    }
}

pub(super) struct View {
    subtitle: String,
    frames: Vec<Frame>,
    modes: ModePlot,
    selected: usize,
    chart: Obj,
    details: Obj,
    slider: Obj,
    pressure: (f64, f64),
    temperature: (f64, f64),
    extracted_max: f64,
}

fn range(frames: &[Frame], key: fn(&Frame) -> f64, min_pad: f64) -> (f64, f64) {
    let (low, high) = frames
        .iter()
        .map(key)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), val| {
            (low.min(val), high.max(val))
        });
    let pad = ((high - low) * 0.08).max(min_pad);
    (low - pad, high + pad)
}

fn time_ribbon() -> Rect {
    Rect::new(16.0, 129.0, CHART_WIDTH - 32.0, 22.0)
}

fn panel(index: usize) -> Rect {
    let width = (CHART_WIDTH - 52.0) / 3.0;
    Rect::new(16.0 + index as f64 * (width + 10.0), 175.0, width, 142.0)
}

fn plot_area(panel: Rect) -> Rect {
    Rect::new(panel.x() + 15.0, panel.y() + 45.0, panel.w() - 30.0, 73.0)
}

impl View {
    fn time_fraction(&self, elapsed: f64) -> f64 {
        let Some((first, last)) = self.frames.first().zip(self.frames.last()) else {
            return 0.0;
        };
        let span = last.elapsed - first.elapsed;
        if span > 0.0 {
            (elapsed - first.elapsed) / span
        } else {
            0.0
        }
    }

    fn pt(&self, plot: Rect, frame: &Frame) -> Point {
        let (t0, t1) = self.temperature;
        let (p0, p1) = self.pressure;
        Point {
            x: plot.x() + plot.w() * (frame.temperature - t0) / (t1 - t0),
            y: plot.bottom() - plot.h() * (frame.pressure - p0) / (p1 - p0),
        }
    }

    fn refresh(&self) -> impl FnOnce() + use<> {
        let f = &self.frames[self.selected];
        let context = timescale::chart().context(f.age);
        let breadcrumb = context
            .iter()
            .filter(|unit| unit.rank != Rank::SuperEon)
            .map(|unit| unit.name.as_str())
            .collect::<Vec<_>>()
            .join(" › ");
        let point = f
            .waypoint
            .as_deref()
            .map_or(String::new(), |name| format!("\n{name}"));
        let intervals = context.last().map_or(String::new(), |unit| {
            format!(
                " · {} to {} Ma",
                unit.older.display(),
                unit.younger.display()
            )
        });
        let mut details = format!(
            "Step {} of {} · {:.2} Ma · {:.2} Myr elapsed · {}{point}\n{breadcrumb}{intervals}\n\n{:.1} °C · {:.4} GPa · {:.2} km depth\nRetained {:.2} g/kg · Cumulative fluid {:.2} g/kg · Cumulative melt {:.2} g/kg after extraction\nPhases before extraction · {}",
            self.selected + 1,
            self.frames.len(),
            f.age,
            f.elapsed,
            f.status,
            f.temperature,
            f.pressure,
            f.depth,
            f.retained,
            f.fluid,
            f.melt,
            f.phases,
        );
        if let Some(energy) = &f.energetics {
            details.push_str(&format!(
                "\n\nSequestered garnet cores {:.2} g/kg · After heat exchange {:.1} °C · Energy residual {:.3e} J/m²",
                energy.cores_g_kg, energy.temperature_after_c, energy.residual_j_m2,
            ));
        }
        let (slider, details_view, chart) = (self.slider, self.details, self.chart);
        let selected = self.selected as f64;
        move || unsafe {
            send!(slider, "setDoubleValue:" => (), selected => f64);
            send!(details_view, "setString:" => (), string(&details) => Obj);
            send!(chart, "setNeedsDisplay:" => (), true => bool);
        }
    }

    fn draw(&self, p: &Painter) {
        let chart = timescale::chart();
        let f = &self.frames[self.selected];
        let Some((first, last)) = self.frames.first().zip(self.frames.last()) else {
            return;
        };
        p.rounded(
            Rect::new(0.0, 0.0, CHART_WIDTH, CHART_HEIGHT),
            10.0,
            BACK,
            None,
        );
        p.title(&self.subtitle, 16.0, 10.0, 19.0, 0.45, INK);
        p.title(
            &format!("Earth time · ICS {}", chart.edition()),
            16.0,
            49.0,
            11.0,
            0.32,
            MUTED,
        );
        let full = Rect::new(16.0, 68.0, CHART_WIDTH - 32.0, 17.0);
        ribbon(p, full, chart.oldest_ma, 0.0, Rank::Eon);
        let global_x = |age: f64| full.right() - full.w() * (age / chart.oldest_ma).clamp(0.0, 1.0);
        let extent = Rect::new(
            global_x(first.age),
            full.y() - 3.0,
            (global_x(last.age) - global_x(first.age)).max(1.0),
            full.h() + 6.0,
        );
        p.rounded(extent, 2.0, Color(10, 17, 24, 55), Some(INK));
        p.title(
            &format!("{} Ma", chart.oldest_ma),
            full.x(),
            89.0,
            10.0,
            0.2,
            MUTED,
        );
        p.title("Present", full.right() - 37.0, 89.0, 10.0, 0.2, MUTED);

        let local = time_ribbon();
        let age_label = chart.context(f.age).last().map_or_else(
            || format!("Modeled age · {:.2} Ma", f.age),
            |period| format!("{:.2} Ma · {}", f.age, period.name),
        );
        p.title(
            "Modeled burial history",
            local.x(),
            109.0,
            11.0,
            0.32,
            MUTED,
        );
        p.centered(
            &age_label,
            Rect::new(local.x(), 105.0, local.w(), 20.0),
            14.5,
            0.55,
            INK,
        );
        ribbon(p, local, first.age, last.age, Rank::Period);
        self.cursor(p, local, f.elapsed);
        p.title(
            &format!("{:.2} Ma", first.age),
            local.x(),
            154.0,
            10.0,
            0.2,
            MUTED,
        );
        p.title(
            &format!("{:.2} Ma", last.age),
            local.right() - 57.0,
            154.0,
            10.0,
            0.2,
            MUTED,
        );

        self.draw_pt(p);
        self.draw_modes(p);
        self.draw_extraction(p);
    }

    fn frame_panel(&self, p: &Painter, index: usize, title: &str, subtitle: &str) -> Rect {
        let panel = panel(index);
        let graph = plot_area(panel);
        p.rounded(panel, 6.0, PANEL, None);
        p.title(title, panel.x() + 12.0, panel.y() + 7.0, 12.0, 0.46, INK);
        p.title(
            subtitle,
            panel.x() + 12.0,
            panel.y() + 24.0,
            10.0,
            0.22,
            MUTED,
        );
        for factor in [0.0, 0.5, 1.0] {
            let y = graph.y() + factor * graph.h();
            p.line(
                Point { x: graph.x(), y },
                Point {
                    x: graph.right(),
                    y,
                },
                GRID,
                1.0,
            );
        }
        graph
    }

    fn cursor(&self, painter: &Painter, graph: Rect, time: f64) {
        let x = graph.x() + graph.w() * self.time_fraction(time);
        painter.line(
            Point {
                x,
                y: graph.y() - 2.0,
            },
            Point {
                x,
                y: graph.bottom() + 2.0,
            },
            BACK,
            4.0,
        );
        painter.line(
            Point {
                x,
                y: graph.y() - 2.0,
            },
            Point {
                x,
                y: graph.bottom() + 2.0,
            },
            INK,
            1.4,
        );
    }

    fn draw_pt(&self, p: &Painter) {
        let frame = &self.frames[self.selected];
        let graph = self.frame_panel(
            p,
            0,
            "Pressure–temperature path",
            &format!("{:.4} GPa · {:.1} °C", frame.pressure, frame.temperature),
        );
        p.path(
            self.frames.iter().map(|frame| Some(self.pt(graph, frame))),
            FLUID,
            2.0,
        );
        p.circle(self.pt(graph, frame), 5.5, MELT, Some(INK));
        p.title(
            "Temperature →",
            graph.x(),
            graph.bottom() + 4.0,
            9.7,
            0.2,
            MUTED,
        );
        p.title(
            "Pressure ↑",
            graph.right() - 56.0,
            graph.bottom() + 4.0,
            9.7,
            0.2,
            MUTED,
        );
    }

    fn draw_modes(&self, p: &Painter) {
        let graph = self.frame_panel(
            p,
            1,
            "Equilibrium phase amounts",
            "wt% of the parcel before extraction",
        );
        let points = &self.modes.points;
        let x = |time| graph.x() + graph.w() * self.time_fraction(time);
        p.clip(graph, || {
            for (step, point) in points.iter().enumerate() {
                let left = step.checked_sub(1).map_or(point.time, |before| {
                    (points[before].time + point.time) * 0.5
                });
                let right = points
                    .get(step + 1)
                    .map_or(point.time, |after| (after.time + point.time) * 0.5);
                let mut y = graph.bottom();
                for (&mass, color) in point.masses.iter().zip(PHASE_COLORS) {
                    let h = mass * graph.h() / 100.0;
                    p.fill(
                        Rect::new(x(left), y - h, x(right) - x(left) + 0.25, h),
                        color,
                    );
                    y -= h;
                }
                if point.boundary {
                    let x = x(point.time);
                    p.line(
                        Point { x, y: graph.y() },
                        Point {
                            x,
                            y: graph.y() + 7.0,
                        },
                        INK,
                        1.5,
                    );
                }
            }
        });
        self.cursor(p, graph, self.frames[self.selected].elapsed);
        p.title("Earlier", graph.x(), graph.bottom() + 4.0, 9.7, 0.2, MUTED);
        p.title(
            "Later",
            graph.right() - 24.0,
            graph.bottom() + 4.0,
            9.7,
            0.2,
            MUTED,
        );
    }

    fn draw_extraction(&self, p: &Painter) {
        let frame = &self.frames[self.selected];
        let graph = self.frame_panel(
            p,
            2,
            "Cumulative extraction",
            "g per initial kg of modeled wet rock",
        );
        let fluid: fn(&Frame) -> f64 = |frame| frame.fluid;
        for (value, color) in [(fluid, FLUID), (|frame| frame.melt, MELT)] {
            let point = |f: &Frame| Point {
                x: graph.x() + graph.w() * self.time_fraction(f.elapsed),
                y: graph.bottom() - graph.h() * value(f) / self.extracted_max,
            };
            p.path(self.frames.iter().map(|f| Some(point(f))), color, 2.1);
            p.circle(point(frame), 4.0, color, Some(INK));
        }
        p.title(
            &format!("Fluid {:.2}", frame.fluid),
            graph.x(),
            graph.bottom() + 4.0,
            10.0,
            0.36,
            FLUID,
        );
        p.title(
            &format!("Melt {:.2}", frame.melt),
            graph.x() + 106.0,
            graph.bottom() + 4.0,
            10.0,
            0.36,
            MELT,
        );
    }

    fn step_at(&self, pointer: Point) -> Option<usize> {
        let pt = plot_area(panel(0));
        let time_plot = [time_ribbon(), plot_area(panel(1)), plot_area(panel(2))]
            .into_iter()
            .find(|rect| rect.contains(pointer));
        if pt.contains(pointer) {
            self.frames
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let distance = |frame| {
                        let point = self.pt(pt, frame);
                        (point.x - pointer.x).powi(2) + (point.y - pointer.y).powi(2)
                    };
                    distance(a).total_cmp(&distance(b))
                })
                .map(|(index, _)| index)
        } else if let Some(plot) = time_plot {
            let fraction = (pointer.x - plot.x()) / plot.w();
            self.frames
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let distance = |f: &Frame| (self.time_fraction(f.elapsed) - fraction).abs();
                    distance(a).total_cmp(&distance(b))
                })
                .map(|(index, _)| index)
        } else {
            None
        }
    }
}

extern "C" fn draw(_: Obj, _: Sel, _: Rect) {
    with_modal(|views| views.transect.read(|view| view.draw(&Painter::current())));
}

extern "C" fn point(view: Obj, _: Sel, event: Obj) {
    let local = unsafe {
        let in_window = send!(event, "locationInWindow" => Point);
        send!(view, "convertPoint:fromView:" => Point, in_window => Point, NIL => Obj)
    };
    let refresh = with_modal(|views| {
        views
            .transect
            .update(|view| {
                view.selected = view.step_at(local)?;
                Some(view.refresh())
            })
            .flatten()
    });
    if let Some(refresh) = refresh {
        refresh();
    }
}

extern "C" fn scrub(_: Obj, _: Sel, sender: Obj) {
    let position = unsafe { send!(sender, "doubleValue" => f64) };
    let refresh = with_modal(|views| {
        views.transect.update(|view| {
            view.selected = (position.round() as usize).min(view.frames.len() - 1);
            view.refresh()
        })
    });
    if let Some(refresh) = refresh {
        refresh();
    }
}

extern "C" fn button(_: Obj, _: Sel, sender: Obj) {
    let tag = unsafe { send!(sender, "tag" => isize) };
    match tag {
        -1 | 1 => {
            let refresh = with_modal(|views| {
                views.transect.update(|view| {
                    view.selected = view
                        .selected
                        .saturating_add_signed(tag)
                        .min(view.frames.len() - 1);
                    view.refresh()
                })
            });
            if let Some(refresh) = refresh {
                refresh();
            }
        }
        tag => modal::stop(tag),
    }
}

pub(super) fn show(
    result: &Value,
    subtitle: &str,
    initial: usize,
) -> Result<(Action, usize), String> {
    let _pool = Pool::new();
    let Value::Array(raw) = field(result, "frames")? else {
        return Err("The transect needs its modeled steps.".into());
    };
    let frames = raw.iter().map(Frame::read).collect::<Result<Vec<_>, _>>()?;
    if frames.len() < 2 {
        return Err("The transect needs at least two modeled steps.".into());
    }
    let site = result
        .get("request")
        .and_then(|request| request.get("site"))
        .is_some();
    let mut view_class = class(c"PalikoiTransectView");
    if view_class.is_null() {
        view_class = register(
            c"PalikoiTransectView",
            class(c"NSView"),
            &[
                (selector("isFlipped\0"), super::yes as *const (), c"B@:"),
                (
                    selector("drawRect:\0"),
                    draw as *const (),
                    c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}",
                ),
                (selector("mouseDown:\0"), point as *const (), c"v@:@"),
                (selector("mouseDragged:\0"), point as *const (), c"v@:@"),
                (selector("scrubTransect:\0"), scrub as *const (), c"v@:@"),
                (
                    selector("pressTransectButton:\0"),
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
    let selected = initial.min(frames.len() - 1);
    let count = frames.len();
    let result = unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        let parent = send!(app, "mainWindow" => Obj);
        let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
            Rect::new(0.0, 0.0, WIDTH, HEIGHT) => Rect, 3usize => usize, 2usize => usize, false => bool);
        send!(window, "setReleasedWhenClosed:" => (), false => bool);
        send!(window, "setTitle:" => (), string("Coupled transect") => Obj);
        let container = send!(window, "contentView" => Obj);
        let chart = send!(allocation(view_class), "initWithFrame:" => Obj,
            Rect::new(16.0, HEIGHT - CHART_HEIGHT - 16.0, CHART_WIDTH, CHART_HEIGHT) => Rect);
        send!(window, "setDelegate:" => (), chart => Obj);

        let controls_y = HEIGHT - CHART_HEIGHT - 54.0;
        let slider = send!(allocation(class(c"NSSlider")), "initWithFrame:" => Obj,
            Rect::new(104.0, controls_y + 1.0, WIDTH - 208.0, 24.0) => Rect);
        send!(slider, "setMinValue:" => (), 0.0 => f64);
        send!(slider, "setMaxValue:" => (), (count - 1) as f64 => f64);
        send!(slider, "setContinuous:" => (), true => bool);
        send!(slider, "setAccessibilityLabel:" => (), string("Modeled transect time step") => Obj);
        send!(slider, "setTarget:" => (), chart => Obj);
        send!(slider, "setAction:" => (), selector("scrubTransect:\0") => Sel);

        let text_rect = Rect::new(16.0, 49.0, CHART_WIDTH, controls_y - 59.0);
        let scroll =
            send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, text_rect => Rect);
        let details = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj,
            Rect::new(0.0, 0.0, text_rect.w(), text_rect.h()) => Rect);
        send!(details, "setEditable:" => (), false => bool);
        send!(details, "setFont:" => (), font(13.0, 0.0) => Obj);
        send!(details, "setTextContainerInset:" => (), Size { width: 8.0, height: 7.0 } => Size);
        send!(details, "setAccessibilityLabel:" => (), string("Selected model step, geological age, and results") => Obj);
        send!(scroll, "setDocumentView:" => (), details => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);

        let add_button = |name, x, y, width, code| {
            let button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string(name) => Obj, chart => Obj, selector("pressTransectButton:\0") => Sel);
            send!(button, "setFrame:" => (), Rect::new(x, y, width, 26.0) => Rect);
            send!(button, "setTag:" => (), code => isize);
            send!(button, "setAccessibilityLabel:" => (), string(name) => Obj);
            send!(container, "addSubview:" => (), button => Obj);
        };
        add_button("Previous", 16.0, controls_y, 80.0, -1);
        add_button("Next", WIDTH - 96.0, controls_y, 80.0, 1);
        if site {
            add_button("Show measured assay on map", 16.0, 12.0, 208.0, 2);
        }
        add_button("Save JSON", WIDTH - 213.0, 12.0, 98.0, 3);
        add_button("Done", WIDTH - 106.0, 12.0, 90.0, 0);
        for view in [chart, slider, scroll] {
            send!(container, "addSubview:" => (), view => Obj);
        }

        let state = View {
            subtitle: subtitle.into(),
            modes: mode_plot(raw, true),
            pressure: range(&frames, |f| f.pressure, 0.01),
            temperature: range(&frames, |f| f.temperature, 2.0),
            extracted_max: frames
                .iter()
                .map(|f| f.fluid.max(f.melt))
                .fold(1.0, f64::max)
                * 1.07,
            frames,
            selected,
            chart,
            details,
            slider,
        };
        state.refresh()();
        let outcome = with_modal(|views| {
            views.transect.present(state, || {
                send!(window, "center" => ());
                send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
                send!(window, "makeFirstResponder:" => bool, slider => Obj);
                send!(app, "runModalForWindow:" => isize, window => Obj)
            })
        });
        send!(window, "orderOut:" => (), NIL => Obj);
        send!(window, "setDelegate:" => (), NIL => Obj);
        if !parent.is_null() {
            send!(parent, "makeKeyAndOrderFront:" => (), NIL => Obj);
        }
        for object in [details, scroll, slider, chart, window] {
            release(object);
        }
        let (response, state) = outcome?;
        let action = match response {
            2 => Action::Site,
            3 => Action::Save,
            _ => Action::Done,
        };
        (action, state.selected)
    };
    Ok(result)
}
