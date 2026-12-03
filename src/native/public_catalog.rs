use super::ffi::{Obj, Pool, class, send, string};
use super::http::Session;
use super::{
    Selection, choose, experiment_notice, install_atlas_pack, open_source, panel_path,
    show_source_records, text_input, with_state,
};
use crate::json::Value;
use crate::packs::public_data::{AUSTRALIA, MAX_RESPONSE_BYTES, PRODUCTS, Product, Response};
use std::io::Write;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone)]
struct Query {
    product: &'static Product,
    region: String,
    limit: usize,
    offset: usize,
}

enum Target {
    Product(Query),
    GeoJsonUrl { url: String, title: String },
}

pub(super) struct Pending {
    target: Target,
    url: String,
    receiver: Receiver<Result<Vec<u8>, String>>,
    _session: Session,
}

pub(super) fn browse(database: &str, live: bool) {
    let products: Vec<_> = PRODUCTS
        .iter()
        .filter(|product| product.database == database)
        .collect();
    let names = products
        .iter()
        .map(|product| product.name.into())
        .collect::<Vec<_>>();
    let Some(index) = choose("Publisher data levels", "Choose a record level.", &names) else {
        return;
    };
    let product = products[index];
    if !live {
        let _pool = Pool::new();
        let panel = unsafe {
            let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
            send!(panel, "setTitle:" => (), string("Open saved publisher response") => Obj);
            panel
        };
        if let Some(path) = panel_path(panel) {
            match Response::read(product, &path) {
                Ok(response) => review(&response, None),
                Err(error) => experiment_notice(product.name, &error),
            }
        }
        return;
    }
    let region = if product.is_australian() {
        let names = AUSTRALIA
            .iter()
            .map(|(_, name)| (*name).into())
            .collect::<Vec<_>>();
        let Some(index) = choose("Australian coverage", product.description, &names) else {
            return;
        };
        AUSTRALIA[index].0.to_owned()
    } else if let Some(coverage) = product.coverage() {
        let options = [coverage.name.into(), "Enter custom coverage…".into()];
        match choose("Publisher coverage", product.description, &options) {
            Some(0) => coverage.region.to_owned(),
            Some(1) => {
                let Some(region) =
                    text_input("Publisher coverage", coverage.prompt, coverage.region)
                else {
                    return;
                };
                region
            }
            _ => return,
        }
    } else {
        "all".into()
    };
    let limit = if product.supports_offset() || product.coverage().is_none() {
        let mut limits = vec![25, 100, 250];
        if product.default_count() != 25 {
            limits.insert(0, product.default_count());
        }
        let labels = limits
            .iter()
            .map(|size| format!("{size} records"))
            .collect::<Vec<_>>();
        let Some(index) = choose("Request publisher records", product.description, &labels) else {
            return;
        };
        limits[index]
    } else {
        product.default_count()
    };
    fetch(Query {
        product,
        region,
        limit,
        offset: 0,
    });
}

pub(super) fn fetch_direct(product_id: &str, region: String, limit: usize) {
    let product = match crate::packs::public_data::product(product_id) {
        Ok(product) => product,
        Err(error) => {
            experiment_notice("Public data request", &error);
            return;
        }
    };
    fetch(Query {
        product,
        region,
        limit: limit.clamp(1, 250),
        offset: 0,
    });
}

pub(super) fn fetch_geojson_url() {
    let Some(url) = text_input(
        "Fetch GeoJSON URL into Palikoi",
        "Enter an https:// URL returning GeoJSON (OGC API Features, ArcGIS f=geojson, or raw FeatureCollection).",
        "https://",
    ) else {
        return;
    };
    let url = url.trim().to_owned();
    if !url.starts_with("https://") || url.len() <= 10 || url.chars().any(char::is_whitespace) {
        experiment_notice("Fetch GeoJSON URL", "Enter a valid https:// URL.");
        return;
    }
    let Some(title) = text_input(
        "Layer name",
        "Enter a display title for this imported atlas layer.",
        "Imported map layer",
    ) else {
        return;
    };
    let title = if title.trim().is_empty() {
        "Imported map layer".to_owned()
    } else {
        title.trim().to_owned()
    };
    start_url_fetch(url, title);
}

