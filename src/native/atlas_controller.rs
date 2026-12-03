use super::dialogs::{
    choose, experiment_notice, open_source, panel_path, show_source_records, text_input,
};
use super::ffi::{Obj, Pool, class, send, string};
use super::{Installed, Mode, Selection, State, Theme, subsurface_view, with_state};
use crate::data::Body;
use crate::geometry::Vec3;
use crate::json::Value;
use crate::packs::catalog::{PRESETS, Preset};
use crate::packs::geochronology::DatedSample;
use crate::packs::{self, Dataset, Pack};

pub(super) fn install_iodp313() -> Result<bool, String> {
    let preset = PRESETS
        .iter()
        .find(|item| item.id == packs::subsurface::PACK_ID)
        .ok_or("The bundled Expedition 313 source preset is missing.")?;
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save New Jersey boreholes as an atlas pack") => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(preset.id) => Obj);
        panel
    };
    let Some(destination) = panel_path(panel) else {
        return Ok(false);
    };
    install_atlas_pack(packs::subsurface::install(&destination)?, Some(preset))?;
    Ok(true)
}

pub(super) fn choose_plate_age() {
    let (age, min, max, whole) = with_state(|state| {
        let (min, max) = state.plate_limits();
        (
            state.plate_display_age(),
            min,
            max,
            state.plate_model().is_some(),
        )
    });
    let instruction = if whole {
        "Enter a whole age"
    } else {
        "Enter an age"
    };
    let message = format!("{instruction} between {min} and {max} Ma.");
    let Some(value) = text_input("Reconstruction age", &message, &age.to_string()) else {
        return;
    };
    match value.trim().replace(',', ".").parse::<f64>() {
        Ok(age) if (min..=max).contains(&age) && (!whole || age.fract() == 0.0) => {
            with_state(|state| {
                state.plate_age = age;
                state.plate_playback = false;
                state.status.clear();
            });
        }
        _ => experiment_notice("Reconstruction age", &message),
    }
}

pub(super) fn choose_plate_model() {
    let (manifests, labels) = with_state(|state| {
        let active = state.plate_pack();
        state
            .datasets
            .iter()
            .map(|entry| &entry.pack)
            .filter(|pack| pack.plate_model.is_some())
            .map(|pack| {
                let mark = if active.is_some_and(|current| current.path == pack.path) {
                    "✓ "
                } else {
                    ""
                };
                (
                    pack.path.clone(),
                    format!("{mark}{} · {}", pack.title, pack.version),
                )
            })
            .unzip::<_, _, Vec<_>, Vec<_>>()
    });
    let Some(index) = choose(
        "Plate models",
        "Select a model installed in the offline atlas.",
        &labels,
    ) else {
        return;
    };
    with_state(|state| {
        state.plate_choice = Some(manifests[index].clone());
        state.plate_age = state.plate_display_age();
        state.plate_playback = false;
        state.status.clear();
    });
}

pub(super) fn plate_dataset() {
    let source = with_state(|state| {
        state
            .plate_model()
            .and_then(|model| model.metadata().get("source_url"))
            .and_then(Value::text)
            .map(str::to_owned)
    });
    if let Some(source) = source {
        open_source(&source);
    }
}

pub(super) fn plate_records() {
    let result = with_state(|state| {
        let pack = state
            .plate_pack()
            .ok_or("Install an Earth plate reconstruction pack.")?;
        let age = state.plate_display_age() as u32;
        pack.reconstruction_model()?
            .topology_report(age, false, pack.content_pin()?)
    });
    match result {
        Ok(report) => show_source_records(
            "Plate frame provenance",
            "Model, source checksums, age and independently measured geometry totals",
            &report.encode_pretty(),
        ),
        Err(error) => experiment_notice("Plate frame provenance", &error),
    }
}

pub(super) fn locate() {
    let initial = with_state(|state| {
        format!(
            "{:.4}, {:.4}",
            state.camera.latitude, state.camera.longitude
        )
    });
    let Some(entry) = text_input(
        "Go to coordinates",
        "Enter latitude and east longitude. Use 26.13, 3.63 or 26,13; 3,63 for decimal commas.",
        &initial,
    ) else {
        return;
    };
    let point = if let Some((a, b)) = entry.split_once(';') {
        let decimal = if entry.contains(',') { ',' } else { '.' };
        crate::packs::age_table::number(a, decimal).zip(crate::packs::age_table::number(b, decimal))
    } else {
        entry.split_once(',').and_then(|(a, b)| {
            a.trim()
                .parse::<f64>()
                .ok()
                .zip(b.trim().parse::<f64>().ok())
        })
    };
    with_state(|state| {
        if let Some((lat, lon)) = point
            .filter(|(lat, lon)| (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon))
        {
            if !state.plate_view || state.plate_model().is_none() {
                state.selection = Selection::Point(lat, lon);
            }
            state.study.section = false;
            state.center_imagery_site(lat, lon, 35.0);
            state.status.clear();
        } else {
            state.status = "Enter latitude within ±90° and longitude within ±180°.".into();
        }
    });
}

