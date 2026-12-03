use crate::crystal::Crystal;
use crate::geometry::Vec3;
use crate::json::Value;
use crate::raster::Raster;
use crate::science::{MODEL, Run, Scenario};

pub(crate) mod viewer;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const COLUMNS: [&str; 7] = [
    "elapsed_h",
    "total_calcium_mol_kgw",
    "total_inorganic_carbon_mol_kgw",
    "remaining_calcite_mol_kgw",
    "net_dissolution_mol_kgw",
    "calcite_saturation_index",
    "model",
];

type Parameter = (&'static str, &'static str, fn(&Scenario) -> f64);
pub const PARAMETERS: [Parameter; 8] = [
    ("ph", "pH", |s| s.ph),
    ("calcium_molkg", "Calcium (mol/kg water)", |s| s.calcium),
    ("carbon_molkg", "Inorganic carbon (mol/kg water)", |s| {
        s.carbon
    }),
    (
        "ionic_strength_molkg",
        "Ionic strength (mol/kg water)",
        |s| s.ionic_strength,
    ),
    ("calcite_molkg", "Initial calcite (mol/kg water)", |s| {
        s.calcite
    }),
    ("area_m2kg", "Reactive area (m2/kg water)", |s| s.area),
    ("rate_molm2s", "Rate constant (mol/m2/s)", |s| s.rate),
    ("duration_h", "Duration (hours)", |s| s.hours),
];

pub fn scenario_fields(scenario: Scenario) -> Value {
    Value::Object(
        PARAMETERS
            .iter()
            .map(|(key, _, getter)| ((*key).into(), getter(&scenario).into()))
            .collect(),
    )
}

pub fn parse_scenario(value: &Value) -> Result<Scenario, String> {
    apply_scenario_inputs(value, Scenario::default())
}

pub fn apply_scenario_inputs(value: &Value, defaults: Scenario) -> Result<Scenario, String> {
    let Value::Object(fields) = value else {
        return Err("Provide an input JSON object.".into());
    };
    let mut supplied = [0.0; PARAMETERS.len()];
    for (index, (key, _, getter)) in PARAMETERS.iter().enumerate() {
        supplied[index] = match fields.get(*key) {
            None => getter(&defaults),
            Some(value) => value
                .number()
                .ok_or_else(|| format!("{key} must be a number."))?,
        };
    }
    if let Some(extra) = fields.keys().find(|key| {
        !PARAMETERS
            .iter()
            .any(|(candidate, _, _)| *candidate == key.as_str())
    }) {
        return Err(format!("Unknown model parameter {extra}."));
    }
    let [
        ph,
        calcium,
        carbon,
        ionic_strength,
        calcite,
        area,
        rate,
        hours,
    ] = supplied;
    Scenario {
        ph,
        calcium,
        carbon,
        ionic_strength,
        calcite,
        area,
        rate,
        hours,
    }
    .validate()
    .map_err(|e| e.to_string())
}

