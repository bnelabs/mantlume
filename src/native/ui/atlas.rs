use super::atlas_panels::{inspector, layers};
use super::{ACCENT, CHROME, LABEL, Layout, PLATE_STYLES, QUIET, RULE, TEAL, Ui, slider};
use crate::data::{Body, FIELD_NOTES};
use crate::geometry::Vec3;
use crate::json::Value;
use crate::native::ffi::{Color, Painter, Point, Rect};
use crate::native::scene::Projection;
use crate::native::{Action, Layer, PlateBoundary, Selection, State, Theme, pack_view, study_view};
use crate::packs::Dataset;

pub(super) fn draw(ui: &mut Ui, state: &mut State, layout: &Layout) {
    if state.study.open {
        study_view::refresh(state);
        if state.study.section {
            study_view::draw_section(ui, state, layout.middle);
            study_view::panes(ui, state, layout);
            return;
        }
    }
    state.update_plate_frame();
    if let Some(image) = state.atlas_image(layout.middle) {
        ui.paint.raster(image, layout.middle);
    }
    let p = ui.paint;
    let map = state.atlas_projection(layout.middle);
    let mut note_hits = Vec::new();
    p.clip(layout.middle, || {
        if !state.plate_view {
            let dragging = state.drag.is_some_and(|drag| drag.moved);
            for layer in state.active_layers() {
                if let Ok(Dataset::Vector(vector)) = layer.dataset() {
                    pack_view::draw(p, map, state.camera, layout.middle, vector, dragging);
                }
            }
        }
        if state.uses_local_site_map() {
            site_graticule(p, map, state.camera, layout.middle);
        } else if state.layer(Layer::Grid) {
            let grid = Color(165, 194, 225, 94);
            for latitude in (-60..=60).step_by(30) {
                p.path(
                    (-180..=180).step_by(3).map(|longitude| {
                        map.project(Vec3::from_geo(f64::from(latitude), f64::from(longitude)))
                    }),
                    grid,
                    0.7,
                );
            }
            for longitude in (-180..180).step_by(30) {
                p.path(
                    (-90..=90).step_by(2).map(|latitude| {
                        map.project(Vec3::from_geo(f64::from(latitude), f64::from(longitude)))
                    }),
                    grid,
                    0.7,
                );
            }
        }
        if state.body == Body::Earth && state.layer(Layer::Boundaries) && !state.plate_view {
            for line in &state.boundaries {
                p.path(
                    line.iter().map(|&v| map.project(v)),
                    Color(239, 152, 123, 215),
                    1.13,
                );
            }
        }
        if state.body == Body::Moon && state.layer(Layer::Structures) {
            for line in &state.lunar_structures {
                p.path(
                    line.iter().map(|&v| map.project(v)),
                    Color(149, 222, 214, 178),
                    0.85,
                );
            }
        }
        if state.body == Body::Earth && state.layer(Layer::Earthquakes) && !state.plate_view {
            for quake in &state.earthquakes {
                if let Some(position) = map.project(quake.position)
                    && layout.middle.contains(position)
                {
                    p.circle(
                        position,
                        0.8 + (quake.magnitude - 5.).max(0.) * 0.72,
                        Color(240, 201, 126, 168),
                        None,
                    );
                }
            }
        }
        if !state.plate_view {
            for (_, site, position) in state.catalog_points(layout.middle) {
                let radius = if site.user { 2.8 } else { 1.3 };
                p.circle(
                    position,
                    radius,
                    if site.user {
                        TEAL
                    } else {
                        Color(213, 225, 233, 144)
                    },
                    None,
                );
            }
            if state.layer(Layer::Notes) {
                for (index, note) in FIELD_NOTES
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.body == state.body)
                {
                    if let Some(position) =
                        map.project(Vec3::from_geo(note.latitude, note.longitude))
                        && layout.middle.contains(position)
                    {
                        p.circle(position, 4.2, CHROME, Some(ACCENT));
                        p.circle(position, 1.4, ACCENT, None);
                        note_hits.push((
                            Rect::new(position.x - 7., position.y - 7., 14., 14.),
                            Action::Note(index),
                        ));
                    }
                }
            }
            let selected = match state.selection {
                Selection::Site(_) => state
                    .selection_site()
                    .map(|site| (site.point(), Some(site.name.as_str()))),
                Selection::Note(index) => {
                    let n = &FIELD_NOTES[index];
                    Some((Vec3::from_geo(n.latitude, n.longitude), Some(n.title)))
                }
                Selection::Point(lat, lon) => Some((
                    Vec3::from_geo(lat, lon),
                    (state.study.open)
                        .then(|| study_view::map_label(state))
                        .flatten()
                        .or_else(|| {
                            state
                                .selected_date()
                                .map(|(_, sample)| sample.sample_id.as_str())
                        }),
                )),
                Selection::Date(date) => Some((
                    Vec3::from_geo(date.site.lat, date.site.lon),
                    state
                        .selected_date()
                        .map(|(_, sample)| sample.sample_id.as_str()),
                )),
            };
            if let Some((v, name)) = selected
                && let Some(position) = map.project(v)
                && layout.middle.contains(position)
            {
                p.circle(position, 7.2, Color(23, 32, 43, 190), Some(ACCENT));
                p.circle(position, 2.3, ACCENT, None);
                if let Some(name) = name {
                    let label_w = (name.chars().count() as f64 * 6.8 + 25.).clamp(54., 212.);
                    let x = (position.x + 11.).min(layout.middle.right() - label_w - 7.);
                    let rect = Rect::new(x, position.y - 13., label_w, 26.);
                    p.rounded(
                        rect,
                        5.,
                        Color(19, 28, 40, 235),
                        Some(Color(148, 102, 81, 183)),
                    );
                    p.clip(rect, || p.centered(name, rect, 12., 0.25, LABEL));
                }
            }
        } else if let Some(frame) = &state.plate_frame {
            if let Ok(snapshot) = &frame.snapshot {
                for (category, _, color, width) in PLATE_STYLES {
                    if !state.plate_boundaries[category as usize] {
                        continue;
                    }
                    for segment in snapshot.segments.iter().filter(|segment| {
                        PlateBoundary::from_feature(&segment.feature_type) == category
                    }) {
                        let start = std::iter::once(map.project(segment.points[0]));
                        let arcs = segment.points.windows(2).flat_map(|points| {
                            let (a, b) = (points[0], points[1]);
                            let steps =
                                ((a - b).norm() * map.radius / 14.0).ceil().clamp(1.0, 90.0) as u32;
                            (1..=steps).map(move |i| {
                                let point = if i == steps {
                                    b
                                } else {
                                    crate::geometry::slerp(a, b, f64::from(i) / f64::from(steps))
                                };
                                map.project(point)
                            })
                        });
                        p.path(start.chain(arcs), color, width);
                    }
                }
            }
        } else {
            for track in &state.tracks {
                let segments = (0..=60).map(|i| map.project(track.at(f64::from(i) * 2.)));
                p.path(segments, Color(121, 215, 200, 188), 1.7);
                if let Some(position) = map.project(track.at(state.plate_age)) {
                    p.circle(position, 6., CHROME, Some(TEAL));
                    p.circle(position, 2.4, TEAL, None);
                    p.title(
                        &track.name,
                        position.x + 12.,
                        position.y - 8.,
                        13.,
                        0.4,
                        LABEL,
                    );
                }
            }
        }
    });
    for (rect, action) in note_hits {
        ui.click(rect, action);
    }
    if state.study.open {
        study_view::map_tools(ui, state, layout.middle);
        study_view::panes(ui, state, layout);
        return;
    }
    let records = if state.plate_view || state.selected_study().is_some() {
        Vec::new()
    } else {
        crate::native::discipline_view::records(state)
    };
    atlas_tools(ui, state, layout.middle, &records);
    layers(ui, state, layout.left);
    inspector(ui, state, layout.right, &records);
}

