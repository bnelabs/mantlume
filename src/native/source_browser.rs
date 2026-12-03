use super::atlas_controller::{
    add_atlas_pack, browse_atlas_preset, browse_atlas_sources, browse_planetary_imagery,
    install_atlas_pack, offline_layers,
};
use super::dialogs::{
    choose, experiment_notice, open_source, panel_path, show_source_records, text_input,
};
use super::ffi::{Obj, Pool, class, send, string};
use super::{
    Selection, Theme, atlas_imagery, public_catalog, subsurface_view, terrain_view, with_state,
};
use crate::data::Body;
use crate::json::Value;
use crate::packs;
use crate::packs::catalog::{DATABASES, PRESETS};

pub(super) fn data_sources() {
    let options = [
        "Grab map data for current view…",
        "Browse atlas packs…",
        "Browse public databases (Türkiye, Global, Surveys)…",
        "Fetch GeoJSON / OGC API URL into Palikoi…",
        "Explore planetary imagery…",
        "Search literature and cited measurements…",
        "Add local pack…",
        "Import a dated sample table…",
        "Manage layers…",
        "Terrain section…",
        "Subsurface section…",
    ]
    .map(String::from);
    match choose(
        "Data sources",
        "Grab live map data directly into Palikoi or choose a prepared pack.",
        &options,
    ) {
        Some(0) => grab_current_view(),
        Some(1) => browse_atlas_sources(),
        Some(2) => browse_public_databases(),
        Some(3) => public_catalog::fetch_geojson_url(),
        Some(4) => browse_planetary_imagery(),
        Some(5) => browse_literature(),
        Some(6) => add_atlas_pack(None),
        Some(7) => import_age_table(),
        Some(8) => offline_layers(),
        Some(9) => {
            if let Err(error) = terrain_view::from_atlas() {
                experiment_notice("Terrain section", &error);
            }
        }
        Some(10) => {
            if let Err(error) = subsurface_view::from_atlas() {
                experiment_notice("Subsurface section", &error);
            }
        }
        _ => {}
    }
}

pub(super) fn grab_current_view() {
    let (lat, lon, zoom) = with_state(|state| {
        (
            state.camera.latitude,
            state.camera.longitude,
            state.camera.zoom,
        )
    });
    let half_span = (18.0 / zoom.max(1.0)).clamp(0.15, 12.0);
    let south = (lat - half_span).clamp(-89.0, 88.5);
    let north = (lat + half_span).clamp(south + 0.1, 89.5);
    let west = (lon - half_span * 1.3).clamp(-179.5, 179.0);
    let east = (lon + half_span * 1.3).clamp(west + 0.1, 179.5);
    let bbox = format!("{west:.3},{south:.3},{east:.3},{north:.3}");
    let macro_scale = if zoom >= 25.0 {
        "large"
    } else if zoom >= 6.0 {
        "medium"
    } else {
        "small"
    };
    let options = [
        "Geologic map polygons at current view (Macrostrat)".into(),
        "Stratigraphic columns at current view (Macrostrat)".into(),
        "Active earthquakes around current view (USGS FDSN)".into(),
        "Fossil collections around current view (PBDB)".into(),
        "Fetch GeoJSON / OGC API / ArcGIS URL into Palikoi…".into(),
    ];
    let summary = format!(
        "Center: {lat:.4}°, {lon:.4}° · BBox: [{west:.2}, {south:.2}] to [{east:.2}, {north:.2}]"
    );
    match choose("Grab map data into Palikoi", &summary, &options) {
        Some(0) => public_catalog::fetch_direct(
            "macrostrat-map",
            format!("{lat:.4},{lon:.4}@{macro_scale}"),
            250,
        ),
        Some(1) => {
            public_catalog::fetch_direct("macrostrat-columns", format!("{lat:.4},{lon:.4}"), 250)
        }
        Some(2) => public_catalog::fetch_direct("usgs-earthquakes", bbox, 100),
        Some(3) => public_catalog::fetch_direct("pbdb-fossil-collections", bbox, 100),
        Some(4) => public_catalog::fetch_geojson_url(),
        _ => {}
    }
}

