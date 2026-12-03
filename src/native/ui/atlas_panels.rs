use super::{ACCENT, LABEL, PLATE_STYLES, QUIET, TEAL, Ui};
use crate::data::{self, Body, FIELD_NOTES, ROCK_CLASSES};
use crate::json::Value;
use crate::native::ffi::{Color, Rect};
use crate::native::{Action, Layer, Selection, State, Theme};

const RUST: Color = Color::rgb(193, 132, 117);

pub(super) fn layers(ui: &mut Ui, state: &State, side: Rect) {
    let x = side.x() + 16.;
    let w = side.w() - 32.;
    let mut y = side.y() + 20.;
    ui.heading("BODY", x, y);
    y += 23.;
    let width = (w - 9.) / 4.;
    for (index, body) in Body::ALL.into_iter().enumerate() {
        ui.button(
            Rect::new(
                x + (index % 4) as f64 * (width + 3.),
                y + (index / 4) as f64 * 33.,
                width,
                29.,
            ),
            body.name(),
            Action::Body(body),
            state.body == body,
        );
    }
    y += 81.;
    ui.heading("MAP LAYERS", x, y);
    y += 20.;
    let reconstruction = state.plate_view && state.plate_model().is_some();
    let mut rows = Vec::new();
    if !reconstruction {
        rows.push((
            "Surface imagery",
            Color::rgb(135, 173, 218),
            matches!(state.theme, Theme::Imagery | Theme::Geology),
            Action::Theme(Theme::Imagery),
        ));
    }
    if reconstruction {
        rows.push(("Plate reconstruction", TEAL, true, Action::Plate));
    } else if state.body == Body::Earth {
        rows.extend([
            (
                "Macrostrat map tiles",
                Color::rgb(233, 166, 128),
                state.theme == Theme::Macrostrat,
                Action::Theme(Theme::Macrostrat),
            ),
            (
                "Australian ASTER…",
                Color::rgb(164, 203, 124),
                matches!(state.theme, Theme::Aster(_)),
                Action::Aster,
            ),
            (
                "Plate boundaries",
                RUST,
                state.layer(Layer::Boundaries),
                Action::Layer(Layer::Boundaries),
            ),
            (
                "Surface lithology",
                Color::rgb(174, 147, 194),
                state.layer(Layer::Lithology),
                Action::Layer(Layer::Lithology),
            ),
            (
                "Land elevation",
                Color::rgb(152, 173, 157),
                state.theme == Theme::Relief,
                Action::Theme(Theme::Relief),
            ),
            (
                "Ocean bathymetry",
                Color::rgb(130, 173, 216),
                state.theme == Theme::Bathymetry,
                Action::Theme(Theme::Bathymetry),
            ),
            (
                "Earthquakes · 2025",
                ACCENT,
                state.layer(Layer::Earthquakes),
                Action::Layer(Layer::Earthquakes),
            ),
            (
                "Volcanic catalog",
                TEAL,
                state.layer(Layer::Catalog),
                Action::Layer(Layer::Catalog),
            ),
            (
                if state.plate_model().is_some() {
                    "Plate reconstruction"
                } else {
                    "Plate motion tracks"
                },
                TEAL,
                state.plate_view,
                Action::Plate,
            ),
        ]);
    } else {
        if state.body.geology().is_some() {
            rows.push((
                "Geologic units",
                Color::rgb(174, 147, 194),
                state.theme == Theme::Geology,
                Action::Theme(Theme::Geology),
            ));
        }
        if state.body == Body::Moon {
            rows.push((
                "Mapped structures",
                RUST,
                state.layer(Layer::Structures),
                Action::Layer(Layer::Structures),
            ));
        }
        rows.push((
            "Named features",
            TEAL,
            state.layer(Layer::Catalog),
            Action::Layer(Layer::Catalog),
        ));
    }
    if !reconstruction && FIELD_NOTES.iter().any(|note| note.body == state.body) {
        rows.push((
            "Field notes",
            ACCENT,
            state.layer(Layer::Notes),
            Action::Layer(Layer::Notes),
        ));
    }
    rows.push((
        "Coordinate grid",
        QUIET,
        state.layer(Layer::Grid),
        Action::Layer(Layer::Grid),
    ));
    if !reconstruction && state.custom.iter().any(|(body, _, _)| *body == state.body) {
        rows.push((
            "Imported imagery",
            TEAL,
            state.theme == Theme::User,
            Action::Theme(Theme::User),
        ));
    }
    let navigation_height = if reconstruction { 94.0 } else { 131.0 };
    let row_height =
        ((side.bottom() - y - navigation_height) / rows.len() as f64).clamp(20.0, 31.0);
    for (label, mark, shown, action) in rows {
        ui.layer(
            Rect::new(x, y, w, row_height - 2.0),
            label,
            mark,
            shown,
            action,
        );
        y += row_height;
    }
    y += 13.;
    ui.rule(Rect::new(x, y, w, 1.), y);
    y += 17.;
    ui.heading("NAVIGATE", x, y);
    y += 22.;
    if !reconstruction {
        ui.button(
            Rect::new(x, y, w, 29.),
            "Find a place",
            Action::Search,
            false,
        );
        y += 37.;
    }
    ui.button(
        Rect::new(x, y, w, 29.),
        "Go to coordinates",
        Action::Locate,
        false,
    );
    y += 43.;
    if !reconstruction && y + 48. < side.bottom() {
        for (index, note) in FIELD_NOTES
            .iter()
            .enumerate()
            .filter(|(_, n)| n.body == state.body)
        {
            ui.link(Rect::new(x, y, w, 26.), note.title, Action::Note(index));
            y += 28.;
        }
    }
    if y + 29. < side.bottom() {
        ui.link(
            Rect::new(x, side.bottom() - 36., w, 25.),
            "Coverage and credits ↗",
            Action::Guide(1),
        );
    }
}