fn atlas_tools(ui: &mut Ui, state: &State, middle: Rect, records: &[Value]) {
    let p = ui.paint;
    let x = middle.x() + 19.;
    let y = middle.y() + 18.;
    let imagery = state
        .online_imagery
        .frame
        .as_ref()
        .filter(|_| state.uses_online_imagery());
    if imagery.is_some() || state.uses_local_site_map() {
        let panel = Rect::new(x - 8.0, y - 5.0, (middle.w() - 210.0).min(382.0), 75.0);
        p.rounded(panel, 5.0, Color(21, 30, 43, 234), Some(RULE));
    }
    p.title(state.body.name(), x, y, 15., 0.3, LABEL);
    let overview_credit = match (
        state.plate_view && state.plate_model().is_some(),
        state.theme,
    ) {
        (true, _) => "Reconstructed plate boundaries",
        (false, Theme::Imagery) => state.surface_credit(),
        (false, Theme::Relief) => "NASA / GEBCO · land elevation display",
        (false, Theme::Bathymetry) => "NASA / GEBCO · seafloor depth display",
        (false, Theme::Geology) => state.body.geologic_credit(),
        (false, Theme::Macrostrat) => "Macrostrat · geologic map tiles",
        (false, Theme::Aster(_)) => "Australian ASTER · spectral indicators",
        (false, Theme::User) => "Locally imported imagery",
        (false, Theme::Blank) => "Reference sphere",
    };
    if let Some(imagery) = imagery {
        let source = imagery.provider();
        let credit = Rect::new(x - 3.0, y + 19.0, (middle.w() - 204.0).min(373.0), 22.0);
        ui.link(credit, source.name(), Action::Source(source.source()));
        let attribution = match source {
            crate::native::atlas_imagery::Provider::Macrostrat => format!(
                "{} · {:.2} m/tile pixel here",
                source.credit(),
                imagery.web_mercator_sampling_m(state.camera.latitude)
            ),
            crate::native::atlas_imagery::Provider::Aster(product) => format!(
                "GA / CSIRO · {} m input bands · 1″ product grid",
                product.band_sampling_m()
            ),
            _ if imagery.partial() => format!("{} · partial tile coverage", source.credit()),
            _ => source.credit().to_owned(),
        };
        p.wrap(
            &attribution,
            Rect::new(x, y + 43.0, credit.w() - 12.0, 26.0),
            10.5,
            0.0,
            LABEL,
        );
    } else {
        let background = if state.uses_local_site_map() {
            "Local map · coordinates and installed layers"
        } else {
            overview_credit
        };
        p.title(background, x, y + 24.0, 11.5, 0.0, QUIET);
        if state.theme == Theme::Imagery && state.surface_unavailable() {
            ui.link(
                Rect::new(x - 3.0, y + 39.0, (middle.w() - 210.0).min(232.0), 23.0),
                "Set up local reference imagery ↗",
                Action::Source(crate::reference_data::SETUP_URL),
            );
        } else if state.uses_local_site_map()
            || (state.uses_online_imagery() && state.online_imagery.wants_detail())
        {
            let label = if state.online_imagery.loading() {
                "Loading higher-resolution imagery…"
            } else if !state.online_imagery.enabled {
                "Online imagery off"
            } else if state.uses_local_site_map() {
                "Imagery unavailable at this location"
            } else {
                "Using bundled imagery"
            };
            p.title(label, x, y + 44.0, 11.0, 0.0, LABEL);
        }
    }
    if state.uses_online_imagery() {
        let enabled = state.online_imagery.enabled;
        ui.button(
            Rect::new(middle.right() - 208.0, y + 3.0, 135.0, 29.0),
            if enabled {
                "Online imagery"
            } else {
                "Offline imagery"
            },
            Action::OnlineImagery,
            enabled,
        );
        if state.camera.zoom >= 4.0 {
            atlas_scale(p, state, middle);
        }
    }
    let center = Point {
        x: middle.right() - 37.,
        y: y + 19.,
    };
    p.circle(center, 16., CHROME, Some(RULE));
    p.centered(
        "N",
        Rect::new(center.x - 11., center.y - 12., 22., 24.),
        11.,
        0.3,
        ACCENT,
    );
    let right = middle.right() - 48.;
    for (index, (label, action)) in [
        ("+", Action::Zoom(1.27)),
        ("−", Action::Zoom(1. / 1.27)),
        ("↺", Action::Reset),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(
            Rect::new(right, middle.bottom() - 131. + index as f64 * 34., 30., 30.),
            label,
            action,
            false,
        );
    }
    if state.plate_view {
        let box_w = (middle.w() - 89.).max(250.);
        let box_rect = Rect::new(x, middle.bottom() - 109., box_w, 84.);
        p.rounded(box_rect, 7., CHROME, Some(RULE));
        let label = if state.plate_playback {
            "Pause"
        } else {
            "Play"
        };
        ui.button(
            Rect::new(x + 10., box_rect.y() + 10., 52., 26.),
            label,
            Action::PlatePlay,
            state.plate_playback,
        );
        let age = state.plate_display_age();
        let (first, last) = state.plate_limits();
        let chart = crate::timescale::chart();
        let epoch = chart.context(age).last().map(|unit| unit.name.as_str());
        let age_label = if state.plate_model().is_some() {
            format!("{age:.0} Ma")
        } else {
            format!("{age:.1} Ma")
        };
        let title = Rect::new(x + 69., box_rect.y() + 10., 79., 26.);
        ui.button(title, &age_label, Action::PlateAge, false);
        if let Some(name) = epoch {
            let period = Rect::new(
                title.right() + 10.,
                title.y() + 3.,
                (box_w - 244.).max(0.0),
                23.,
            );
            p.clip(period, || {
                p.title(name, period.x(), period.y(), 13., 0.43, TEAL)
            });
        }
        p.title(
            &format!("ICS {}", chart.edition()),
            box_rect.right() - 78.,
            title.y() + 2.,
            9.5,
            0.18,
            QUIET,
        );
        let track = Rect::new(x + 40., box_rect.y() + 39., box_w - 99., 16.);
        crate::native::geological_time::ribbon(
            p,
            track,
            first,
            last,
            crate::timescale::Rank::Period,
        );
        ui.click(track, Action::Scrub);
        p.title(
            &format!("{first:.0}"),
            x + 13.,
            box_rect.y() + 65.,
            10.,
            0.,
            QUIET,
        );
        p.title(
            &format!("{last:.0} Ma"),
            box_rect.right() - 46.,
            box_rect.y() + 65.,
            10.,
            0.,
            QUIET,
        );
        slider(
            ui,
            Rect::new(track.x(), box_rect.y() + 60., track.w(), 23.),
            (age - first) / (last - first),
        );
    } else {
        let has_dates = state.dated_samples().next().is_some();
        if let Some((_, sample)) = state.selected_date() {
            crate::native::geological_time::specimen(
                p,
                Rect::new(x, middle.bottom() - 138.0, middle.w() - 82.0, 100.0),
                sample,
            );
        } else if let [record] = records
            && let Some((older, younger)) = crate::native::discipline_view::ages(record)
            && middle.w() > 280.0
        {
            crate::native::geological_time::source_range(
                p,
                Rect::new(x, middle.bottom() - 132.0, middle.w() - 82.0, 94.0),
                older,
                younger,
            );
        }
        if has_dates {
            ui.button(
                Rect::new(x, middle.bottom() - 32.0, 140.0, 24.0),
                "Dated specimens…",
                Action::DatedSamples,
                false,
            );
        } else {
            p.title(
                &format!(
                    "{:.2}°{}  ·  {:.2}°{}",
                    state.camera.latitude.abs(),
                    if state.camera.latitude < 0. { "S" } else { "N" },
                    state.camera.longitude.abs(),
                    if state.camera.longitude < 0. {
                        "W"
                    } else {
                        "E"
                    },
                ),
                x,
                middle.bottom() - 34.,
                11.5,
                0.1,
                QUIET,
            );
        }
        if state
            .active_layers()
            .any(|layer| layer.license.starts_with("©swisstopo"))
        {
            p.title(
                "©swisstopo",
                if has_dates { x + 151.0 } else { x },
                middle.bottom() - 18.,
                10.5,
                0.2,
                QUIET,
            );
        }
    }
}