fn start_url_fetch(url: String, title: String) {
    if with_state(|state| state.publisher_request.is_some()) {
        experiment_notice(
            "Publisher request",
            "A public data request is already in progress.",
        );
        return;
    }
    let _pool = Pool::new();
    let (sender, receiver) = mpsc::channel();
    let session = Session::new(1, 15.0, 45.0);
    if !session.fetch(
        &url,
        Some("application/geo+json, application/json"),
        15.0,
        MAX_RESPONSE_BYTES as usize,
        move |result| {
            let _ = sender.send(result);
        },
    ) {
        experiment_notice("Fetch GeoJSON URL", "Could not start the HTTPS request.");
        return;
    }
    let display = title.clone();
    with_state(|state| {
        state.publisher_request = Some(Pending {
            target: Target::GeoJsonUrl {
                url: url.clone(),
                title,
            },
            url,
            receiver,
            _session: session,
        });
        state.status = format!("Fetching {display}…");
    });
}

fn fetch(query: Query) {
    if with_state(|state| state.publisher_request.is_some()) {
        experiment_notice(
            "Publisher request",
            "A public data request is already in progress.",
        );
        return;
    }
    let _pool = Pool::new();
    let url = match query
        .product
        .query(&query.region, query.limit, query.offset)
    {
        Ok(url) => url,
        Err(error) => {
            experiment_notice(query.product.name, &error);
            return;
        }
    };
    let (sender, receiver) = mpsc::channel();
    let session = Session::new(1, 12.0, 35.0);
    if !session.fetch(
        &url,
        Some("application/json"),
        12.0,
        MAX_RESPONSE_BYTES as usize,
        move |result| {
            let _ = sender.send(result);
        },
    ) {
        experiment_notice(query.product.name, "Could not start the publisher request.");
        return;
    }
    let name = query.product.name;
    with_state(|state| {
        state.publisher_request = Some(Pending {
            target: Target::Product(query),
            url,
            receiver,
            _session: session,
        });
        state.status = format!("Fetching {name}…");
    });
}

pub(super) fn poll() -> bool {
    if !with_state(|state| state.publisher_request.is_some()) {
        return false;
    }
    let _pool = Pool::new();
    let modal = unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        send!(app, "modalWindow" => Obj)
    };
    if !modal.is_null() {
        return false;
    }
    let ready = with_state(|state| {
        let current = state.publisher_request.as_ref()?;
        let result = match current.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("Publisher request ended before returning data.".into())
            }
        };
        let pending = state.publisher_request.take()?;
        state.status.clear();
        Some((pending, result))
    });
    let Some((pending, result)) = ready else {
        return false;
    };
    match pending.target {
        Target::Product(query) => {
            match result.and_then(|raw| {
                let response = Response::parse(query.product, raw)?;
                response.matches_query(&query.region, query.limit)?;
                Ok(response)
            }) {
                Ok(response) => review(&response, Some((&pending.url, &query))),
                Err(error) => experiment_notice(query.product.name, &error),
            }
        }
        Target::GeoJsonUrl { url, title } => match result {
            Ok(raw) => import_downloaded_geojson(&url, &title, &raw),
            Err(error) => experiment_notice(&title, &error),
        },
    }
    true
}