pub(super) fn inspector(ui: &mut Ui, state: &State, side: Rect, research: &[Value]) {
    let p = ui.paint;
    let x = side.x() + 18.;
    let w = side.w() - 36.;
    let mut y = side.y() + 23.;
    if state.plate_view {
        ui.heading("RECONSTRUCTION", x, y);
        if let Some(pack) = state.plate_pack() {
            p.title("Plate tectonics", x, y + 25., 24., 0.35, LABEL);
            ui.text(&pack.title, x, y + 64., w, 32.);
            if let Some(model) = &pack.plate_model
                && let Some(frame) = model.metadata().get("frame").and_then(Value::text)
            {
                ui.text(frame, x, y + 94., w, 45.);
            }
            match state.plate_frame.as_ref().map(|frame| &frame.snapshot) {
                Some(Ok(snapshot)) => {
                    ui.rule(side, y + 148.);
                    ui.heading("RESOLVED GEOMETRY", x, y + 164.);
                    ui.text(
                        &format!(
                            "{} plates · {} deforming networks\n{} boundary segments",
                            snapshot.plated_surfaces, snapshot.networks, snapshot.boundary_segments
                        ),
                        x,
                        y + 187.,
                        w,
                        46.,
                    );
                    for (index, (kind, label, color, _)) in PLATE_STYLES.into_iter().enumerate() {
                        ui.layer(
                            Rect::new(x, y + 238. + index as f64 * 31., w, 29.),
                            label,
                            color,
                            state.plate_boundaries[kind as usize],
                            Action::PlateBoundary(kind),
                        );
                    }
                }
                Some(Err(error)) => ui.text(error, x, y + 166., w, 145.),
                None => {}
            }
            ui.rule(side, y + 347.);
            ui.link(
                Rect::new(x, y + 362., w, 28.),
                "Model data and citation ↗",
                Action::PlateDataset,
            );
            ui.button(
                Rect::new(x, y + 399., w, 28.),
                "Frame provenance…",
                Action::PlateRecords,
                false,
            );
            if state
                .datasets
                .iter()
                .filter(|entry| entry.pack.plate_model.is_some())
                .count()
                > 1
            {
                ui.button(
                    Rect::new(x, y + 437., w, 28.),
                    "Choose plate model…",
                    Action::PlateSource,
                    false,
                );
            }
            return;
        }
        p.title("Plate motion", x, y + 25., 24., 0.35, LABEL);
        ui.text(
            "Follow two cratonic reference points in the GPlates ZAHIROVIC2022 reconstruction.",
            x,
            y + 70.,
            w,
            70.,
        );
        ui.text("The present-day surface imagery stays fixed as geographic context. The track colors and markers represent reconstructed positions.", x, y + 136., w, 95.);
        ui.text(data::TRACK_CREDIT, x, y + 241., w, 50.);
        ui.link(
            Rect::new(x, y + 282., w, 29.),
            "Reconstruction methods ↗",
            Action::Guide(2),
        );
        return;
    }
    if let Some((layer, sample)) = state.selected_date() {
        ui.heading("DATED SPECIMEN", x, y);
        p.title(&sample.sample_id, x, y + 24.0, 24.0, 0.35, LABEL);
        p.title(
            &format!(
                "{:.6}° latitude · {:.6}° east",
                sample.site.lat, sample.site.lon
            ),
            x,
            y + 64.0,
            11.5,
            0.0,
            ACCENT,
        );
        p.title(&sample.age_label(), x, y + 92.0, 17.0, 0.25, LABEL);
        ui.text(
            &format!("{} · {}", sample.method, sample.material),
            x,
            y + 120.0,
            w,
            32.0,
        );
        let context = crate::timescale::chart().context(sample.age_ma);
        if let Some(unit) = context.last() {
            ui.text(
                &format!("{} at the reported age", unit.name),
                x,
                y + 153.0,
                w,
                36.0,
            );
        }
        ui.rule(side, y + 193.0);
        ui.heading("RECORD SOURCE", x, y + 207.0);
        ui.text(
            sample.citation.as_deref().unwrap_or(&layer.source),
            x,
            y + 230.0,
            w,
            72.0,
        );
        ui.link(
            Rect::new(x - 2.0, y + 306.0, w, 27.0),
            "Offline source records ↗",
            Action::DatedRecord,
        );
        return;
    }
    if !research.is_empty() {
        ui.heading("MAPPED RESEARCH RECORDS", x, y);
        let title = if research.len() == 1 {
            crate::native::discipline_view::label(&research[0])
        } else {
            format!("{} source records near the selection", research.len())
        };
        p.wrap(&title, Rect::new(x, y + 25.0, w, 57.0), 19.0, 0.35, LABEL);
        if let [record] = research {
            ui.text(
                &crate::native::discipline_view::summary(record),
                x,
                y + 88.0,
                w,
                66.0,
            );
        }
        ui.link(
            Rect::new(x - 2.0, y + 161.0, w, 27.0),
            "Inspect source records…",
            Action::DisciplineRecords,
        );
        if let Selection::Point(lat, lon) = state.selection {
            ui.link(
                Rect::new(x - 2.0, y + 194.0, w, 27.0),
                "All offline records ↗",
                Action::PackRecords(lat, lon),
            );
        }
        return;
    }
    let study = state.selected_study();
    let (name, lat, lon, credit, detail, citation, kind) = match state.selection {
        Selection::Site(_) => match state.selection_site() {
            Some(site) => (
                site.name.as_str(),
                site.latitude,
                site.longitude,
                site.source.as_str(),
                site.kind.as_str(),
                None,
                if site.user {
                    "IMPORTED SAMPLE"
                } else {
                    "CATALOGUE POINT"
                },
            ),
            None => (
                "Selected point",
                0.,
                0.,
                "Atlas locator",
                "",
                None,
                "MAP POSITION",
            ),
        },
        Selection::Note(index) => {
            let note = &FIELD_NOTES[index];
            (
                note.title,
                note.latitude,
                note.longitude,
                note.credit,
                note.detail,
                Some(note.url),
                "FIELD NOTE",
            )
        }
        Selection::Point(lat, lon) if let Some(study) = study => (
            study.name.as_str(),
            lat,
            lon,
            study.credit.as_str(),
            "",
            None,
            "MAPPED STUDY SITE",
        ),
        Selection::Point(lat, lon) => (
            "Selected point",
            lat,
            lon,
            "Atlas locator",
            "",
            None,
            "MAP POSITION",
        ),
        Selection::Date(_) => unreachable!("dated specimens use their own inspector"),
    };
    ui.heading(kind, x, y);
    y += 23.;
    if study.is_some() {
        p.wrap(name, Rect::new(x, y, w, 58.), 21., 0.37, LABEL);
        y += 58.;
    } else {
        p.clip(Rect::new(x, y, w, 35.), || {
            p.title(name, x, y, 23., 0.37, LABEL)
        });
        y += 42.;
    }
    p.title(
        &format!(
            "{:.4}°{}   {:.4}°{}",
            lat.abs(),
            if lat < 0. { "S" } else { "N" },
            lon.abs(),
            if lon < 0. { "W" } else { "E" }
        ),
        x,
        y,
        12.5,
        0.14,
        ACCENT,
    );
    y += 33.;
    if !detail.is_empty() {
        let h = if citation.is_some() { 106. } else { 28. };
        ui.text(detail, x, y, w, h);
        y += h + 8.;
    }
    ui.rule(Rect::new(x, y, w, 1.), y);
    y += 16.;
    ui.heading("LAYER AT THIS COORDINATE", x, y);
    y += 23.;
    let offline = state
        .active_layers()
        .filter_map(|layer| {
            let value = layer.at(lat, lon).ok()?;
            let (priority, record) = match value.get("data")? {
                Value::Array(records) => {
                    let fields = records.first()?.get("attributes")?;
                    let label = fields.get("label")?.text()?;
                    let code = fields
                        .get("code")
                        .and_then(Value::text)
                        .filter(|code| *code != label);
                    (
                        1,
                        code.map_or_else(|| label.to_owned(), |code| format!("{code} · {label}")),
                    )
                }
                grid => (
                    0,
                    format!(
                        "{:.1} {}",
                        grid.get("value")?.number()?,
                        grid.get("units")?.text()?
                    ),
                ),
            };
            Some((priority, record, layer))
        })
        .max_by_key(|(priority, _, _)| *priority);
    if let Some((_, record, layer)) = offline {
        p.wrap(&record, Rect::new(x, y, w, 42.), 15., 0.23, LABEL);
        ui.text(
            &format!("{} · {}", layer.title, layer.scale),
            x,
            y + 43.,
            w,
            38.,
        );
    } else if state.body == Body::Earth {
        p.wrap(
            ROCK_CLASSES[data::lithology(lat, lon) as usize],
            Rect::new(x, y, w, 34.),
            16.,
            0.23,
            LABEL,
        );
        ui.text(data::LITHOLOGY_CREDIT, x, y + 32., w, 30.);
    } else if let Some(unit) = state.body.geology().and_then(|grid| grid.at(lat, lon)) {
        p.wrap(
            &format!("{} · {}", unit.code, unit.name),
            Rect::new(x, y, w, 36.),
            15.,
            0.23,
            LABEL,
        );
        ui.text(state.body.geologic_credit(), x, y + 39., w, 30.);
    } else {
        p.title("Surface mosaic", x, y, 16., 0.23, LABEL);
        ui.text(state.surface_credit(), x, y + 32., w, 32.);
    }
    y += 91.;
    if state.datasets.iter().any(|p| p.pack.body == state.body) {
        ui.link(
            Rect::new(x - 2., y, w, 26.),
            "Offline source records ↗",
            Action::PackRecords(lat, lon),
        );
        y += 31.;
    }
    if state.theme == Theme::User
        && let Some((_, _, name)) = state.custom.iter().find(|(body, _, _)| *body == state.body)
    {
        ui.text(name, x, y, w, 37.);
        y += 41.;
    }
    ui.heading("RECORD SOURCE", x, y);
    y += 21.;
    ui.text(credit, x, y, w, 41.);
    if let Some(url) = citation {
        ui.link(
            Rect::new(x - 2., y + 34., w, 27.),
            "Read the research ↗",
            Action::Source(url),
        );
        y += 56.;
    } else if state
        .selection_site()
        .is_some_and(|site| !site.url.is_empty())
    {
        ui.link(
            Rect::new(x - 2., y + 34., w, 27.),
            "Catalogue record ↗",
            Action::SiteSource,
        );
        y += 56.;
    } else {
        y += 42.;
    }
    if y + 77. < side.bottom() && study.is_some() {
        ui.button(
            Rect::new(x, y + 10., w, 34.),
            "Open linked simulation",
            Action::MappedExperiment,
            true,
        );
        if study
            .and_then(|study| study.request.get("transect"))
            .and_then(|transect| transect.get("name"))
            .and_then(Value::text)
            .is_some_and(|name| name.starts_with(crate::native::thin_section::STUDY_NAME))
        {
            ui.link(
                Rect::new(x - 2.0, y + 49.0, w, 27.0),
                "Nearby BGS thin sections…",
                Action::ThinSections,
            );
        } else {
            ui.text(
                "Review the measured chemistry and model inputs for this site.",
                x,
                y + 51.,
                w,
                56.,
            );
        }
    } else if y + 77. < side.bottom() && state.body == Body::Earth {
        let has_sample = state
            .selection_site()
            .is_some_and(|site| site.scenario.is_some());
        ui.button(
            Rect::new(x, y + 10., w, 34.),
            if has_sample {
                "Simulate this sample"
            } else {
                "Open reference simulation"
            },
            Action::Simulation,
            true,
        );
        ui.text(if has_sample {
            "Uses the imported pH, calcium and carbon. Review the remaining settings before use."
        } else {
            "Explore buffered calcite kinetics using a synthetic water composition."
        }, x, y + 51., w, 56.);
    }
}
