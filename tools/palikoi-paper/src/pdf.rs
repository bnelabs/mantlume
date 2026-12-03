use crate::figures::Figure;
use crate::layout::Manuscript;
use crate::manuscript::{Element, PAGE_HEIGHT, PAGE_MARGIN, PAGE_WIDTH, PRINT_WIDTH, Role, widths};
use crate::references::Run;
use crate::{Bundle, Result};
use backend::annotation::LinkAnnotation;
use backend::geom::{PathBuilder, Point, Rect, Size, Transform};
use backend::page::PageSettings;
use backend::text::{Font, TextDirection};
use craft_math::{MNode, math};
use craft_pdf::write::svg;
use craft_pdf::write::{self, Metadata, Writer, backend};
use resvg::usvg::fontdb::{Database, Family, Query, Style, Weight};

const BOTTOM: f32 = PAGE_HEIGHT - PAGE_MARGIN;
const INK: [u8; 3] = [19, 25, 30];
const MUTED: [u8; 3] = [71, 85, 92];
const LINK: [u8; 3] = [20, 75, 100];
const LINE: [u8; 3] = [194, 202, 208];

pub(crate) fn export_figures(
    figures: &[Figure],
    bundle: &mut Bundle,
) -> Result<Vec<svg::Document>> {
    if figures.is_empty() {
        return Ok(Vec::new());
    }
    let mut options = svg::usvg::Options {
        font_family: "Arial".into(),
        ..Default::default()
    };
    options.fontdb_mut().load_system_fonts();
    figures
        .iter()
        .map(|figure| {
            let vector = svg::Document::parse(
                figure.svg.as_bytes(),
                svg::Limits::default(),
                svg::usvg::Options {
                    font_family: options.font_family.clone(),
                    fontdb: options.fontdb.clone(),
                    ..Default::default()
                },
            )?;
            let (width, height) = figure.point_size(504.0, 700.0)?;
            let bytes = write::guard(|| -> Result<Vec<u8>> {
                let mut writer = Writer::new(
                    backend::SerializeSettings {
                        configuration: write::configuration(
                            backend::configure::PdfVersion::Pdf15,
                            None,
                        )?,
                        ..Default::default()
                    },
                    Metadata {
                        title: Some(figure.title.clone()),
                        creator: "Palikoi Paper".into(),
                        ..Default::default()
                    },
                );
                let mut page = writer
                    .document_mut()
                    .start_page_with(PageSettings::from_wh(width, height).unwrap());
                let mut surface = page.surface();
                vector.draw(
                    &mut surface,
                    Size::from_wh(width, height).unwrap(),
                    svg::SvgSettings::default(),
                )?;
                surface.finish();
                page.finish();
                Ok(writer.finish()?)
            })?;
            bundle.write(&figure.pdf_file(), &bytes)?;
            Ok(vector)
        })
        .collect()
}

struct Typeface {
    font: Font,
    bytes: Vec<u8>,
    index: u32,
}