pub(super) fn browse_aster() {
    use atlas_imagery::Aster;
    let products = Aster::PRODUCTS;
    let names = products.map(|product| product.name().into());
    let Some(index) = choose(
        "Australian ASTER mineral groups",
        "Select a National ASTER spectral indicator. Open the layer legend from the map for its color interpretation.",
        &names,
    ) else {
        return;
    };
    with_state(|state| {
        state.choose_body(Body::Earth);
        state.set_plate_view(false);
        state.theme = Theme::Aster(products[index]);
        if !Aster::covers(state.camera.latitude, state.camera.longitude) || state.camera.zoom < 4.0
        {
            state.center_imagery_site(-20.725, 139.52, 125.0);
            state.selection = Selection::Point(-20.725, 139.52);
        }
        state.rebuild_pack_view();
    });
}

fn browse_literature() {
    use crate::packs::literature::{array, field_text, keskin, keskin_report, search};
    let levels = [
        "Search screened papers by author, title or DOI…",
        "Türkiye · Erzurum–Kars · Keskin K–Ar measurements…",
        "Türkiye · North Lake Van · Dated specimen map pack…",
        "Global zircon literature · Dated specimen map pack…",
        "Browse and search ranked researchers…",
        "Mexico · Nevado de Toluca · Whole-rock assays and mixing…",
        "Browse and search cited datasets…",
    ]
    .map(String::from);
    match choose(
        "Literature and observations",
        "Choose a bibliography search or a cited data collection.",
        &levels,
    ) {
        Some(0) => {
            let Some(query) = text_input(
                "Find a paper",
                "Enter an indexed author, title or DOI. Leave blank for archive matches and linked data products.",
                "",
            ) else {
                return;
            };
            let results = search(&query);
            if results.is_empty() {
                experiment_notice(
                    "Find a paper",
                    "No papers matched the query in the frozen screen.",
                );
                return;
            }
            let names = results
                .iter()
                .map(|item| {
                    item.get("paper")
                        .and_then(|paper| paper.get("title"))
                        .and_then(Value::text)
                        .unwrap_or("Untitled paper")
                        .to_owned()
                })
                .collect::<Vec<_>>();
            let Some(index) = choose_literature_row("Screened papers", &names) else {
                return;
            };
            let item = &results[index];
            show_literature_paper(item);
        }
        Some(1) => {
            let study = match keskin() {
                Ok(study) => study,
                Err(error) => {
                    experiment_notice("Cited K–Ar observations", &error);
                    return;
                }
            };
            let rows = array(study, "records");
            let labels = rows
                .iter()
                .map(|row| {
                    let numbers = row.get("source_values").unwrap_or(&Value::Null);
                    format!(
                        "{} · {} ± {} Ma (1σ) · {}",
                        field_text(row, "sample_id"),
                        field_text(numbers, "age_ma"),
                        field_text(numbers, "age_error_1sigma_ma"),
                        field_text(row, "reported_locality")
                    )
                })
                .collect::<Vec<_>>();
            if let Some(index) = choose(
                field_text(study, "title"),
                field_text(study, "coordinate_status"),
                &labels,
            ) {
                let id = field_text(&rows[index], "sample_id");
                match keskin_report(Some(id)) {
                    Ok(data) => show_source_records(
                        "Cited K–Ar observation and Earth timescale",
                        &labels[index],
                        &data.encode_pretty(),
                    ),
                    Err(error) => experiment_notice("Read K–Ar observation", &error),
                }
            }
        }
        Some(index @ (2 | 3)) => {
            let id = if index == 2 {
                "earth-turkiye-lake-van-ages"
            } else {
                "earth-literature-zircon-ages"
            };
            if let Some(preset) = PRESETS.iter().find(|preset| preset.id == id) {
                browse_atlas_preset(preset);
            }
        }
        Some(4) => browse_researchers(),
        Some(5) => browse_toluca_mixing(),
        Some(6) => {
            let Some(query) = text_input(
                "Cited dataset inventory",
                "Search title, DOI, creator, publisher or terms. Leave blank to browse all records.",
                "",
            ) else {
                return;
            };
            if let Value::Array(datasets) = packs::literature::datasets(Some(&query)) {
                browse_literature_datasets(datasets.iter());
            }
        }
        _ => {}
    }
}