pub(super) fn search() {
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
            state.mode = Mode::Atlas;
            state.center_imagery_site(*lat, *lon, 35.0);
            state.status.clear();
        });
    }
}

pub(super) fn install_atlas_pack(pack: Pack, preset: Option<&Preset>) -> Result<(), String> {
    pack.verify()?;
    with_state(|state| {
        let title = pack.title.clone();
        let body = pack.body;
        let model = pack.plate_model.as_ref().map(|_| pack.path.clone());
        if model.is_some() {
            state.plate_frame = None;
        }
        state
            .datasets
            .retain(|old| old.pack.id != pack.id || old.pack.body != body);
        state.datasets.push(Installed::new(pack));
        if let Some(preset) = preset {
            focus_source(state, preset);
        } else {
            state.choose_body(body);
            state.mode = Mode::Atlas;
            state.rebuild_pack_view();
            if let Some(model) = model {
                state.plate_choice = Some(model);
                state.set_plate_view(true);
            }
        }
        state.status = format!("Added {title}");
        state.remember_packs();
    });
    Ok(())
}

fn focus_source(state: &mut State, preset: &Preset) {
    let (lat, lon, zoom) = preset.view;
    state.choose_body(preset.body);
    state.center(lat, lon);
    state.camera.zoom = zoom;
    state.selection = Selection::Point(lat, lon);
    state.mode = Mode::Atlas;
    let model = state
        .datasets
        .iter()
        .find(|entry| entry.pack.id == preset.id && entry.pack.plate_model.is_some())
        .map(|entry| entry.pack.path.clone());
    if let Some(model) = model {
        state.plate_choice = Some(model);
        state.set_plate_view(true);
    } else {
        state.set_plate_view(false);
    }
    state.rebuild_pack_view();
    state.status = format!("{} · {} · {}", preset.name, preset.scale, preset.publisher);
}

pub(super) fn add_atlas_pack(preset: Option<&Preset>) {
    let _pool = Pool::new();
    let panel = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Add data source") => Obj);
        let message = preset.map_or_else(
            || "Choose an extracted Palikoi atlas pack folder or its manifest.json.".to_owned(),
            |source| {
                format!(
                    "Choose the extracted {} pack or its manifest.json.",
                    source.name
                )
            },
        );
        send!(panel, "setMessage:" => (), string(&message) => Obj);
        send!(panel, "setPrompt:" => (), string("Add source") => Obj);
        send!(panel, "setCanChooseDirectories:" => (), true => bool);
        let formats = send!(class(c"NSArray"), "arrayWithObject:" => Obj, string("json") => Obj);
        send!(panel, "setAllowedFileTypes:" => (), formats => Obj);
        panel
    };
    if let Some(path) = panel_path(panel) {
        let pack = match preset {
            Some(source) => source.open(&path),
            None => Pack::open(&path),
        };
        if let Err(error) = pack.and_then(|pack| install_atlas_pack(pack, preset)) {
            experiment_notice("Add data source", &error);
        }
    }
}

pub(super) fn browse_atlas_sources() {
    let installed = with_state(|state| {
        PRESETS
            .iter()
            .map(|source| {
                state
                    .datasets
                    .iter()
                    .any(|dataset| dataset.pack.id == source.id && dataset.pack.body == source.body)
            })
            .collect::<Vec<_>>()
    });
    let labels = PRESETS
        .iter()
        .zip(&installed)
        .map(|(source, &installed)| {
            let mark = if installed { "✓  " } else { "" };
            format!("{mark}{} · {}", source.name, source.scale)
        })
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Source catalog",
        "Choose a survey, terrain product, or mission pack to view its coverage and add it to the offline atlas.",
        &labels,
    ) else {
        return;
    };
    browse_atlas_preset(&PRESETS[index]);
}

