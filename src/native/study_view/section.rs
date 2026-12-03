use super::{Action, action, measure, section_switch, selected_project, title};
use crate::experiment::locate;
use crate::json::Value;
use crate::native::State;
use crate::native::ffi::{Point, Rect};
use crate::native::ui::{ACCENT, CHROME, LABEL, MUTED, RULE, TEAL, Ui};
use crate::project::study::{rows, text};

pub(super) fn flux_rows(state: &State) -> impl Iterator<Item = &Value> {
    let subject = state
        .study
        .current()
        .filter(|(_, row)| text(row, "kind") == Some("heat-flow"));
    subject.into_iter().flat_map(|(source, _)| {
        rows(&state.study.report, "layers")
            .iter()
            .filter(move |layer| layer.get("source") == Some(source))
            .flat_map(|layer| rows(layer, "records"))
            .filter(|row| text(row, "kind") == Some("heat-flow"))
    })
}

pub(in crate::native) fn draw_section(ui: &mut Ui, state: &State, area: Rect) {
    let p = ui.paint;
    p.fill(area, CHROME);
    section_switch(ui, state, area);
    let plot = Rect::new(
        area.x() + 83.,
        area.y() + 132.,
        area.w() - 129.,
        area.h() - 234.,
    );
    let heading = |name: &str, subtitle: &str| {
        p.title(name, area.x() + 22., area.y() + 21., 22., 0.52, LABEL);
        p.wrap(
            subtitle,
            Rect::new(area.x() + 22., area.y() + 55., area.w() - 44., 52.),
            13.,
            0.,
            MUTED,
        );
    };
    if let Some(simulation) = selected_project(state).and_then(|project| project.get("simulation"))
    {
        heading(
            "Burial section",
            "Prescribed depth below surface · current model frame",
        );
        let frames = rows(simulation, "frames");
        if frames.is_empty() {
            return;
        }
        let last = frames.len() - 1;
        let elapsed = measure(&frames[last], "elapsed_myr")
            .unwrap_or(1.0)
            .max(1e-6);
        let depth = frames
            .iter()
            .filter_map(|row| measure(row, "depth_km"))
            .fold(0., f64::max)
            .ceil()
            .max(1.);
        let position = |row: &Value| Point {
            x: plot.x() + plot.w() * measure(row, "elapsed_myr").unwrap_or(0.) / elapsed,
            y: plot.y() + plot.h() * measure(row, "depth_km").unwrap_or(0.) / depth,
        };
        axes(p, plot, depth, "km", true);
        p.path(frames.iter().map(|row| Some(position(row))), TEAL, 2.3);
        let selected = state.study.frame.min(last);
        let current = &frames[selected];
        for (index, frame) in frames.iter().enumerate() {
            let pt = position(frame);
            let age = measure(frame, "age_ma").unwrap_or_default();
            let level = measure(frame, "depth_km").unwrap_or_default();
            p.circle(
                pt,
                if index == selected { 6. } else { 2.1 },
                if index == selected { ACCENT } else { TEAL },
                None,
            );
            let hit = Rect::new(pt.x - 6., pt.y - 9., 12., 18.);
            ui.control(
                hit,
                &format!("Frame {}, {age:.2} Ma, {level:.2} km", index + 1),
                action(Action::Frame(index)),
            );
        }
        let age = measure(current, "age_ma").unwrap_or_default();
        let level = measure(current, "depth_km").unwrap_or_default();
        let temp = measure(current, "temperature_c").unwrap_or_default();
        p.title(
            &format!(
                "Frame {} of {} · {age:.2} Ma · {level:.2} km · {temp:.1} °C",
                selected + 1,
                frames.len()
            ),
            area.x() + 22.,
            area.bottom() - 67.,
            12.5,
            0.22,
            LABEL,
        );
        let first_age = measure(&frames[0], "age_ma").unwrap_or_default();
        let last_age = measure(&frames[last], "age_ma").unwrap_or_default();
        p.title(
            &format!("{first_age:.2} Ma"),
            plot.x(),
            plot.bottom() + 11.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            &format!("{last_age:.2} Ma"),
            plot.right() - 65.,
            plot.bottom() + 11.,
            11.,
            0.,
            MUTED,
        );
    } else {
        heading(
            "Heat-flow section",
            "Observed sites projected onto a north–south profile. Depth and in-situ conductivity are unreported.",
        );
        let anchor = state.selected_coordinate();
        let scale = state.body.map_radius_m() * 1.0_f64.to_radians() / 1000.0;
        let points = flux_rows(state)
            .filter_map(|row| {
                Some((
                    row,
                    locate(row.get("location")?).ok()?,
                    measure(row, "value")?,
                ))
            })
            .collect::<Vec<_>>();
        let extent = points
            .iter()
            .map(|(_, site, _)| (site.lat - anchor.lat).abs() * scale)
            .fold(1., f64::max)
            * 1.15;
        let maximum = (points
            .iter()
            .map(|(row, _, value)| value + measure(row, "uncertainty").unwrap_or_default())
            .fold(10., f64::max)
            / 10.)
            .ceil()
            * 10.;
        axes(p, plot, maximum, "mW/m²", false);
        for (row, location, value) in points {
            let km = (location.lat - anchor.lat) * scale;
            let x = plot.x() + (km / extent + 1.) * 0.5 * plot.w();
            let y = plot.bottom() - value / maximum * plot.h();
            if let Some(uncertainty) = measure(row, "uncertainty") {
                let error = uncertainty / maximum * plot.h();
                p.line(
                    Point { x, y: y - error },
                    Point { x, y: y + error },
                    ACCENT,
                    1.5,
                );
                for yy in [y - error, y + error] {
                    p.line(
                        Point { x: x - 4., y: yy },
                        Point { x: x + 4., y: yy },
                        ACCENT,
                        1.3,
                    );
                }
            }
            p.circle(Point { x, y }, 4., TEAL, Some(CHROME));
            let id = text(row, "id").unwrap_or("");
            title(
                ui,
                Rect::new((x + 8.).min(plot.right() - 85.), y - 18., 90., 25.),
                id,
                10.5,
                LABEL,
            );
            if let Some(index) = (0..state.study.records.len()).find(|&index| {
                state
                    .study
                    .entry(index)
                    .is_some_and(|(_, record)| record == row)
            }) {
                ui.control(
                    Rect::new(x - 8., y - 9., 16., 18.),
                    &format!("{id}, {value} mW per square metre"),
                    action(Action::Record(index)),
                );
            }
        }
        p.title(
            &format!("{extent:.1} km south"),
            plot.x(),
            plot.bottom() + 12.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            &format!("{extent:.1} km north"),
            plot.right() - 88.,
            plot.bottom() + 12.,
            11.,
            0.,
            MUTED,
        );
        p.title(
            "GFZ / IHFC · bars show reported value uncertainty",
            area.x() + 22.,
            area.bottom() - 62.,
            12.,
            0.25,
            TEAL,
        );
    }
}

fn axes(p: &crate::native::ffi::Painter, plot: Rect, maximum: f64, units: &str, invert: bool) {
    for tick in 0..=4 {
        let fraction = f64::from(tick) / 4.;
        let y = plot.y() + fraction * plot.h();
        p.line(
            Point { x: plot.x(), y },
            Point { x: plot.right(), y },
            RULE,
            1.,
        );
        let value = maximum * if invert { fraction } else { 1. - fraction };
        p.title(
            &format!("{value:.1}"),
            plot.x() - 42.,
            y - 8.,
            10.5,
            0.,
            MUTED,
        );
    }
    p.title(units, plot.x() - 54., plot.y() - 27., 11., 0.25, TEAL);
}