fn browse_toluca_mixing() {
    use crate::packs::literature::{array, field_text};
    let report = match crate::toluca_mixing::report(None) {
        Ok(report) => report,
        Err(error) => {
            experiment_notice("Nevado de Toluca", &error);
            return;
        }
    };
    let records = array(&report, "records");
    let names: Vec<_> = records
        .iter()
        .map(|record| {
            format!(
                "{} · {}",
                field_text(record, "sample_id"),
                field_text(record, "sample_comment")
            )
        })
        .collect();
    let Some(first) = choose_literature_row("Nevado de Toluca whole-rock assays", &names) else {
        return;
    };
    let id = field_text(&records[first], "sample_id");
    let options = [
        "Inspect source assay…",
        "Mix with another measured assay…",
        "Open publisher dataset ↗",
    ]
    .map(String::from);
    match choose(
        &names[first],
        "Cai et al. (2016) · PANGAEA 857521 · CC BY 3.0",
        &options,
    ) {
        Some(0) => {
            if let Ok(record) = crate::toluca_mixing::report(Some(id)) {
                show_source_records("Published assay", &names[first], &record.encode_pretty());
            }
        }
        Some(1) => {
            let others = names
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != first)
                .collect::<Vec<_>>();
            let labels = others
                .iter()
                .map(|(_, name)| (*name).clone())
                .collect::<Vec<_>>();
            if let Some(second) = choose_literature_row("Select the second endmember", &labels) {
                let other = field_text(&records[others[second].0], "sample_id");
                match crate::toluca_mixing::run(&crate::toluca_mixing::preset(id, other)) {
                    Ok(model) => show_source_records(
                        "Whole-rock mixing",
                        &format!("{id} and {other} · 11 prescribed mass fractions"),
                        &model.encode_pretty(),
                    ),
                    Err(error) => experiment_notice("Whole-rock mixing", &error),
                }
            }
        }
        Some(2) => open_source("https://doi.org/10.1594/PANGAEA.857521"),
        _ => {}
    }
}

fn choose_literature_row(title: &str, names: &[String]) -> Option<usize> {
    const PER_PAGE: usize = 24;
    let mut start = 0;
    if names.is_empty() {
        experiment_notice(title, "No records match the query.");
        return None;
    }
    loop {
        let end = (start + PER_PAGE).min(names.len());
        let mut options = names[start..end].to_vec();
        let count = options.len();
        if end < names.len() {
            options.push("Next page…".into());
        }
        if start > 0 {
            options.push("Previous page…".into());
        }
        let message = format!("Records {}–{} of {}.", start + 1, end, names.len());
        let selected = choose(title, &message, &options)?;
        if selected < count {
            return Some(start + selected);
        }
        if selected == count && end < names.len() {
            start = end;
        } else {
            start = start.saturating_sub(PER_PAGE);
        }
    }
}

fn show_literature_paper(item: &Value) {
    use crate::packs::literature::{array, field_text};
    let Some(paper) = item.get("paper") else {
        return;
    };
    let title = field_text(paper, "title");
    let links = array(item, "dataset_links");
    let linked = item
        .get("related_data_product")
        .and_then(|entry| entry.get("resource_url"))
        .and_then(Value::text);
    let mut options = vec![
        "Inspect data and citations…".into(),
        "Open publication ↗".into(),
    ];
    if !links.is_empty() {
        options.push("Browse linked datasets…".into());
    }
    if linked.is_some() {
        options.push("Open verified provider source ↗".into());
    }
    match choose(title, field_text(item, "status"), &options) {
        Some(0) => show_source_records("Paper evidence", title, &item.encode_pretty()),
        Some(1) => open_source(field_text(paper, "doi")),
        Some(2) if !links.is_empty() => browse_literature_datasets(links.iter()),
        Some(_) => {
            if let Some(url) = linked {
                open_source(url);
            }
        }
        None => {}
    }
}

fn browse_literature_datasets<'a>(datasets: impl IntoIterator<Item = &'a Value>) {
    use crate::packs::literature::field_text;
    let datasets: Vec<_> = datasets.into_iter().collect();
    let names: Vec<_> = datasets
        .iter()
        .map(|record| field_text(record, "title").to_owned())
        .collect();
    let Some(index) = choose_literature_row("Publisher datasets", &names) else {
        return;
    };
    let record = datasets[index];
    let doi = field_text(record, "doi");
    let mut options = vec![
        "Inspect metadata and licence…".into(),
        "Open dataset DOI ↗".into(),
    ];
    if doi == "https://doi.org/10.1594/pangaea.857521" {
        options.push("Choose assays for mixing…".into());
    }
    let description = format!(
        "{}\n\n{}",
        field_text(record, "reuse_status"),
        field_text(record, "model_status")
    );
    match choose(&names[index], &description, &options) {
        Some(0) => show_source_records("Dataset metadata", &names[index], &record.encode_pretty()),
        Some(1) => open_source(doi),
        Some(2) => browse_toluca_mixing(),
        _ => {}
    }
}