pub(super) fn browse_atlas_preset(source: &Preset) {
    let bundled = source.id == packs::subsurface::PACK_ID;
    let is_installed = with_state(|state| {
        state
            .datasets
            .iter()
            .any(|item| item.pack.id == source.id && item.pack.body == source.body)
    });
    let mut options = vec![
        if is_installed {
            "Show coverage on map"
        } else if bundled {
            "Add bundled observations…"
        } else {
            "Add extracted pack…"
        }
        .into(),
        "Open publisher page ↗".into(),
    ];
    if source.release_url.is_some() {
        options.push("Open pack download page ↗".into());
    } else if bundled && is_installed {
        options.push("Open subsurface section…".into());
    }
    let availability = match (is_installed, source.release_url) {
        (true, _) => "Installed in this atlas.",
        (false, None) if bundled => {
            "The six cited PANGAEA tables are bundled and can be added offline."
        }
        (false, Some(_)) => "Download the prepared pack, extract it, then add its local folder.",
        (false, None) => {
            "Choose a prepared Palikoi pack. The source recipe uses the publisher's archive."
        }
    };
    let message = format!(
        "{} · {}\n{}\n\n{}\n\n{availability}",
        source.body.name(),
        source.scale,
        source.publisher,
        source.coverage
    );
    match choose(source.name, &message, &options) {
        Some(0) if is_installed => with_state(|state| focus_source(state, source)),
        Some(0) if bundled => {
            if let Err(error) = install_iodp313() {
                experiment_notice("Add New Jersey boreholes", &error);
            }
        }
        Some(0) => add_atlas_pack(Some(source)),
        Some(1) => open_source(source.source_url),
        Some(2) => {
            if let Some(url) = source.release_url {
                open_source(url);
            } else if bundled && let Err(error) = subsurface_view::from_atlas() {
                experiment_notice("Subsurface section", &error);
            }
        }
        _ => {}
    }
}

pub(super) const IMAGERY_SITES: &[(&str, Body, f64, f64, f64)] = &[
    (
        "Moon · Apollo 15 · Hadley Rille",
        Body::Moon,
        26.1322,
        3.6339,
        1600.0,
    ),
    (
        "Moon · Apollo 17 · Taurus–Littrow",
        Body::Moon,
        20.1908,
        30.7717,
        1600.0,
    ),
    (
        "Mars · Jezero · Perseverance",
        Body::Mars,
        18.4447,
        77.4508,
        5100.0,
    ),
    (
        "Mars · Gale · Curiosity",
        Body::Mars,
        -4.59044,
        137.44535,
        7_000.0,
    ),
    ("Mercury · Caloris", Body::Mercury, 30.5, 162.7, 58.0),
    ("Venus · Maat Mons", Body::Venus, 0.5, -165.4, 380.0),
    ("Ceres · Occator", Body::Ceres, 19.82, -120.67, 27.0),
    ("Vesta · Rheasilvia", Body::Vesta, -72.0, 0.0, 37.0),
    ("Io · Pele", Body::Io, -18.7, 104.72, 32.0),
];

pub(super) fn focus_imagery_site(state: &mut State, index: usize) {
    let (_, body, lat, lon, zoom) = IMAGERY_SITES[index];
    state.choose_body(body);
    state.theme = Theme::Imagery;
    state.plate_view = false;
    state.mode = Mode::Atlas;
    state.center(lat, lon);
    state.camera.zoom = zoom;
    state.selection = Selection::Point(lat, lon);
    state.status.clear();
}

pub(super) fn browse_planetary_imagery() {
    let names = IMAGERY_SITES
        .iter()
        .map(|(name, ..)| (*name).into())
        .collect::<Vec<_>>();
    if let Some(index) = choose(
        "Planetary imagery",
        "Choose a site to zoom into the published mission imagery. Use the atlas switch to control online access.",
        &names,
    ) {
        with_state(|state| focus_imagery_site(state, index));
    }
}

pub(super) fn offline_layers() {
    let (body, labels, mut actions) = with_state(|state| {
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
    if labels.is_empty() {
        experiment_notice(
            "Installed layers",
            &format!("No atlas packs are installed for {}.", body.name()),
        );
        return;
    }
    let message = format!(
        "Layers for {}. Select a layer to toggle it. Atlas packs open from their original folders.",
        body.name()
    );
    let Some(index) = choose("Installed layers", &message, &labels) else {
        return;
    };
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
            if removed.pack.plate_model.is_some() && state.plate_model().is_none() {
                state.set_plate_view(false);
            }
            state.remember_packs();
        }
        state.rebuild_pack_view();
    });
}