pub(in crate::native) fn atlas_scale(paint: &Painter, state: &State, middle: Rect) {
    let radius = Projection::new(state.camera, middle).radius;
    let body_radius_m = state.body.map_radius_m();
    let available_m = body_radius_m * (99.0 / radius).min(1.0).asin();
    let order = 10.0_f64.powf(available_m.log10().floor());
    let metres = [5.0, 2.0, 1.0]
        .into_iter()
        .find(|value| value * order <= available_m)
        .unwrap_or(1.0)
        * order;
    let width = radius * (metres / body_radius_m).sin();
    let x = middle.right() - 70.0 - width;
    let y = middle.y() + 77.0;
    let label = if metres >= 1000.0 {
        format!("{} km", metres / 1000.0)
    } else {
        format!("{metres} m")
    };
    paint.rounded(
        Rect::new(x - 8.0, y - 18.0, width + 16.0, 32.0),
        4.0,
        CHROME,
        None,
    );
    paint.centered(
        &label,
        Rect::new(x - 7.0, y - 17.0, width + 14.0, 19.0),
        10.0,
        0.22,
        LABEL,
    );
    paint.line(
        Point { x, y: y + 5.0 },
        Point {
            x: x + width,
            y: y + 5.0,
        },
        LABEL,
        1.1,
    );
    for end in [x, x + width] {
        paint.line(
            Point { x: end, y: y + 1.0 },
            Point { x: end, y: y + 8.0 },
            LABEL,
            1.1,
        );
    }
}