fn browse_researchers() {
    use crate::packs::literature::{array, field_text, researcher_datasets, researchers, search};
    let Some(query) = text_input(
        "Researcher inventory",
        "Search name, ORCID, institution, subfield or rank:N. Leave blank to browse all ranks.",
        "",
    ) else {
        return;
    };
    let Value::Array(profiles) = researchers(Some(&query)) else {
        return;
    };
    let names: Vec<_> = profiles
        .iter()
        .map(|profile| {
            let rank = profile
                .get("rank")
                .and_then(Value::number)
                .unwrap_or_default();
            format!(
                "{rank:.0} · {} · {}",
                field_text(profile, "name"),
                field_text(profile, "leading_topic_subfield")
            )
        })
        .collect();
    let Some(index) = choose_literature_row("Ranked researchers", &names) else {
        return;
    };
    let profile = &profiles[index];
    let datasets = researcher_datasets(profile);
    let mut options = vec![
        "Inspect source profile and citations…".into(),
        "Browse screened articles…".into(),
        "Open OpenAlex profile ↗".into(),
    ];
    if !datasets.is_empty() {
        options.push(format!("Browse {} linked datasets…", datasets.len()));
    }
    match choose(
        &names[index],
        "Ranked by career citations within the dated OpenAlex screen.",
        &options,
    ) {
        Some(0) => show_source_records(
            "Researcher profile",
            &names[index],
            &profile.encode_pretty(),
        ),
        Some(1) => {
            let papers = array(profile, "papers");
            let titles: Vec<_> = papers
                .iter()
                .map(|paper| field_text(paper, "title").to_owned())
                .collect();
            if let Some(paper) = choose_literature_row("Screened articles", &titles)
                && let Some(found) = search(field_text(&papers[paper], "doi")).first()
            {
                show_literature_paper(found);
            }
        }
        Some(2) => open_source(field_text(profile, "openalex")),
        Some(3) => browse_literature_datasets(datasets),
        _ => {}
    }
}

fn browse_turkiye_data() {
    let (lat, lon) = with_state(|state| (state.camera.latitude, state.camera.longitude));
    let regions: Vec<(&str, String)> = vec![
        ("Current map view", format!("{lat:.4},{lon:.4}@medium")),
        (
            "North Anatolian Fault / Marmara (40.75, 29.50)",
            "40.75,29.50@medium".into(),
        ),
        (
            "Lake Van & Eastern Anatolia (38.75, 43.00)",
            "38.75,43.00@medium".into(),
        ),
        (
            "Cappadocia & Central Anatolia (38.65, 34.80)",
            "38.65,34.80@medium".into(),
        ),
        (
            "Aegean & Western Anatolia (38.42, 27.14)",
            "38.42,27.14@medium".into(),
        ),
        (
            "Taurides & Southern Anatolia (37.00, 31.00)",
            "37.00,31.00@medium".into(),
        ),
    ];
    let mut labels: Vec<String> = regions.iter().map(|(label, _)| (*label).into()).collect();
    labels.push("Enter custom latitude, longitude…".into());
    let Some(choice) = choose(
        "Türkiye · grab geology polygons into Palikoi",
        "Select a region in Türkiye to download surface geology polygons directly into your Atlas.",
        &labels,
    ) else {
        return;
    };
    let region = if let Some((_, region)) = regions.get(choice) {
        region.clone()
    } else {
        let Some(entry) = text_input(
            "Türkiye geology query",
            "Enter latitude, east longitude and optionally @large, @medium, @small or @tiny.",
            "39.92,32.85@medium",
        ) else {
            return;
        };
        entry
    };
    public_catalog::fetch_direct("macrostrat-map", region, 250);
}