impl Typeface {
    fn read(db: &Database, names: &[Family<'_>], style: Style, weight: Weight) -> Option<Self> {
        let id = db.query(&Query {
            families: names,
            weight,
            style,
            ..Default::default()
        })?;
        db.with_face_data(id, |bytes, index| {
            Some(Self {
                font: write::font(bytes, index, None).ok()?,
                bytes: bytes.to_vec(),
                index,
            })
        })
        .flatten()
    }
}

#[derive(Clone)]
struct Span {
    text: String,
    face: usize,
    size: f32,
    width: f32,
    link: Option<String>,
}

type Row = Vec<Span>;

struct Fonts {
    faces: Vec<Typeface>,
}

impl Fonts {
    fn system() -> Result<Self> {
        let mut db = Database::new();
        db.load_system_fonts();
        let serif = [
            Family::Name("Times New Roman"),
            Family::Name("Liberation Serif"),
            Family::Name("Georgia"),
            Family::Name("DejaVu Serif"),
            Family::Serif,
        ];
        let mut faces = [
            (Style::Normal, Weight::NORMAL),
            (Style::Normal, Weight::BOLD),
            (Style::Italic, Weight::NORMAL),
        ]
        .into_iter()
        .map(|(style, weight)| {
            Typeface::read(&db, &serif, style, weight)
                .or_else(|| Typeface::read(&db, &serif, Style::Normal, Weight::NORMAL))
                .ok_or("Choose a host with an embeddable serif font for PDF export.")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
        for name in [
            "STIX Two Math",
            "STIXGeneral",
            "DejaVu Sans",
            "Arial Unicode MS",
            "Arial",
            "Noto Sans",
            "PingFang SC",
            "Hiragino Sans",
            "Apple SD Gothic Neo",
        ] {
            if let Some(face) =
                Typeface::read(&db, &[Family::Name(name)], Style::Normal, Weight::NORMAL)
            {
                faces.push(face);
            }
        }
        Ok(Self { faces })
    }

    fn glyphs(
        &self,
        text: &str,
        size: f32,
        preferred: usize,
        link: &Option<String>,
    ) -> Result<Row> {
        let mut pieces: Row = Vec::new();
        let faces = self
            .faces
            .iter()
            .map(|face| ttf_parser::Face::parse(&face.bytes, face.index).ok())
            .collect::<Vec<_>>();
        for ch in text.chars() {
            let (index, advance) = std::iter::once(preferred)
                .chain(0..faces.len())
                .find_map(|index| {
                    let face = faces[index].as_ref()?;
                    let glyph = face.glyph_index(ch)?;
                    let advance = face.glyph_hor_advance(glyph)?;
                    Some((
                        index,
                        f32::from(advance) * size / f32::from(face.units_per_em()),
                    ))
                })
                .ok_or_else(|| {
                    format!(
                        "The installed fonts do not cover PDF character U+{:04X} ({ch}).",
                        ch as u32
                    )
                })?;
            if let Some(span) = pieces.last_mut().filter(|last| last.face == index) {
                span.text.push(ch);
                span.width += advance;
            } else {
                pieces.push(Span {
                    text: ch.to_string(),
                    face: index,
                    size,
                    width: advance,
                    link: link.clone(),
                });
            }
        }
        Ok(pieces)
    }

    fn wrap(&self, runs: &[Run], size: f32, bold: bool, max: f32) -> Result<Vec<Row>> {
        let mut lines = vec![Vec::new()];
        let mut used = 0.;
        for run in runs {
            let face = if run.italic { 2 } else { usize::from(bold) };
            for word in run.text.split_inclusive(char::is_whitespace) {
                let line_break = word.ends_with('\n');
                let clean = word
                    .trim_end_matches(['\r', '\n'])
                    .replace(['\t', '\r'], " ");
                let pieces = self.glyphs(&clean, size, face, &run.link)?;
                let width: f32 = pieces.iter().map(|piece| piece.width).sum();
                if used + width > max && used > 0. {
                    lines.push(Vec::new());
                    used = 0.;
                }
                for piece in pieces {
                    if piece.width > max {
                        for ch in piece.text.chars() {
                            for span in
                                self.glyphs(&ch.to_string(), size, piece.face, &piece.link)?
                            {
                                if used + span.width > max && used > 0. {
                                    lines.push(Vec::new());
                                    used = 0.;
                                }
                                used += span.width;
                                lines.last_mut().unwrap().push(span);
                            }
                        }
                    } else {
                        used += piece.width;
                        lines.last_mut().unwrap().push(piece);
                    }
                }
                if line_break {
                    lines.push(Vec::new());
                    used = 0.;
                }
            }
        }
        Ok(lines)
    }
}

enum Paint {
    Text {
        x: f32,
        baseline: f32,
        spans: Row,
        color: [u8; 3],
    },
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: [u8; 3],
    },
    Figure {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        index: usize,
    },
}

struct Layout<'a> {
    fonts: &'a Fonts,
    pages: Vec<Vec<Paint>>,
    y: f32,
}

impl<'a> Layout<'a> {
    fn new(fonts: &'a Fonts) -> Self {
        Self {
            fonts,
            pages: vec![Vec::new()],
            y: PAGE_MARGIN,
        }
    }

    fn page(&mut self, height: f32) {
        if self.y + height > BOTTOM && self.y > PAGE_MARGIN {
            self.pages.push(Vec::new());
            self.y = PAGE_MARGIN;
        }
    }

    fn draw(&mut self, paint: Paint) {
        self.pages.last_mut().unwrap().push(paint);
    }

    fn row(&mut self, row: Row, x: f32, baseline: f32, color: [u8; 3]) {
        self.draw(Paint::Text {
            x,
            baseline,
            spans: row,
            color,
        });
    }