fn import_downloaded_geojson(url: &str, title: &str, raw: &[u8]) {
    let digest = crate::packs::sha256_hex(raw);
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    let id = format!(
        "url-{}-{}",
        if slug.is_empty() { "layer" } else { slug },
        &digest[..12]
    );
    let Some(destination) = auto_pack_path(&id) else {
        experiment_notice(title, "Unable to locate the local Palikoi Packs folder.");
        return;
    };
    let scratch = std::env::temp_dir().join(format!(
        "palikoi-url-{}-{}.geojson",
        std::process::id(),
        &digest[..8]
    ));
    if let Err(error) = std::fs::write(&scratch, raw) {
        experiment_notice(title, &error.to_string());
        return;
    }
    let created = crate::ingest::formats::create("geojson", &scratch, &destination);
    let _ = std::fs::remove_file(&scratch);
    match created.and_then(|_| crate::packs::Pack::open(&destination)) {
        Ok(pack) => {
            let first = pack.layers.first().and_then(|layer| match layer.dataset() {
                Ok(crate::packs::Dataset::Vector(vector)) => vector
                    .features
                    .iter()
                    .find_map(|feature| vector.coordinates(feature.parts.first()?).next()),
                _ => None,
            });
            if let Err(error) = install_atlas_pack(pack, None) {
                experiment_notice(title, &error);
                return;
            }
            if let Some((lon, lat)) = first {
                with_state(|state| {
                    state.set_plate_view(false);
                    state.center_imagery_site(lat, lon, 30.0);
                    state.selection = Selection::Point(lat, lon);
                    state.status = format!("Grabbed {title} from {url}");
                });
            }
        }
        Err(error) => {
            let _ = std::fs::remove_dir_all(&destination);
            experiment_notice(title, &error);
        }
    }
}

enum ResponseAction {
    AutoPack,
    Select,
    Pack,
    Raw,
    Next(Query),
}

fn review(response: &Response, query: Option<(&str, &Query)>) {
    let mut actions = vec![("Save original publisher JSON…", ResponseAction::Raw)];
    if !response.records().is_empty() {
        actions.insert(0, ("Browse individual records…", ResponseAction::Select));
        if response.product.is_atlas_layer() {
            actions.insert(
                0,
                ("Choose folder & save as atlas layer…", ResponseAction::Pack),
            );
            actions.insert(
                0,
                (
                    "Add straight to Atlas (auto-save)",
                    ResponseAction::AutoPack,
                ),
            );
        }
    }
    let info = response.metadata();
    let matched = info.get("records_matched").and_then(Value::number);
    if let Some((_, query)) = query.filter(|(_, q)| q.product.supports_offset())
        && response.records().len() == query.limit
        && (matched.is_some_and(|n| n > (query.offset + query.limit) as f64)
            || matches!(info.get("publisher_has_more"), Some(Value::Bool(true))))
    {
        actions.push((
            "Request the next page…",
            ResponseAction::Next(Query {
                offset: query.offset + query.limit,
                ..query.clone()
            }),
        ));
    }
    let mut message = format!("{} publisher records returned.", response.records().len());
    if let Some(total) = matched {
        message.push_str(&format!(" Matches reported by publisher: {total}."));
    }
    if let Some(features) = info.get("atlas_features").and_then(Value::number)
        && features != response.records().len() as f64
    {
        message.push_str(&format!("\n{features} collection points in this page."));
    }
    if let Some(license) = info.get("license").and_then(Value::text) {
        message.push_str(&format!("\n{license}"));
    }
    let names = actions
        .iter()
        .map(|(name, _)| (*name).into())
        .collect::<Vec<_>>();
    while let Some(index) = choose(response.product.name, &message, &names) {
        match &actions[index].1 {
            ResponseAction::AutoPack => {
                save_pack_auto(response, query, None);
                return;
            }
            ResponseAction::Pack => {
                save_pack(response, query, None);
                return;
            }
            ResponseAction::Select => browse_records(response, query),
            ResponseAction::Raw => save_json(response.product.id, response.raw()),
            ResponseAction::Next(next) => {
                fetch(next.clone());
                return;
            }
        }
    }
}