pub(super) fn pack_records(lat: f64, lon: f64) {
    let report = with_state(|state| {
        let data = state
            .datasets
            .iter()
            .filter(|p| p.pack.body == state.body)
            .map(|p| {
                let layers = p
                    .pack
                    .layers
                    .iter()
                    .map(packs::Layer::metadata)
                    .collect::<Result<_, _>>()?;
                Ok(Value::object([
                    ("query", p.pack.inspect(lat, lon)?),
                    ("source_layers", Value::Array(layers)),
                ]))
            })
            .collect::<Result<Vec<Value>, String>>()?;
        Ok::<_, String>(Value::Array(data).encode_pretty())
    });
    match report {
        Ok(report) => {
            let summary = format!("{lat:.5}° latitude, {lon:.5}° east longitude");
            show_source_records("Offline source records", &summary, &report);
        }
        Err(error) => experiment_notice("Offline source records", &error),
    }
}

pub(super) fn dated_record() {
    let report = with_state(|state| {
        let Some((layer, sample)) = state.selected_date() else {
            return Ok(None);
        };
        let Dataset::Vector(vector) = layer.dataset()? else {
            return Ok(None);
        };
        let Some(feature) = vector.features.iter().find(|f| f.id == sample.feature_id) else {
            return Ok(None);
        };
        Ok::<_, String>(Some((
            sample.sample_id.clone(),
            Value::object([
                ("layer", layer.metadata()?),
                ("record", vector.properties(feature)),
            ])
            .encode_pretty(),
        )))
    });
    match report {
        Ok(Some((sample, report))) => {
            show_source_records("Dated specimen source record", &sample, &report)
        }
        Ok(None) => {}
        Err(error) => experiment_notice("Dated specimen source record", &error),
    }
}

pub(super) fn browse_dated_samples() {
    const PAGE_SIZE: usize = 100;
    let count = with_state(|state| state.dated_samples().count());
    let query = if count > PAGE_SIZE {
        let Some(query) = text_input(
            "Find dated specimens",
            "Filter by sample, analysis, method, material, or citation. Results are ordered by distance from the map center.",
            "",
        ) else {
            return;
        };
        query.trim().to_lowercase()
    } else {
        String::new()
    };
    let records = with_state(|state| {
        let mut samples = state
            .dated_samples()
            .map(|(selection, _, sample)| (selection, sample))
            .filter(|(_, sample)| {
                query.is_empty()
                    || [
                        sample.sample_id.as_str(),
                        sample.analysis_id.as_deref().unwrap_or(""),
                        sample.method.as_str(),
                        sample.material.as_str(),
                        sample.citation.as_deref().unwrap_or(""),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        if count > PAGE_SIZE {
            let center = Vec3::from_geo(state.camera.latitude, state.camera.longitude);
            let distance = |sample: &DatedSample| {
                -center.dot(Vec3::from_geo(sample.site.lat, sample.site.lon))
            };
            samples.sort_by_cached_key(|(_, sample)| (distance(sample) * 1e12).round() as i64);
        } else {
            samples.sort_by(|a, b| b.1.age_ma.total_cmp(&a.1.age_ma));
        }
        samples
            .into_iter()
            .map(|(selection, sample)| {
                let label = format!(
                    "{} · {} · {}",
                    sample.caption(),
                    sample.age_label(),
                    sample.method
                );
                (selection, label)
            })
            .collect::<Vec<_>>()
    });
    if records.is_empty() {
        experiment_notice(
            "Dated specimens",
            "No matching records in the active layers.",
        );
        return;
    }
    let mut page = 0;
    let pages = records.len().div_ceil(PAGE_SIZE);
    loop {
        let start = page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(records.len());
        let previous = page > 0;
        let next = page + 1 < pages;
        let mut choices = Vec::new();
        if previous {
            choices.push("‹ Previous page".into());
        }
        if next {
            choices.push("Next page ›".into());
        }
        let navigation = choices.len();
        choices.extend(records[start..end].iter().map(|(_, label)| label.clone()));
        let message = if pages > 1 {
            format!(
                "Showing results {}–{} of {}. Select a date to locate its specimen.",
                start + 1,
                end,
                records.len()
            )
        } else {
            "Choose an age to locate its specimen and compare it with the geological timescale."
                .into()
        };
        let Some(index) = choose("Dated specimens", &message, &choices) else {
            return;
        };
        if index < navigation {
            if previous && index == 0 {
                page -= 1;
            } else {
                page += 1;
            }
            continue;
        }
        let date = records[start + index - navigation].0;
        with_state(|state| {
            state.center_imagery_site(date.site.lat, date.site.lon, 62.0);
            state.camera.zoom = state.camera.zoom.max(62.0);
            state.selection = Selection::Date(date);
        });
        return;
    }
}