    fn prose(&mut self, role: Role, runs: &[Run]) -> Result<()> {
        let (size, lead, before, after, bold, inset) = match role {
            Role::Title => (23., 27., 0., 9., true, 0.),
            Role::Heading => (13., 17., 11., 3., true, 0.),
            Role::Subheading => (11., 15., 8., 2., true, 0.),
            Role::Byline => (10.5, 14., 0., 3., false, 0.),
            Role::Reference => (9.5, 12.5, 0., 6., false, 15.),
            Role::Text => (11., 15., 0., 6., false, 0.),
        };
        let rows = self.fonts.wrap(runs, size, bold, PRINT_WIDTH - inset)?;
        let keep = if bold {
            rows.len() as f32 * lead + 51.
        } else {
            lead * rows.len().min(2) as f32
        };
        self.page(before + keep);
        self.y += before;
        for (index, row) in rows.into_iter().enumerate() {
            self.page(lead);
            self.row(
                row,
                PAGE_MARGIN + if index == 0 { 0. } else { inset },
                self.y + size,
                if role == Role::Byline { MUTED } else { INK },
            );
            self.y += lead;
        }
        self.y += after;
        Ok(())
    }

    fn table(&mut self, caption: &str, rows: &[Vec<String>], notes: &[Run]) -> Result<()> {
        let widths = widths(rows);
        let cells = rows
            .iter()
            .enumerate()
            .map(|(row, cells)| {
                cells
                    .iter()
                    .zip(&widths)
                    .map(|(cell, width)| {
                        self.fonts
                            .wrap(&[Run::plain(cell)], 8.8, row == 0, width - 12.)
                    })
                    .collect::<Result<Vec<_>>>()
            })
            .collect::<Result<Vec<_>>>()?;
        let height =
            |cells: &[Vec<Row>]| cells.iter().map(Vec::len).max().unwrap_or(1) as f32 * 12. + 8.;
        let header = &cells[0];
        let head = height(header);
        self.page(22. + head + cells.get(1).map_or(0., |row| height(row)));
        self.prose(Role::Subheading, &[Run::plain(caption)])?;
        self.table_row(header, &widths, head, true);
        for row in cells.iter().skip(1) {
            let h = height(row);
            if h + head > BOTTOM - PAGE_MARGIN {
                return Err(
                    "A table row exceeds the printable page. Split its content into shorter rows."
                        .into(),
                );
            }
            if self.y + h > BOTTOM {
                self.page(h);
                self.table_row(header, &widths, head, true);
            }
            self.table_row(row, &widths, h, false);
        }
        self.y += 5.;
        if !notes.is_empty() {
            let lines = self.fonts.wrap(notes, 9.5, false, PRINT_WIDTH)?;
            self.page(lines.len() as f32 * 12.);
            for line in lines {
                self.row(line, PAGE_MARGIN, self.y + 9.5, MUTED);
                self.y += 12.;
            }
        }
        self.y += 5.;
        Ok(())
    }

    fn table_row(&mut self, cells: &[Vec<Row>], widths: &[f32], height: f32, header: bool) {
        if header {
            self.draw(Paint::Rect {
                x: PAGE_MARGIN,
                y: self.y,
                w: PRINT_WIDTH,
                h: height,
                color: [234, 239, 242],
            });
        }
        let mut x = PAGE_MARGIN;
        for (lines, width) in cells.iter().zip(widths) {
            for (index, line) in lines.iter().enumerate() {
                self.row(
                    line.clone(),
                    x + 6.,
                    self.y + 12.8 + index as f32 * 12.,
                    INK,
                );
            }
            x += width;
        }
        self.y += height;
        self.draw(Paint::Rect {
            x: PAGE_MARGIN,
            y: self.y - 0.35,
            w: PRINT_WIDTH,
            h: 0.35,
            color: LINE,
        });
    }

    fn figure(&mut self, index: usize, figure: &Figure, caption: &[Run]) -> Result<()> {
        let (width, height) = figure.point_size(446.0, 465.0)?;
        let x = (PAGE_WIDTH - width) / 2.;
        let caption_width = width.max(340.0);
        let caption_x = (PAGE_WIDTH - caption_width) / 2.0;
        let lines = self.fonts.wrap(caption, 9.7, false, caption_width)?;
        self.page(height + 18. + lines.len() as f32 * 13.);
        self.y += 4.;
        self.draw(Paint::Figure {
            x,
            y: self.y,
            w: width,
            h: height,
            index,
        });
        self.y += height + 6.;
        for line in lines {
            self.row(line, caption_x, self.y + 9.7, INK);
            self.y += 13.;
        }
        self.y += 8.;
        Ok(())
    }