fn browse_records(response: &Response, query: Option<(&str, &Query)>) {
    let names = (0..response.item_count())
        .map(|index| {
            if let Some(attributes) = response.earth_record(index) {
                return super::discipline_view::label(attributes);
            }
            if let Some(label) = response.metadata_label(index) {
                return label;
            }
            let row = &response.records()[index];
            let id = row.get("id").and_then(Value::text).unwrap_or("");
            if let Some(properties) = row
                .get("properties")
                .filter(|_| response.product.is_atlas_layer())
            {
                let sample = properties
                    .get("SAMPLE_ID")
                    .and_then(Value::text)
                    .unwrap_or(id);
                let area = properties.get("STATE").and_then(Value::text).unwrap_or("");
                let extra = properties
                    .get("AGE_MA")
                    .and_then(Value::number)
                    .map_or_else(String::new, |age| format!(" · {age} Ma"));
                let locator = id.rsplit_once('.').map_or(id, |(_, suffix)| suffix);
                format!("{sample} · {area}{extra} · {locator}")
            } else {
                let title = row.get("title").and_then(Value::text).unwrap_or(id);
                let label = title.chars().take(155).collect::<String>();
                format!("{label} [{id}]")
            }
        })
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "Publisher records",
        "Select an individual record for full metadata.",
        &names,
    ) else {
        return;
    };
    if let Some(attributes) = response.earth_record(index) {
        if super::discipline_view::inspect(attributes, true) {
            save_pack(response, query, Some(index));
        }
        return;
    }
    let row = &response.records()[index];
    if response.metadata_label(index).is_some() {
        show_source_records(
            "Publisher record metadata",
            &names[index],
            &row.encode_pretty(),
        );
        return;
    }
    let label = row
        .get("metadata")
        .and_then(|v| v.get("label_url"))
        .and_then(Value::text)
        .filter(|url| url.starts_with("https://") && !url.chars().any(char::is_whitespace));
    let mut options = vec!["View or copy full metadata…".into()];
    let mut data_files = Vec::new();
    if response.product.is_atlas_layer() {
        options.push("Add this record as an atlas layer…".into());
    } else {
        if label.is_some() {
            options.push("Open PDS4 product label ↗".into());
        }
        data_files = crate::packs::literature::array(
            row.get("properties").unwrap_or(&Value::Null),
            "ops:Data_File_Info.ops:file_ref",
        )
        .iter()
        .filter_map(Value::text)
        .filter(|url| url.starts_with("https://") && !url.chars().any(char::is_whitespace))
        .collect();
        if !data_files.is_empty() {
            options.push("Choose an original data file ↗".into());
        }
    }
    match choose("Selected publisher record", &names[index], &options) {
        Some(0) => show_source_records(
            "Publisher record metadata",
            &names[index],
            &row.encode_pretty(),
        ),
        Some(1) if response.product.is_atlas_layer() => save_pack(response, query, Some(index)),
        Some(1) if label.is_some() => {
            if let Some(url) = label {
                open_source(url);
            }
        }
        Some(_) if !data_files.is_empty() => {
            let names = data_files
                .iter()
                .map(|url| url.rsplit('/').next().unwrap_or(url).to_string())
                .collect::<Vec<_>>();
            if let Some(file) = choose(
                "Publisher data files",
                "The archive provides the original file in its published format.",
                &names,
            ) {
                open_source(data_files[file]);
            }
        }
        _ => {}
    }
}

fn auto_pack_path(id: &str) -> Option<std::path::PathBuf> {
    let base = crate::packs::configuration_directory()?.join("Packs");
    std::fs::create_dir_all(&base).ok()?;
    let candidate = base.join(id);
    if !candidate.exists() {
        return Some(candidate);
    }
    for n in 2..1000 {
        let next = base.join(format!("{id}-{n}"));
        if !next.exists() {
            return Some(next);
        }
    }
    None
}

fn save_pack_auto(response: &Response, query: Option<(&str, &Query)>, index: Option<usize>) {
    let suffix = index.map_or_else(String::new, |i| format!("-record-{}", i + 1));
    let id = format!(
        "{}-{}{}",
        response.product.id,
        &response.digest[..12],
        suffix
    );
    let Some(path) = auto_pack_path(&id) else {
        save_pack(response, query, index);
        return;
    };
    write_and_install_pack(response, query, index, &id, &path);
}

fn save_pack(response: &Response, query: Option<(&str, &Query)>, index: Option<usize>) {
    let suffix = index.map_or_else(String::new, |i| format!("-record-{}", i + 1));
    let id = format!(
        "{}-{}{}",
        response.product.id,
        &response.digest[..12],
        suffix
    );
    let Some(path) = save_path("Save a new offline atlas layer", &id) else {
        return;
    };
    write_and_install_pack(response, query, index, &id, &path);
}