pub fn run_json(run: &Run) -> Value {
    Value::object([
        ("model", run.model().into()),
        ("app_version", env!("CARGO_PKG_VERSION").into()),
        ("inputs", scenario_fields(run.input)),
        (
            "columns",
            Value::Array(COLUMNS[..6].iter().map(|k| (*k).into()).collect()),
        ),
        (
            "points",
            Value::Array(
                run.points
                    .iter()
                    .map(|p| {
                        Value::Array(vec![
                            p.hours.into(),
                            p.calcium.into(),
                            p.carbon.into(),
                            p.remaining_calcite.into(),
                            p.dissolved.into(),
                            p.species.si().map_or(Value::Null, Value::Number),
                        ])
                    })
                    .collect(),
            ),
        ),
        (
            "species",
            Value::object([
                ("unit", "mol/kg water".into()),
                (
                    "columns",
                    Value::Array(
                        [
                            "free_calcium",
                            "dissolved_co2",
                            "bicarbonate",
                            "carbonate",
                            "calcium_carbonate",
                            "calcium_bicarbonate",
                            "calcium_hydroxide",
                        ]
                        .into_iter()
                        .map(Value::from)
                        .collect(),
                    ),
                ),
                (
                    "rows",
                    Value::Array(
                        run.points
                            .iter()
                            .map(|p| {
                                let s = p.species;
                                Value::Array(
                                    [
                                        s.free_calcium,
                                        s.dissolved_co2,
                                        s.bicarbonate,
                                        s.carbonate,
                                        s.calcium_carbonate,
                                        s.calcium_bicarbonate,
                                        s.calcium_hydroxide,
                                    ]
                                    .into_iter()
                                    .map(Value::from)
                                    .collect(),
                                )
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
        (
            "max_calcium_balance_residual_molkg",
            run.points
                .iter()
                .map(|p| (p.calcium - p.species.total_calcium()).abs())
                .fold(0.0, f64::max)
                .into(),
        ),
    ])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Csv,
    Xlsx,
    Pdf,
    Json,
    Avi,
    Obj,
}

impl Format {
    pub fn for_path(path: &Path) -> Result<Self, String> {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("csv") => Ok(Self::Csv),
            Some("xlsx") => Ok(Self::Xlsx),
            Some("pdf") => Ok(Self::Pdf),
            Some("json") => Ok(Self::Json),
            Some("avi") => Ok(Self::Avi),
            Some("obj") => Ok(Self::Obj),
            _ => Err("Use a .csv, .xlsx, .pdf, .json, .avi, or .obj extension.".into()),
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Xlsx => "xlsx",
            Self::Pdf => "pdf",
            Self::Json => "json",
            Self::Avi => "avi",
            Self::Obj => "obj",
        }
    }
}

pub fn save(path: &Path, format: Format, run: &Run, crystal: &Crystal) -> io::Result<()> {
    atomic_write(path, |out| match format {
        Format::Csv => out.write_all(csv(run).as_bytes()),
        Format::Xlsx => out.write_all(&xlsx(run)),
        Format::Pdf => out.write_all(&pdf(run)?),
        Format::Json => {
            out.write_all(run_json(run).encode().as_bytes())?;
            out.write_all(b"\n")
        }
        Format::Avi => video(out, run),
        Format::Obj => crystal_obj(out, crystal),
    })
}

pub(crate) fn csv_text(value: &str) -> String {
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}

pub(crate) fn atomic_write(
    path: &Path,
    work: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    atomic_save(path, true, work)
}

pub(crate) fn atomic_create(
    path: &Path,
    work: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    atomic_save(path, false, work)
}

fn atomic_save(
    path: &Path,
    replace: bool,
    work: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    let in_dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temp = in_dir.join(format!(
        ".palikoi-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let mut output = BufWriter::new(file);
    let result = work(&mut output)
        .and_then(|()| output.flush())
        .and_then(|()| sync_output(output.get_ref()));
    drop(output);
    let result = result.and_then(|()| {
        if replace {
            fs::rename(&temp, path)
        } else {
            fs::hard_link(&temp, path)
        }
    });
    if !replace || result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    // The new name has already committed. Some filesystems do not support directory flushes.
    #[cfg(unix)]
    if result.is_ok() {
        let _ = File::open(in_dir).and_then(|directory| sync_output(&directory));
    }
    result
}

fn sync_output(file: &File) -> io::Result<()> {
    let result = file.sync_all();
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        unsafe extern "C" {
            fn fsync(fd: std::ffi::c_int) -> std::ffi::c_int;
        }
        const ENOTTY: i32 = 25;
        const ENOTSUP: i32 = 45;
        if result
            .as_ref()
            .is_err_and(|err| matches!(err.raw_os_error(), Some(ENOTTY | ENOTSUP)))
        {
            // Rust uses F_FULLFSYNC on macOS. Network volumes may only support plain fsync.
            // The descriptor remains open through this call.
            while unsafe { fsync(file.as_raw_fd()) } != 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
            return Ok(());
        }
    }
    result
}

fn csv(run: &Run) -> String {
    let mut csv = COLUMNS.join(",");
    for (key, _, _) in PARAMETERS {
        let _ = write!(csv, ",input_{key}");
    }
    csv.push('\n');
    for p in &run.points {
        let si = p
            .species
            .si()
            .map(|si| format!("{si:.10}"))
            .unwrap_or_default();
        let _ = write!(
            csv,
            "{:.10},{:.12},{:.12},{:.12},{:.12},{si},{MODEL}",
            p.hours, p.calcium, p.carbon, p.remaining_calcite, p.dissolved
        );
        for (_, _, getter) in PARAMETERS {
            let _ = write!(csv, ",{}", getter(&run.input));
        }
        csv.push('\n');
    }
    csv
}

fn xlsx(run: &Run) -> Vec<u8> {
    let mut sheet = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="6" width="24" customWidth="1"/><col min="7" max="7" width="28" customWidth="1"/></cols><sheetData>"#,
    );
    sheet.push_str("<row r=\"1\">");
    for (i, key) in COLUMNS.iter().enumerate() {
        cell(&mut sheet, i, 1, Some(key), None);
    }
    sheet.push_str("</row>");
    for (index, p) in run.points.iter().enumerate() {
        let row = index + 2;
        let _ = write!(sheet, "<row r=\"{row}\">");
        for (i, value) in [
            Some(p.hours),
            Some(p.calcium),
            Some(p.carbon),
            Some(p.remaining_calcite),
            Some(p.dissolved),
            p.species.si(),
        ]
        .into_iter()
        .enumerate()
        {
            cell(&mut sheet, i, row, None, value);
        }
        cell(&mut sheet, 6, row, Some(MODEL), None);
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");

    let mut settings = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cols><col min="1" max="1" width="34" customWidth="1"/><col min="2" max="2" width="28" customWidth="1"/></cols><sheetData>"#,
    );
    for (index, (key, _, getter)) in PARAMETERS.iter().enumerate() {
        let row = index + 1;
        let _ = write!(settings, "<row r=\"{row}\">");
        cell(&mut settings, 0, row, Some(key), None);
        cell(&mut settings, 1, row, None, Some(getter(&run.input)));
        settings.push_str("</row>");
    }
    settings.push_str("</sheetData></worksheet>");

    zip_store(&[
        ("[Content_Types].xml", br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#),
        ("_rels/.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="xl/workbook.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument"/></Relationships>"#),
        ("xl/workbook.xml", br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Trajectory" sheetId="1" r:id="rId1"/><sheet name="Inputs" sheetId="2" r:id="rId2"/></sheets></workbook>"#),
        ("xl/_rels/workbook.xml.rels", br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Target="worksheets/sheet1.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"/><Relationship Id="rId2" Target="worksheets/sheet2.xml" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet"/></Relationships>"#),
        ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ("xl/worksheets/sheet2.xml", settings.as_bytes()),
    ])
}

fn cell(sheet: &mut String, column: usize, row: usize, text: Option<&str>, numeric: Option<f64>) {
    let address = char::from(b'A' + column as u8);
    if let Some(text) = text {
        let text = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = write!(
            sheet,
            "<c r=\"{address}{row}\" t=\"inlineStr\"><is><t>{text}</t></is></c>"
        );
    } else if let Some(number) = numeric {
        let _ = write!(sheet, "<c r=\"{address}{row}\"><v>{number}</v></c>");
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb88320 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

fn u16_bytes(out: &mut Vec<u8>, number: u16) {
    out.extend(number.to_le_bytes());
}
fn u32_bytes(out: &mut Vec<u8>, number: u32) {
    out.extend(number.to_le_bytes());
}

fn zip_store(parts: &[(&str, &[u8])]) -> Vec<u8> {
    const DATE_1980_01_01: u16 = 0x21;
    let mut file = Vec::new();
    let mut central = Vec::new();
    for (name, bytes) in parts {
        let offset = file.len() as u32;
        let crc = crc32(bytes);
        let size = bytes.len() as u32;
        u32_bytes(&mut file, 0x04034b50);
        for field in [20, 0, 0, 0, DATE_1980_01_01] {
            u16_bytes(&mut file, field);
        }
        for field in [crc, size, size] {
            u32_bytes(&mut file, field);
        }
        for field in [name.len() as u16, 0] {
            u16_bytes(&mut file, field);
        }
        file.extend(name.as_bytes());
        file.extend(*bytes);

        u32_bytes(&mut central, 0x02014b50);
        for field in [20, 20, 0, 0, 0, DATE_1980_01_01] {
            u16_bytes(&mut central, field);
        }
        for field in [crc, size, size] {
            u32_bytes(&mut central, field);
        }
        for field in [name.len() as u16, 0, 0, 0, 0] {
            u16_bytes(&mut central, field);
        }
        for field in [0, offset] {
            u32_bytes(&mut central, field);
        }
        central.extend(name.as_bytes());
    }
    let offset = file.len() as u32;
    file.extend(&central);
    u32_bytes(&mut file, 0x06054b50);
    for field in [0, 0, parts.len() as u16, parts.len() as u16] {
        u16_bytes(&mut file, field);
    }
    for field in [central.len() as u32, offset] {
        u32_bytes(&mut file, field);
    }
    u16_bytes(&mut file, 0);
    file
}

fn pdf(run: &Run) -> io::Result<Vec<u8>> {
    let final_point = run.points.last().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "A PDF export needs a final calcite frame.",
        )
    })?;
    let mut content = String::from("0.05 0.08 0.11 rg 0 700 612 92 re f\n0.94 0.96 1 rg\n");
    pdf_text(&mut content, 48., 744., 25., "Palikoi");
    pdf_text(&mut content, 48., 722., 12., "Buffered calcite reaction");
    content.push_str("0.08 0.11 0.14 rg\n");
    pdf_text(&mut content, 48., 661., 11., MODEL);
    pdf_text(
        &mut content,
        48.,
        640.,
        11.,
        "25 degrees C with fixed pH and ionic strength.",
    );
    for (i, (key, label, getter)) in PARAMETERS.iter().enumerate() {
        let value = getter(&run.input);
        let value = if *key == "rate_molm2s" {
            format!("{value:e}")
        } else {
            value.to_string()
        };
        pdf_text(
            &mut content,
            48.,
            606. - i as f64 * 20.0,
            11.,
            &format!("{label}    {value}"),
        );
    }
    pdf_text(
        &mut content,
        48.,
        419.,
        14.,
        "Net dissolved calcite (mmol/kg water)",
    );
    content.push_str("0.66 0.72 0.76 RG 0.55 w 54 190 m 54 389 l 555 389 l 555 190 l h S\n");
    content.push_str("0.62 0.27 0.11 RG 2 w\n");
    let (minimum, maximum) = trajectory_range(run);
    for (index, p) in run.points.iter().enumerate() {
        let x = 54. + 501. * p.hours / run.input.hours;
        let y = 190. + 199. * (p.dissolved - minimum) / (maximum - minimum);
        let _ = writeln!(
            content,
            "{x:.2} {y:.2} {}",
            if index == 0 { "m" } else { "l" }
        );
    }
    content.push_str("S\n0.08 0.11 0.14 rg\n");
    pdf_text(&mut content, 54., 172., 10., "0 h");
    pdf_text(
        &mut content,
        497.,
        172.,
        10.,
        &format!("{:.2} h", run.input.hours),
    );
    pdf_text(
        &mut content,
        48.,
        133.,
        10.,
        &format!(
            "Scale {:.4} to {:.4} mmol/kg water",
            minimum * 1000.,
            maximum * 1000.
        ),
    );
    pdf_text(&mut content, 48., 111., 10., &{
        let index = final_point
            .species
            .si()
            .map_or_else(|| "undefined".into(), |value| format!("{value:+.4}"));
        format!(
            "Final net extent {:+.4} mmol/kg water   |   Calcite SI {index}",
            final_point.dissolved * 1000.
        )
    });
    pdf_text(
        &mut content,
        48.,
        91.,
        10.,
        "Source constants and numerical method are documented in the project's Methods wiki.",
    );
    pdf_text(
        &mut content,
        48.,
        63.,
        10.,
        &format!("Palikoi {}", env!("CARGO_PKG_VERSION")),
    );

    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Length {} >>\nstream\n{}endstream", content.len(), content),
    ];
    let mut body = String::from("%PDF-1.4\n");
    let mut offsets = Vec::from([0]);
    for (index, object) in objects.iter().enumerate() {
        offsets.push(body.len());
        let _ = writeln!(body, "{} 0 obj\n{object}\nendobj", index + 1);
    }
    let start = body.len();
    let _ = writeln!(body, "xref\n0 {}\n0000000000 65535 f ", offsets.len());
    for offset in offsets.iter().skip(1) {
        let _ = writeln!(body, "{offset:010} 00000 n ");
    }
    let _ = writeln!(
        body,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF",
        offsets.len()
    );
    Ok(body.into_bytes())
}

fn pdf_text(out: &mut String, x: f64, y: f64, size: f64, message: &str) {
    let message = message
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)");
    let _ = writeln!(out, "BT /F1 {size} Tf {x} {y} Td ({message}) Tj ET");
}

pub fn trajectory_range(run: &Run) -> (f64, f64) {
    let minimum = run.points.iter().map(|p| p.dissolved).fold(0., f64::min);
    let maximum = run.points.iter().map(|p| p.dissolved).fold(0., f64::max);
    let padding = (maximum - minimum).max(1e-8) * 0.10;
    (minimum - padding, maximum + padding)
}

fn video(out: &mut impl Write, run: &Run) -> io::Result<()> {
    const WIDTH: u32 = 640;
    const HEIGHT: u32 = 360;
    const FPS: u32 = 15;
    const FRAMES: u32 = 60;
    let bytes_per_frame = WIDTH * HEIGHT * 3;
    let mut avih = Vec::new();
    for value in [
        1_000_000 / FPS,
        bytes_per_frame * FPS,
        0,
        0x10,
        FRAMES,
        0,
        1,
        bytes_per_frame,
        WIDTH,
        HEIGHT,
        0,
        0,
        0,
        0,
    ] {
        u32_bytes(&mut avih, value);
    }
    let mut strh = b"vidsDIB ".to_vec();
    u32_bytes(&mut strh, 0);
    u16_bytes(&mut strh, 0);
    u16_bytes(&mut strh, 0);
    for value in [0, 1, FPS, 0, FRAMES, bytes_per_frame, u32::MAX, 0] {
        u32_bytes(&mut strh, value);
    }
    for value in [0, 0, WIDTH as u16, HEIGHT as u16] {
        u16_bytes(&mut strh, value);
    }
    let mut strf = Vec::new();
    for value in [40, WIDTH, HEIGHT] {
        u32_bytes(&mut strf, value);
    }
    u16_bytes(&mut strf, 1);
    u16_bytes(&mut strf, 24);
    for value in [0, bytes_per_frame, 0, 0, 0, 0] {
        u32_bytes(&mut strf, value);
    }
    let mut hdrl = b"hdrl".to_vec();
    hdrl.extend(avi_chunk(b"avih", &avih));
    let mut strl = b"strl".to_vec();
    strl.extend(avi_chunk(b"strh", &strh));
    strl.extend(avi_chunk(b"strf", &strf));
    hdrl.extend(avi_chunk(b"LIST", &strl));
    let hdrl = avi_chunk(b"LIST", &hdrl);
    let movi_size = 4 + FRAMES * (8 + bytes_per_frame);
    let index_size = FRAMES * 16;
    out.write_all(b"RIFF")?;
    out.write_all(&(4 + hdrl.len() as u32 + 8 + movi_size + 8 + index_size).to_le_bytes())?;
    out.write_all(b"AVI ")?;
    out.write_all(&hdrl)?;
    out.write_all(b"LIST")?;
    out.write_all(&movi_size.to_le_bytes())?;
    out.write_all(b"movi")?;
    let mut index = Vec::new();
    for frame in 0..FRAMES {
        let progress = f64::from(frame) / f64::from(FRAMES - 1);
        let image = timeline_frame(WIDTH as usize, HEIGHT as usize, run, progress);
        out.write_all(b"00db")?;
        out.write_all(&bytes_per_frame.to_le_bytes())?;
        let mut row = Vec::with_capacity(WIDTH as usize * 3);
        for y in (0..HEIGHT as usize).rev() {
            row.clear();
            let pixels = &image.rgba[y * WIDTH as usize * 4..(y + 1) * WIDTH as usize * 4];
            for px in pixels.as_chunks::<4>().0 {
                row.extend([px[2], px[1], px[0]]);
            }
            out.write_all(&row)?;
        }
        index.extend(b"00db");
        for value in [0x10, 4 + frame * (8 + bytes_per_frame), bytes_per_frame] {
            u32_bytes(&mut index, value);
        }
    }
    out.write_all(&avi_chunk(b"idx1", &index))
}

fn avi_chunk(id: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    u32_bytes(&mut out, data.len() as u32);
    out.extend(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
    out
}

fn timeline_frame(width: usize, height: usize, run: &Run, progress: f64) -> Raster {
    let mut image = Raster::new(width, height, [8, 14, 23, 255]);
    let left = 44.;
    let right = width as f64 - 35.;
    let top = 55.;
    let bottom = height as f64 - 47.;
    for i in 0..=6 {
        let y = top + (bottom - top) * f64::from(i) / 6.;
        image.line((left, y), (right, y), 0.74, [36, 48, 64, 255]);
    }
    let (minimum, maximum) = trajectory_range(run);
    let xy = |p: &crate::science::Point| {
        (
            left + (right - left) * p.hours / run.input.hours,
            bottom - (bottom - top) * (p.dissolved - minimum) / (maximum - minimum),
        )
    };
    let exact = progress * (run.points.len() - 1) as f64;
    let last = exact.floor() as usize;
    for pair in run.points.windows(2).take(last) {
        image.line(xy(&pair[0]), xy(&pair[1]), 2., [234, 162, 116, 255]);
    }
    let a = xy(&run.points[last]);
    let b = xy(&run.points[(last + 1).min(run.points.len() - 1)]);
    let t = exact.fract();
    let cursor = (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1));
    image.line(a, cursor, 2., [234, 162, 116, 255]);
    image.line(
        (cursor.0, top),
        (cursor.0, bottom),
        0.73,
        [83, 106, 129, 255],
    );
    image.disk(cursor.0, cursor.1, 5., [239, 187, 150, 255]);
    image.line(
        (left, height as f64 - 27.),
        (cursor.0, height as f64 - 27.),
        1.3,
        [234, 162, 116, 255],
    );
    image
}

fn crystal_obj(out: &mut impl Write, crystal: &Crystal) -> io::Result<()> {
    writeln!(
        out,
        "# Palikoi. Coordinates in angstroms.\n# {}",
        crate::crystal::SOURCE
    )?;
    let octahedron = [
        Vec3(1., 0., 0.),
        Vec3(0., 1., 0.),
        Vec3(-1., 0., 0.),
        Vec3(0., -1., 0.),
        Vec3(0., 0., 1.),
        Vec3(0., 0., -1.),
    ];
    for (index, atom) in crystal.atoms.iter().enumerate() {
        writeln!(out, "o {}_{}", atom.element.symbol(), index + 1)?;
        for direction in octahedron {
            let p = atom.position + direction * atom.element.render_radius();
            writeln!(out, "v {:.8} {:.8} {:.8}", p.0, p.1, p.2)?;
        }
        let first = index * 6 + 1;
        for [a, b, c] in [
            [0, 1, 4],
            [1, 2, 4],
            [2, 3, 4],
            [3, 0, 4],
            [1, 0, 5],
            [2, 1, 5],
            [3, 2, 5],
            [0, 3, 5],
        ] {
            writeln!(out, "f {} {} {}", first + a, first + b, first + c)?;
        }
    }
    let start = crystal.atoms.len() * 6 + 1;
    writeln!(out, "o Bonds")?;
    for atom in &crystal.atoms {
        writeln!(
            out,
            "v {:.8} {:.8} {:.8}",
            atom.position.0, atom.position.1, atom.position.2
        )?;
    }
    for &(a, b) in &crystal.bonds {
        writeln!(out, "l {} {}", start + a, start + b)?;
    }
    Ok(())
}