    fn equation(&mut self, nodes: &[MNode]) -> Result<()> {
        let mut equation = math_row(self.fonts, nodes, 14.)?;
        if equation.width > PRINT_WIDTH {
            equation = math_row(self.fonts, nodes, 14. * PRINT_WIDTH / equation.width)?;
        }
        let height = equation.ascent + equation.descent + 15.;
        self.page(height);
        let x = (PAGE_WIDTH - equation.width) / 2.;
        let y = self.y + equation.ascent + 6.;
        for item in equation.items {
            match item {
                MathItem::Text(dx, dy, row) => self.row(row, x + dx, y + dy, INK),
                MathItem::Rule(dx, dy, w) => self.draw(Paint::Rect {
                    x: x + dx,
                    y: y + dy,
                    w,
                    h: 0.65,
                    color: INK,
                }),
            }
        }
        self.y += height;
        Ok(())
    }
}

enum MathItem {
    Text(f32, f32, Row),
    Rule(f32, f32, f32),
}

#[derive(Default)]
struct Formula {
    width: f32,
    ascent: f32,
    descent: f32,
    items: Vec<MathItem>,
}

impl Formula {
    fn insert(&mut self, item: Self, x: f32, y: f32) {
        self.width = self.width.max(x + item.width);
        self.ascent = self.ascent.max(item.ascent - y);
        self.descent = self.descent.max(item.descent + y);
        self.items
            .extend(item.items.into_iter().map(|item| match item {
                MathItem::Text(dx, dy, row) => MathItem::Text(dx + x, dy + y, row),
                MathItem::Rule(dx, dy, width) => MathItem::Rule(dx + x, dy + y, width),
            }));
    }