fn site_graticule(paint: &Painter, map: Projection, camera: crate::geometry::Camera, area: Rect) {
    let step = |target: f64| {
        let basis = 10.0_f64.powf(target.log10().floor());
        [1.0, 2.0, 5.0, 10.0]
            .into_iter()
            .map(|value| value * basis)
            .find(|value| *value >= target)
            .unwrap_or(basis)
    };
    let latitude_step = step((95.0 / map.radius).to_degrees());
    let cos_latitude = camera.latitude.to_radians().cos().max(0.07);
    let longitude_step = step((95.0 / (map.radius * cos_latitude)).to_degrees());
    let latitude_lines = (area.h() / 190.0).ceil() as i32 + 2;
    let longitude_lines = (area.w() / 190.0).ceil() as i32 + 2;
    let origin_lat = (camera.latitude / latitude_step).round() * latitude_step;
    let origin_lon = (camera.longitude / longitude_step).round() * longitude_step;
    let color = Color(101, 132, 156, 110);
    for i in -latitude_lines..=latitude_lines {
        let lat = origin_lat + f64::from(i) * latitude_step;
        if !(-90.0..=90.0).contains(&lat) {
            continue;
        }
        paint.path(
            (-longitude_lines..=longitude_lines).map(|j| {
                map.project(Vec3::from_geo(
                    lat,
                    origin_lon + f64::from(j) * longitude_step,
                ))
            }),
            color,
            0.65,
        );
    }
    for i in -longitude_lines..=longitude_lines {
        let lon = origin_lon + f64::from(i) * longitude_step;
        paint.path(
            (-latitude_lines..=latitude_lines).map(|j| {
                let lat = origin_lat + f64::from(j) * latitude_step;
                map.project(Vec3::from_geo(lat.clamp(-90.0, 90.0), lon))
            }),
            color,
            0.65,
        );
    }
}
