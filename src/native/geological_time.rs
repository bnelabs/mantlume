use super::ffi::{Color, Painter, Point, Rect};
use crate::packs::geochronology::DatedSample;
use crate::timescale::{self, Rank};

pub(super) fn ribbon(painter: &Painter, rect: Rect, left_age: f64, right_age: f64, rank: Rank) {
    if left_age == right_age {
        return;
    }
    let oldest = left_age.max(right_age);
    let youngest = left_age.min(right_age);
    let x = |age| rect.x() + rect.w() * (age - left_age) / (right_age - left_age);
    painter.rounded(rect, 3.0, Color::rgb(40, 46, 56), None);
    painter.clip(rect, || {
        for unit in timescale::chart()
            .units
            .iter()
            .filter(|unit| unit.rank == rank)
        {
            let older = unit.older.age_ma.min(oldest);
            let younger = unit.younger.age_ma.max(youngest);
            if older <= younger {
                continue;
            }
            let a = x(older);
            let b = x(younger);
            let fill = Rect::new(a.min(b), rect.y(), (a - b).abs(), rect.h());
            let [r, g, b] = unit.rgb;
            painter.fill(fill, Color::rgb(r, g, b));
            let text =
                if 0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b) > 128.0 {
                    Color::rgb(20, 26, 33)
                } else {
                    Color::rgb(251, 251, 251)
                };
            if fill.w() >= 10.0 + 5.8 * unit.name.len() as f64 {
                painter.centered(&unit.name, fill, 10.5, 0.44, text);
            }
        }
        for unit in timescale::chart()
            .units
            .iter()
            .filter(|unit| unit.rank == rank)
        {
            let edge = &unit.older;
            if let Some(margin) = edge.margin_ma {
                let a = x(edge.age_ma - margin);
                let b = x(edge.age_ma + margin);
                painter.fill(
                    Rect::new(a.min(b), rect.y(), (a - b).abs(), rect.h()),
                    Color(26, 26, 29, 70),
                );
            } else if edge.approximate && (youngest..oldest).contains(&edge.age_ma) {
                let x = x(edge.age_ma);
                for y in [rect.y() + 2.0, rect.y() + 8.0, rect.y() + 14.0] {
                    painter.line(
                        Point { x, y },
                        Point { x, y: y + 3.0 },
                        Color::rgb(35, 29, 34),
                        1.0,
                    );
                }
            }
        }
    });
}

pub(super) fn specimen(painter: &Painter, rect: Rect, sample: &DatedSample) {
    let chart = timescale::chart();
    let ink = Color::rgb(230, 238, 244);
    let soft = Color::rgb(156, 179, 199);
    let amber = Color::rgb(255, 201, 126);
    let age = sample.age_ma;
    let error = sample.error_ma.unwrap_or(0.0);
    let span = (3.0 * error).max(0.02);
    let older = (age + span).min(chart.oldest_ma);
    let younger = (age - span).max(0.0);
    let upper = (age + error).min(chart.oldest_ma);
    let lower = (age - error).max(0.0);
    let track = Rect::new(rect.x() + 12.0, rect.y() + 46.0, rect.w() - 24.0, 14.0);
    let position = |time| track.x() + track.w() * (older - time) / (older - younger);
    painter.rounded(
        rect,
        7.0,
        Color::rgb(20, 31, 43),
        Some(Color::rgb(52, 71, 91)),
    );
    painter.title(
        &format!("{} · {}", sample.sample_id, sample.age_label()),
        track.x(),
        rect.y() + 7.0,
        13.0,
        0.35,
        amber,
    );
    painter.title(
        &format!("ICS {}", chart.edition()),
        rect.right() - 75.0,
        rect.y() + 10.0,
        9.5,
        0.2,
        soft,
    );
    let y = rect.y() + 36.0;
    if sample.error_ma.is_some() {
        let a = position(upper);
        let b = position(lower);
        painter.line(Point { x: a, y }, Point { x: b, y }, amber, 1.5);
        for x in [a, b] {
            painter.line(Point { x, y: y - 3.0 }, Point { x, y: y + 3.0 }, amber, 1.5);
        }
    }
    painter.circle(
        Point {
            x: position(age),
            y,
        },
        3.0,
        ink,
        None,
    );
    ribbon(painter, track, older, younger, Rank::Epoch);
    ribbon(
        painter,
        Rect::new(track.x(), track.bottom() + 2.0, track.w(), track.h()),
        older,
        younger,
        Rank::Age,
    );
    let earlier = chart.context(upper);
    let later = chart.context(lower);
    let boundary = match (earlier.last(), later.last()) {
        (Some(a), Some(b)) if a.name != b.name => {
            Some(format!("2σ spans {} to {}", a.name, b.name))
        }
        _ => None,
    };
    let y = rect.y() + 81.0;
    painter.title(&format!("{older:.3} Ma"), track.x(), y, 9.5, 0.0, soft);
    painter.title(
        &format!("{younger:.3} Ma"),
        track.right() - 47.0,
        y,
        9.5,
        0.0,
        soft,
    );
    if let Some(boundary) = boundary {
        painter.centered(
            &boundary,
            Rect::new(track.x() + 48.0, y, track.w() - 96.0, 12.0),
            9.5,
            0.0,
            ink,
        );
    }
}

pub(super) fn source_range(p: &Painter, rect: Rect, older: f64, younger: f64) {
    let chart = timescale::chart();
    let ink = Color::rgb(230, 238, 244);
    let amber = Color::rgb(255, 201, 126);
    let margin = ((older - younger) * 0.25).max(0.05);
    let first = (older + margin).min(chart.oldest_ma);
    let last = (younger - margin).max(0.0);
    let track = Rect::new(rect.x() + 12.0, rect.y() + 44.0, rect.w() - 24.0, 14.0);
    let x = |age| track.x() + track.w() * (first - age) / (first - last);
    p.rounded(
        rect,
        7.0,
        Color::rgb(20, 31, 43),
        Some(Color::rgb(52, 71, 91)),
    );
    p.title(
        &format!("{older}–{younger} Ma · source age bounds"),
        track.x(),
        rect.y() + 8.0,
        12.0,
        0.35,
        amber,
    );
    let middle = rect.y() + 33.0;
    p.line(
        Point {
            x: x(older),
            y: middle,
        },
        Point {
            x: x(younger),
            y: middle,
        },
        amber,
        1.5,
    );
    for age in [older, younger] {
        p.line(
            Point {
                x: x(age),
                y: middle - 3.0,
            },
            Point {
                x: x(age),
                y: middle + 3.0,
            },
            amber,
            1.5,
        );
    }
    ribbon(p, track, first, last, Rank::Period);
    ribbon(
        p,
        Rect::new(track.x(), track.bottom() + 2.0, track.w(), track.h()),
        first,
        last,
        Rank::Age,
    );
    p.centered(
        &format!("ICS {}", chart.edition()),
        Rect::new(track.x(), track.bottom() + 18.0, track.w(), 13.0),
        9.5,
        0.2,
        ink,
    );
}