    fn append(&mut self, item: Self) {
        self.insert(item, self.width, 0.);
    }
}

fn glyph(fonts: &Fonts, text: &str, size: f32) -> Result<Formula> {
    let display = text.replace(['\u{2061}', '\u{2062}'], "");
    let row = fonts.glyphs(&display, size, 0, &None)?;
    Ok(Formula {
        width: row.iter().map(|part| part.width).sum(),
        ascent: size * 0.78,
        descent: size * 0.23,
        items: vec![MathItem::Text(0., 0., row)],
    })
}

fn math_row(fonts: &Fonts, nodes: &[MNode], size: f32) -> Result<Formula> {
    let mut output = Formula::default();
    for node in nodes {
        let mut item = Formula::default();
        match node {
            MNode::Run(run) => item = glyph(fonts, &run.text, size)?,
            MNode::Frac { kind, num, den }
                if matches!(kind, math::FracKind::Bar | math::FracKind::NoBar) =>
            {
                let a = math_row(fonts, num, size * 0.87)?;
                let b = math_row(fonts, den, size * 0.87)?;
                let width = a.width.max(b.width) + size * 0.45;
                let rule = -size * 0.22;
                let upper = rule - a.descent - size * 0.20;
                let lower = rule + b.ascent + size * 0.20;
                let ax = (width - a.width) / 2.;
                let bx = (width - b.width) / 2.;
                item.insert(a, ax, upper);
                item.insert(b, bx, lower);
                if *kind == math::FracKind::Bar {
                    item.items.push(MathItem::Rule(0., rule, width));
                }
                item.width = width;
            }
            MNode::Script {
                base,
                sub,
                sup,
                kind,
            } if *kind != math::ScriptKind::Pre => {
                item = math_row(fonts, base, size)?;
                let x = item.width + size * 0.035;
                item.insert(math_row(fonts, sub, size * 0.70)?, x, size * 0.30);
                item.insert(math_row(fonts, sup, size * 0.70)?, x, -size * 0.52);
            }
            MNode::Delim {
                beg,
                end,
                sep,
                elems,
                ..
            } => {
                let mut content = Formula::default();
                for (index, row) in elems.iter().enumerate() {
                    if index > 0
                        && let Some(sep) = sep
                    {
                        content.append(glyph(fonts, &sep.to_string(), size)?);
                    }
                    content.append(math_row(fonts, row, size)?);
                }
                let outer = size
                    .max((content.ascent + content.descent) * 0.85)
                    .min(size * 2.1);
                if let Some(beg) = beg {
                    item.append(glyph(fonts, &beg.to_string(), outer)?);
                }
                item.append(content);
                if let Some(end) = end {
                    item.append(glyph(fonts, &end.to_string(), outer)?);
                }
            }
            MNode::Nary {
                chr,
                sub,
                sup,
                e,
                sub_hide,
                sup_hide,
                ..
            } => {
                item = glyph(fonts, &chr.to_string(), size * 1.3)?;
                let x = item.width;
                if !sub_hide {
                    item.insert(math_row(fonts, sub, size * 0.68)?, x, size * 0.30);
                }
                if !sup_hide {
                    item.insert(math_row(fonts, sup, size * 0.68)?, x, -size * 0.55);
                }
                item.append(math_row(fonts, e, size)?);
            }
            MNode::Func { name, e } => {
                item = math_row(fonts, name, size)?;
                item.append(math_row(fonts, e, size)?);
            }
            MNode::Boxed { e } => item = math_row(fonts, e, size)?,
            other => item = glyph(fonts, &math::to_linear(std::slice::from_ref(other)), size)?,
        }
        output.append(item);
    }
    Ok(output)
}

fn color([r, g, b]: [u8; 3]) -> backend::paint::Fill {
    backend::paint::Fill {
        paint: backend::color::rgb::Color::new(r, g, b).into(),
        ..Default::default()
    }
}

pub(crate) fn render(
    layout: &Manuscript,
    subtitle: &str,
    elements: &[Element],
    figures: &[Figure],
    vectors: &[svg::Document],
) -> Result<Vec<u8>> {
    write::guard(|| {
        let fonts = Fonts::system()?;
        let mut layout_pages = Layout::new(&fonts);
        for element in elements {
            match element {
                Element::Prose(role, runs) => layout_pages.prose(*role, runs)?,
                Element::Table {
                    caption,
                    rows,
                    notes,
                } => layout_pages.table(caption, rows, notes)?,
                Element::Figure { index, caption } => {
                    layout_pages.figure(*index, &figures[*index], caption)?
                }
                Element::Equation { nodes, .. } => layout_pages.equation(nodes)?,
            }
        }
        let meta = Metadata {
            title: Some(layout.title.clone()),
            description: Some(subtitle.to_owned()),
            authors: if layout.author.is_empty() {
                Vec::new()
            } else {
                vec![layout.author.clone()]
            },
            creator: "Palikoi Paper".into(),
            ..Default::default()
        };
        let mut pdf = Writer::new_with_language(
            backend::SerializeSettings::default(),
            meta,
            Some("en".into()),
        );
        let page_count = layout_pages.pages.len();
        for (index, mut content) in layout_pages.pages.into_iter().enumerate() {
            let label = format!("{} / {page_count}", index + 1);
            let runs = fonts.glyphs(&label, 8.5, 0, &None)?;
            let width: f32 = runs.iter().map(|run| run.width).sum();
            content.push(Paint::Rect {
                x: PAGE_MARGIN,
                y: BOTTOM + 12.,
                w: PRINT_WIDTH,
                h: 0.4,
                color: LINE,
            });
            content.push(Paint::Text {
                x: PAGE_WIDTH - PAGE_MARGIN - width,
                baseline: BOTTOM + 26.,
                spans: runs,
                color: MUTED,
            });
            let mut page = pdf
                .document_mut()
                .start_page_with(PageSettings::from_wh(PAGE_WIDTH, PAGE_HEIGHT).unwrap());
            let mut surface = page.surface();
            let mut links = Vec::new();
            for item in content {
                match item {
                    Paint::Text {
                        mut x,
                        baseline,
                        spans,
                        color: tone,
                    } => {
                        for span in spans {
                            surface.set_fill(Some(color(if span.link.is_some() {
                                LINK
                            } else {
                                tone
                            })));
                            surface.draw_text(
                                Point::from_xy(x, baseline),
                                fonts.faces[span.face].font.clone(),
                                span.size,
                                &span.text,
                                false,
                                TextDirection::Auto,
                            );
                            if let Some(target) = span.link.as_deref().and_then(write::uri_target)
                                && let Some(bounds) = Rect::from_xywh(
                                    x,
                                    baseline - span.size,
                                    span.width,
                                    span.size + 2.,
                                )
                            {
                                links.push(LinkAnnotation::new(bounds, target));
                            }
                            x += span.width;
                        }
                    }
                    Paint::Rect {
                        x,
                        y,
                        w,
                        h,
                        color: tone,
                    } => {
                        if let Some(bounds) = Rect::from_xywh(x, y, w, h) {
                            let mut path = PathBuilder::new();
                            path.push_rect(bounds);
                            if let Some(path) = path.finish() {
                                surface.set_fill(Some(color(tone)));
                                surface.draw_path(&path);
                            }
                        }
                    }
                    Paint::Figure { x, y, w, h, index } => {
                        surface.push_transform(&Transform::from_translate(x, y));
                        vectors[index].draw(
                            &mut surface,
                            Size::from_wh(w, h).unwrap(),
                            svg::SvgSettings::default(),
                        )?;
                        surface.pop();
                    }
                }
            }
            surface.finish();
            for annotation in links {
                page.add_annotation(annotation.into());
            }
            page.finish();
        }
        Ok(pdf.finish()?)
    })
}