fn write_and_install_pack(
    response: &Response,
    query: Option<(&str, &Query)>,
    index: Option<usize>,
    id: &str,
    path: &std::path::Path,
) {
    match response.to_pack(path, id, index, query.map(|(url, _)| url)) {
        Ok(pack) => {
            if let Err(error) = install_atlas_pack(pack, None) {
                experiment_notice("Open publisher data", &error);
                return;
            }
            if let Some((lat, lon)) =
                response.coordinate(index.unwrap_or(0), query.map(|(_, q)| q.region.as_str()))
            {
                with_state(|state| {
                    state.set_plate_view(false);
                    let zoom = match response.product.id {
                        "bgs-boreholes" => 1700.0,
                        "bgs-rock-specimens" => 350.0,
                        "usgs-earthquakes" => 18.0,
                        _ if index.is_some() || response.product.coverage().is_some() => 62.0,
                        _ => 8.0,
                    };
                    state.center_imagery_site(lat, lon, zoom);
                    state.selection = Selection::Point(lat, lon);
                });
            }
        }
        Err(error) => experiment_notice("Could not save the selected record(s)", &error),
    }
}

fn save_json(name: &str, bytes: &[u8]) {
    if let Some(path) = save_path("Save original publisher JSON", &format!("{name}.json"))
        && let Err(error) = crate::export::atomic_write(&path, |file| file.write_all(bytes))
    {
        experiment_notice("Could not save publisher JSON", &error.to_string());
    }
}

pub(super) fn browse_georoc() {
    use crate::packs::georoc::{FILES, import};
    let names = FILES
        .iter()
        .map(|file| file.title.into())
        .collect::<Vec<_>>();
    let Some(index) = choose(
        "GEOROC petrology files",
        "Anatolia–Iran Belt · DIGIS Team 2026, compilation v13.0 · CC BY-SA 4.0",
        &names,
    ) else {
        return;
    };
    let file = &FILES[index];
    let actions = [
        "Open publisher file and terms ↗".into(),
        "Add selected CSV records as an atlas layer…".into(),
    ];
    match choose(file.title, file.name, &actions) {
        Some(0) => open_source(file.doi),
        Some(1) => {
            let _pool = Pool::new();
            let panel = unsafe {
                let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
                send!(panel, "setTitle:" => (), string("Open original GEOROC CSV") => Obj);
                panel
            };
            let Some(path) = panel_path(panel) else {
                return;
            };
            let Some(page) = text_input(
                "GEOROC record page",
                "Enter the first data row and number of rows, separated by a comma.",
                "1,25",
            ) else {
                return;
            };
            let Some((first, count)) = page.split_once(',').and_then(|(a, b)| {
                a.trim()
                    .parse::<usize>()
                    .ok()
                    .zip(b.trim().parse::<usize>().ok())
            }) else {
                experiment_notice(file.title, "Enter a one-based data row and a record count.");
                return;
            };
            let id = format!("georoc-anatolia-iran-{}-{first}-{count}", index + 1);
            let Some(destination) = save_path("Save GEOROC records as a local atlas pack", &id)
            else {
                return;
            };
            match import(&path, &destination, &id, (first, count), Some(file)) {
                Ok(pack) => {
                    let site = pack.layers.first().and_then(|layer| match layer.dataset() {
                        Ok(crate::packs::Dataset::Vector(vector)) => vector
                            .features
                            .iter()
                            .find_map(|feature| vector.coordinates(feature.parts.first()?).next()),
                        _ => None,
                    });
                    if let Err(error) = install_atlas_pack(pack, None) {
                        experiment_notice(file.title, &error);
                        return;
                    }
                    if let Some((lon, lat)) = site {
                        with_state(|state| {
                            state.center_imagery_site(lat, lon, 30.0);
                            state.selection = Selection::Point(lat, lon);
                        });
                    }
                }
                Err(error) => experiment_notice(file.title, &error),
            }
        }
        _ => {}
    }
}

fn save_path(title: &str, name: &str) -> Option<std::path::PathBuf> {
    let _pool = Pool::new();
    unsafe {
        let panel = send!(class(c"NSSavePanel"), "savePanel" => Obj);
        send!(panel, "setTitle:" => (), string(title) => Obj);
        send!(panel, "setNameFieldStringValue:" => (), string(name) => Obj);
        panel_path(panel)
    }
}