fn browse_public_databases() {
    let names = DATABASES
        .iter()
        .map(|source| source.name.to_owned())
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Public databases",
        "Choose a database to grab records directly into Palikoi.",
        &names,
    ) else {
        return;
    };
    let source = &DATABASES[index];
    let message = format!(
        "{}\n{}\n\nRecords\n{}\n\nMetadata\n{}",
        source.publisher, source.coverage, source.records, source.metadata
    );
    if source.id == "mta-earth-sciences" {
        let options = [
            "Grab Türkiye geology polygons into Palikoi (Macrostrat)…",
            "Grab Türkiye active seismicity into Palikoi (USGS FDSN)…",
            "Grab Türkiye fossil collections into Palikoi (PBDB)…",
            "Anatolia–Iran Belt geochemistry (GEOROC)…",
            "Fetch GeoJSON / OGC API / ArcGIS URL into Palikoi…",
            "Add prepared atlas pack…",
            "Open MTA website in browser (reference) ↗",
        ]
        .map(String::from);
        match choose(source.name, &message, &options) {
            Some(0) => browse_turkiye_data(),
            Some(1) => {
                public_catalog::fetch_direct("usgs-earthquakes", "26.0,35.5,45.0,42.5".into(), 100)
            }
            Some(2) => public_catalog::fetch_direct(
                "pbdb-fossil-collections",
                "26.0,35.5,45.0,42.5".into(),
                100,
            ),
            Some(3) => public_catalog::browse_georoc(),
            Some(4) => public_catalog::fetch_geojson_url(),
            Some(5) => add_atlas_pack(None),
            Some(6) => open_source(source.url),
            _ => {}
        }
        return;
    }

    let direct = crate::packs::public_data::PRODUCTS
        .iter()
        .any(|product| product.database == source.id);
    let mut actions: Vec<(&str, u8)> = Vec::new();
    if direct {
        actions.push(("Grab records directly into Palikoi…", 1));
        actions.push(("Open a saved publisher response…", 2));
    } else {
        actions.push(("Grab geology at current map view (Macrostrat)…", 6));
    }
    actions.push(("Fetch GeoJSON / OGC API / ArcGIS URL into Palikoi…", 7));
    if source.id == "georoc" {
        actions.push(("Anatolia–Iran Belt · versioned files…", 5));
    }
    if source.age_table {
        actions.push(("Import selected ages from a prepared table…", 3));
    }
    actions.push(("Add prepared atlas pack…", 4));
    actions.push(("Open publisher website (reference) ↗", 0));

    let labels = actions
        .iter()
        .map(|(label, _)| (*label).into())
        .collect::<Vec<_>>();
    let Some(picked) = choose(source.name, &message, &labels) else {
        return;
    };
    match actions[picked].1 {
        0 => open_source(source.url),
        1 => public_catalog::browse(source.id, true),
        2 => public_catalog::browse(source.id, false),
        3 => import_age_table(),
        4 => add_atlas_pack(None),
        5 => public_catalog::browse_georoc(),
        6 => grab_current_view(),
        7 => public_catalog::fetch_geojson_url(),
        _ => {}
    }
}

fn import_age_table() {
    use crate::packs::age_table;
    let _pool = Pool::new();
    let source = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Choose a dated sample table") => Obj);
        panel_path(panel)
    };
    let Some(source) = source else { return };
    let options = age_table::FORMATS
        .iter()
        .map(|(_, name)| (*name).into())
        .collect::<Vec<_>>();
    let message = "Select the table’s field separator and decimal mark. The table needs sample ID, WGS84 coordinates, age, units, method, material and citation columns.";
    let Some(format) = choose("Table format", message, &options) else {
        return;
    };
    let panel = unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string("Save dated samples as an atlas pack") => Obj);
        let title = source.file_stem().unwrap_or_default().to_string_lossy();
        send!(panel, "setNameFieldStringValue:" => (), string(&format!("{title} – atlas pack")) => Obj);
        panel
    };
    let Some(destination) = panel_path(panel) else {
        return;
    };
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let label = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let id = format!(
        "earth-ages-{}",
        label
            .to_ascii_lowercase()
            .chars()
            .take(64)
            .collect::<String>()
    );
    match age_table::import(&source, &destination, &id, age_table::FORMATS[format].0) {
        Ok(pack) => {
            let first = pack
                .layers
                .iter()
                .flat_map(|layer| layer.dated_samples().into_iter().flatten())
                .next()
                .map(|sample| sample.site);
            if let Err(error) = install_atlas_pack(pack, None) {
                experiment_notice("Could not import dated samples", &error);
                return;
            }
            if let Some(point) = first {
                with_state(|state| {
                    state.center_imagery_site(point.lat, point.lon, 62.0);
                    state.selection = Selection::Point(point.lat, point.lon);
                });
            }
        }
        Err(error) => experiment_notice("Could not import dated samples", &error),
    }
}
