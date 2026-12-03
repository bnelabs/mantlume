use crate::figures::Figure;
use crate::layout::{Manuscript, join};
use crate::references::{self, Citations, Run};
use crate::{Bundle, Output, Result, array, digest, study, text};
use craft_flow::{Cell, FBlock, FTable, Flow, Fmt, Inline, Kind, Para, Spacing, make_img, to_doc};
use craft_math::{self, math, math_latex, mathml};
use craft_wordmodel::{Block, Rgb, para::InlineObject, props::ParaProps};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Role {
    Title,
    Byline,
    Heading,
    Subheading,
    Text,
    Reference,
}

pub(crate) enum Element {
    Prose(Role, Vec<Run>),
    Table {
        caption: String,
        rows: study::Rows,
        notes: Vec<Run>,
    },
    Figure {
        index: usize,
        caption: Vec<Run>,
    },
    Equation {
        latex: String,
        nodes: Vec<craft_math::MNode>,
    },
}

pub(crate) const PAGE_WIDTH: f32 = 595.28;
pub(crate) const PAGE_HEIGHT: f32 = 841.89;
pub(crate) const PAGE_MARGIN: f32 = 58.;
pub(crate) const PRINT_WIDTH: f32 = PAGE_WIDTH - PAGE_MARGIN * 2.;

fn custom_table(input: &str) -> Result<study::Rows> {
    let rows: study::Rows = input
        .lines()
        .map(|line| {
            line.split('\t')
                .map(|cell| cell.trim().to_owned())
                .collect()
        })
        .collect();
    let columns = rows.first().map_or(0, Vec::len);
    if rows.len() < 2
        || rows.len() > 500
        || !(2..=12).contains(&columns)
        || rows.iter().any(|row| row.len() != columns)
        || rows[0].iter().any(String::is_empty)
    {
        return Err(
            "Use a tab-separated header and 1–499 data rows with 2–12 equal-width columns.".into(),
        );
    }
    Ok(rows)
}

fn user_attachment(
    raw: &str,
    directory: &Path,
    room: &mut u64,
) -> Result<(String, String, Vec<u8>)> {
    let entered = Path::new(raw);
    let location = if entered.is_absolute() {
        entered.to_path_buf()
    } else {
        if entered.components().count() != 1 || entered.file_name().is_none() {
            return Err(
                "An attachment needs an absolute path or a file next to the layout.".into(),
            );
        }
        directory.join(entered)
    };
    let name = location
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .ok_or("Choose an attachment with a readable file name.")?;
    let file = std::fs::File::open(&location)?;
    let meta = file.metadata()?;
    let limit = (*room).min(32_000_000);
    if !meta.is_file() || meta.len() > limit {
        return Err(format!(
            "Attachment {name} exceeds the available space or is not a regular file."
        )
        .into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != meta.len() {
        return Err(format!("Attachment {name} changed during export.").into());
    }
    *room -= bytes.len() as u64;
    let suffix = location
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 12 && ext.bytes().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or("bin");
    Ok((name.into(), suffix.into(), bytes))
}

fn assemble(
    evidence: &Value,
    layout: &mut Manuscript,
    directory: &Path,
    figures: &[Figure],
    bundle: &mut Bundle,
) -> Result<Vec<Element>> {
    let tables = study::tables(evidence)?;
    let citations = Citations::new(
        &layout.references,
        layout
            .blocks
            .iter()
            .filter(|block| block.enabled && block.kind != "custom_table")
            .map(|block| block.text.as_str())
            .chain(layout.highlights.iter().map(String::as_str))
            .chain(std::iter::once(layout.plain_language_summary.as_str())),
        layout.citation_style,
    )?;
    let mut result = vec![Element::Prose(Role::Title, vec![Run::plain(&layout.title)])];
    if layout.authors.is_empty() {
        for name in [&layout.author, &layout.affiliation] {
            if !name.trim().is_empty() {
                result.push(Element::Prose(Role::Byline, vec![Run::plain(name)]));
            }
        }
    } else {
        for author in &layout.authors {
            let mut runs = vec![Run::plain(&author.name)];
            if !author.affiliations.is_empty() {
                runs.push(Run::plain(format!(", {}", author.affiliations.join(" · "))));
            }
            if let Some(id) = &author.orcid {
                runs.push(Run::plain(" "));
                runs.push(Run::link(id, id));
            }
            result.push(Element::Prose(Role::Byline, runs));
        }
    }
    if !layout.keywords.trim().is_empty() {
        result.push(Element::Prose(
            Role::Byline,
            vec![Run::plain(format!("Keywords  {}", layout.keywords))],
        ));
    }
    if !layout.highlights.is_empty() {
        result.push(Element::Prose(
            Role::Heading,
            vec![Run::plain("Highlights")],
        ));
        for highlight in &layout.highlights {
            let mut runs = vec![Run::plain("• ")];
            runs.extend(citations.inlines(highlight)?);
            result.push(Element::Prose(Role::Text, runs));
        }
    }
    if !layout.plain_language_summary.trim().is_empty() {
        result.push(Element::Prose(
            Role::Heading,
            vec![Run::plain("Plain-language summary")],
        ));
        result.push(Element::Prose(
            Role::Text,
            citations.inlines(&layout.plain_language_summary)?,
        ));
    }
    let mut fig_no = 0usize;
    let mut tab_no = 0usize;
    let mut attachments = Vec::new();
    let mut quota = 96_000_000;
    let mut equations = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>Model equations</title><main><h1>Model equations</h1>\n",
    );
    for block in &mut layout.blocks {
        if !block.enabled {
            if block.kind == "attachment" {
                block.key.clear();
            }
            continue;
        }
        let body = if block.kind == "custom_table" {
            Vec::new()
        } else {
            citations.inlines(&block.text)?
        };
        match block.kind.as_str() {
            "section" | "text" => {
                let role = if block.kind == "section" {
                    Role::Heading
                } else {
                    Role::Subheading
                };
                if !block.title.trim().is_empty() {
                    result.push(Element::Prose(role, vec![Run::plain(&block.title)]));
                }
                if !block.text.trim().is_empty() {
                    result.push(Element::Prose(Role::Text, body));
                }
            }
            "table" | "custom_table" => {
                tab_no += 1;
                let rows = if block.kind == "custom_table" {
                    custom_table(&block.text)?
                } else {
                    tables
                        .get(block.key.as_str())
                        .ok_or_else(|| {
                            format!("Table {} is unavailable in this evidence.", block.key)
                        })?
                        .clone()
                };
                if block.kind == "custom_table" {
                    let csv = rows
                        .iter()
                        .map(|row| {
                            row.iter()
                                .map(|cell| format!("\"{}\"", cell.replace('"', "\"\"")))
                                .collect::<Vec<_>>()
                                .join(",")
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                        + "\n";
                    bundle.write(&format!("author-table-{tab_no}.csv"), csv.as_bytes())?;
                }
                result.push(Element::Table {
                    caption: format!("Table {tab_no}. {}", block.title.trim()),
                    notes: body,
                    rows,
                });
            }
            "figure" => {
                let index = block.key.parse::<usize>()?;
                if index >= figures.len() {
                    return Err(
                        format!("Figure {} is unavailable in this evidence.", block.key).into(),
                    );
                }
                fig_no += 1;
                let title = if block.title.is_empty() {
                    &figures[index].title
                } else {
                    &block.title
                };
                let mut caption = vec![Run::plain(format!("Figure {fig_no}. {title}."))];
                if block.text.is_empty() {
                    caption.push(Run::plain(format!(" {}", figures[index].caption)));
                } else {
                    caption.push(Run::plain(" "));
                    caption.extend(body);
                }
                result.push(Element::Figure { index, caption });
            }
            "equation" | "custom_equation" => {
                let latex = if block.kind == "equation" {
                    let index = block.key.parse::<usize>()?;
                    let source = array(evidence, "/equations")?.get(index).ok_or_else(|| {
                        format!("Equation {index} is unavailable in this evidence.")
                    })?;
                    text(source, "/latex")?
                } else {
                    block.key.trim()
                };
                let nodes = math_latex::parse_latex_checked(latex)
                    .map_err(|err| format!("Equation {}: {err}", block.title))?;
                if nodes.is_empty() {
                    return Err("Enter a nonempty mathematical expression.".into());
                }
                let latex = if block.kind == "equation" {
                    latex.into()
                } else {
                    math_latex::to_latex(&nodes)
                };
                let linear = math::to_linear(&nodes);
                let _ = writeln!(
                    equations,
                    "<section><h2>{}</h2>{}<p>{}</p></section>",
                    escape_xml(&block.title),
                    mathml::to_mathml(&nodes, true, &linear),
                    escape_xml(&join(&body))
                );
                if !block.title.is_empty() {
                    result.push(Element::Prose(
                        Role::Subheading,
                        vec![Run::plain(&block.title)],
                    ));
                }
                result.push(Element::Equation { latex, nodes });
                if !body.is_empty() {
                    result.push(Element::Prose(Role::Text, body));
                }
            }
            "link" => {
                if !references::web_url(&block.key) {
                    return Err("Enter a valid HTTP or HTTPS link.".into());
                }
                let title = if block.title.is_empty() {
                    &block.key
                } else {
                    &block.title
                };
                let mut runs = vec![Run::link(title, &block.key)];
                if !body.is_empty() {
                    runs.push(Run::plain("  "));
                    runs.extend(body);
                }
                result.push(Element::Prose(Role::Text, runs));
            }
            "attachment" => {
                let (name, ext, bytes) = user_attachment(&block.key, directory, &mut quota)?;
                let file = format!("attachment-{:03}.{ext}", attachments.len() + 1);
                bundle.write(&file, &bytes)?;
                attachments.push(json!({"filename": file, "original_filename": name, "bytes": bytes.len(), "sha256": digest(&bytes)}));
                block.key = file.clone();
                let title = if block.title.is_empty() {
                    name.as_str()
                } else {
                    &block.title
                };
                let mut runs = vec![Run::plain(format!("{title} ({file})."))];
                if !body.is_empty() {
                    runs.push(Run::plain(" "));
                    runs.extend(body);
                }
                result.push(Element::Prose(Role::Text, runs));
            }
            _ => unreachable!("layout was validated"),
        }
    }
    if layout
        .authors
        .iter()
        .any(|author| !author.credit_roles.is_empty())
    {
        result.push(Element::Prose(
            Role::Heading,
            vec![Run::plain("CRediT author contributions")],
        ));
        for author in layout
            .authors
            .iter()
            .filter(|author| !author.credit_roles.is_empty())
        {
            result.push(Element::Prose(
                Role::Text,
                vec![Run::plain(format!(
                    "{} · {}",
                    author.name,
                    author.credit_roles.join(", ")
                ))],
            ));
        }
    }
    let references = citations.bibliography();
    if !references.is_empty() {
        result.push(Element::Prose(
            Role::Heading,
            vec![Run::plain("References")],
        ));
        result.extend(
            references
                .into_iter()
                .map(|runs| Element::Prose(Role::Reference, runs)),
        );
    }
    equations.push_str("</main>\n");
    bundle.write("equations.html", equations.as_bytes())?;
    if !attachments.is_empty() {
        bundle.write(
            "attachments.json",
            &serde_json::to_vec_pretty(&attachments)?,
        )?;
    }
    Ok(result)
}

fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn style(role: Role) -> (Kind, f32, bool) {
    match role {
        Role::Title => (Kind::Title, 23., true),
        Role::Heading => (Kind::Heading(1), 13., true),
        Role::Subheading => (Kind::Heading(2), 11., true),
        Role::Byline | Role::Reference => (Kind::Normal, 10., false),
        Role::Text => (Kind::Normal, 11., false),
    }
}

fn inline(r: &Run, size: f32, bold: bool) -> Inline {
    Inline::Text(
        r.text.clone(),
        Fmt {
            font: Some("Times New Roman".into()),
            size: Some(size),
            bold,
            italic: r.italic,
            link: r.link.as_deref().map(Arc::from),
            color: Some(Rgb(21, 27, 34)),
            ..Default::default()
        },
    )
}

fn word_paragraph(role: Role, runs: &[Run]) -> FBlock {
    let (kind, size, bold) = style(role);
    FBlock::Para(Para {
        kind,
        keep_next: bold,
        spacing: Spacing {
            before: matches!(role, Role::Heading | Role::Subheading).then_some(9.),
            after: Some(if role == Role::Byline { 2. } else { 5. }),
            ..Default::default()
        },
        inlines: runs.iter().map(|r| inline(r, size, bold)).collect(),
        extra: (role == Role::Reference).then(|| {
            Box::new(ParaProps {
                indent_left: Some(16.),
                indent_first: Some(-16.),
                ..Default::default()
            })
        }),
        ..Default::default()
    })
}

pub(crate) fn widths(rows: &[Vec<String>]) -> Vec<f32> {
    let columns = rows.first().map_or(0, Vec::len);
    let mut weights = vec![8.0_f32; columns];
    for row in rows {
        for (weight, cell) in weights.iter_mut().zip(row) {
            *weight = weight.max(cell.chars().count().clamp(8, 42) as f32);
        }
    }
    let sum = weights.iter().sum::<f32>();
    weights.into_iter().map(|w| PRINT_WIDTH * w / sum).collect()
}

fn basic_paragraph(inlines: Vec<Inline>, keep_next: bool) -> FBlock {
    FBlock::Para(Para {
        inlines,
        keep_next,
        ..Default::default()
    })
}

fn word_table(rows: &[Vec<String>]) -> FTable {
    FTable {
        widths: widths(rows),
        borderless: true,
        rows: rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                row.iter()
                    .map(|cell| Cell {
                        header: index == 0,
                        shading: (index == 0).then_some(Rgb(233, 237, 239)),
                        blocks: vec![basic_paragraph(
                            vec![inline(&Run::plain(cell), 9., index == 0)],
                            false,
                        )],
                        ..Default::default()
                    })
                    .collect()
            })
            .collect(),
        ..Default::default()
    }
}

fn replace_anchor(latex: &mut String, name: &str, code: &str) -> Result<()> {
    let mut locations = latex
        .split_inclusive('\n')
        .scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len();
            Some((start, line))
        })
        .filter_map(|(start, line)| (line.strip_suffix('\n') == Some(name)).then_some(start));
    let start = locations
        .next()
        .ok_or("The LaTeX exporter lost a manuscript anchor.")?;
    if locations.next().is_some() {
        return Err("The LaTeX export contains an ambiguous manuscript anchor.".into());
    }
    latex.replace_range(start..start + name.len(), code);
    Ok(())
}

fn tex_symbols(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii() {
            output.push(ch);
            continue;
        }
        if let Some(digit) = "⁰¹²³⁴⁵⁶⁷⁸⁹".chars().position(|character| character == ch)
        {
            let _ = write!(output, r"\textsuperscript{{{digit}}}");
            continue;
        }
        if let Some(digit) = "₀₁₂₃₄₅₆₇₈₉".chars().position(|character| character == ch)
        {
            let _ = write!(output, r"\textsubscript{{{digit}}}");
            continue;
        }
        let replacement = match ch {
            '–' => "--",
            '—' => "---",
            '•' => r"\textbullet{}",
            '‘' => r"\textquoteleft{}",
            '’' => r"\textquoteright{}",
            '“' => r"\textquotedblleft{}",
            '”' => r"\textquotedblright{}",
            '°' => r"\textdegree{}",
            '−' => r"\ensuremath{-}",
            '⁻' => r"\textsuperscript{\ensuremath{-}}",
            'Δ' => r"\ensuremath{\Delta}",
            'δ' => r"\ensuremath{\delta}",
            'ε' => r"\ensuremath{\varepsilon}",
            'λ' => r"\ensuremath{\lambda}",
            'μ' => r"\ensuremath{\mu}",
            'σ' => r"\ensuremath{\sigma}",
            'χ' => r"\ensuremath{\chi}",
            _ => {
                output.push(ch);
                continue;
            }
        };
        output.push_str(replacement);
    }
    output
}

fn tex_paragraph(role: Role, runs: &[Run], urls: &mut Vec<String>) -> FBlock {
    let mut paragraph = word_paragraph(role, runs);
    if let FBlock::Para(block) = &mut paragraph {
        for (span, run) in block.inlines.iter_mut().zip(runs) {
            if let Inline::Text(text, _) = span
                && run.link.as_deref() == Some(run.text.as_str())
                && run.text.bytes().all(|byte| byte.is_ascii_graphic())
                && !run.text.contains(['{', '}', '\\', '^'])
            {
                *text = format!("PALIKOIURL{}END", urls.len());
                urls.push(run.text.replace('%', r"\%").replace('#', r"\#"));
            }
        }
    }
    paragraph
}

fn tex_table_widths(input: &str, columns: &[Vec<f32>]) -> Result<String> {
    const BEGIN: &str = r"\noindent\begin{tabular}{";
    let mut output = String::with_capacity(input.len());
    let mut widths = columns.iter();
    for line in input.split_inclusive('\n') {
        if line.starts_with(BEGIN) {
            output.push_str(BEGIN);
            for width in widths.next().ok_or("Unexpected LaTeX table.")? {
                let width = 0.995 * width / PRINT_WIDTH;
                write!(
                    output,
                    r"p{{\dimexpr {width:.6}\linewidth-2\tabcolsep\relax}}"
                )?;
            }
            output.push_str("}\n");
        } else {
            output.push_str(line);
        }
    }
    if widths.next().is_some() {
        return Err("The LaTeX exporter omitted a manuscript table.".into());
    }
    Ok(output)
}

fn print(
    elements: &[Element],
    layout: &Manuscript,
    subtitle: &str,
    figures: &[Figure],
    output: Output,
    bundle: &mut Bundle,
) -> Result<()> {
    let mut word = Flow::default();
    word.meta.title.clone_from(&layout.title);
    word.meta.subject = subtitle.to_owned();
    word.meta.author.clone_from(&layout.author);
    let mut tex = word.clone();
    let mut anchors = Vec::new();
    let mut urls = Vec::new();
    let mut table_widths = Vec::new();
    let mut equations = Vec::new();
    for element in elements {
        match element {
            Element::Prose(role, runs) => {
                tex.blocks.push(tex_paragraph(*role, runs, &mut urls));
                word.blocks.push(word_paragraph(*role, runs));
            }
            Element::Table {
                caption,
                rows,
                notes,
            } => {
                let caption = basic_paragraph(vec![inline(&Run::plain(caption), 10., true)], true);
                word.blocks.push(caption.clone());
                tex.blocks.push(caption);
                let table = word_table(rows);
                table_widths.push(table.widths.clone());
                let table = FBlock::Table(table);
                word.blocks.push(table.clone());
                tex.blocks.push(table);
                if !notes.is_empty() {
                    let paragraph = word_paragraph(Role::Reference, notes);
                    tex.blocks.push(paragraph.clone());
                    word.blocks.push(paragraph);
                }
            }
            Element::Figure { index, caption } => {
                let figure = &figures[*index];
                if output.docx() {
                    let (width, height) = figure.point_size(440.0, 465.0)?;
                    let image = make_img(
                        figure.png.clone(),
                        Some(width),
                        Some(height),
                        &join(caption),
                    )
                    .ok_or("Cannot include the figure in Word.")?;
                    let inlines = [Inline::Image(image), inline(&Run::plain("\n"), 10., false)]
                        .into_iter()
                        .chain(caption.iter().map(|r| inline(r, 10., false)))
                        .collect();
                    word.blocks.push(FBlock::Para(Para {
                        inlines,
                        spacing: Spacing {
                            before: Some(9.),
                            after: Some(8.),
                            ..Default::default()
                        },
                        extra: Some(Box::new(ParaProps {
                            keep_lines: Some(true),
                            ..Default::default()
                        })),
                        ..Default::default()
                    }));
                }
                let anchor = format!("PALIKOIGRAPHIC{}BEGIN", anchors.len());
                tex.blocks.push(basic_paragraph(
                    vec![Inline::Text(anchor.clone(), Fmt::default())],
                    false,
                ));
                anchors.push((anchor, format!(r"\noindent\begin{{minipage}}{{\linewidth}}\includegraphics[width=\linewidth,height=.72\textheight,keepaspectratio]{{{}}}\par\smallskip", figure.pdf_file())));
                tex.blocks.push(word_paragraph(Role::Reference, caption));
                let anchor = format!("PALIKOIGRAPHIC{}END", anchors.len());
                tex.blocks.push(basic_paragraph(
                    vec![Inline::Text(anchor.clone(), Fmt::default())],
                    false,
                ));
                anchors.push((anchor, r"\end{minipage}\par\medskip".into()));
            }
            Element::Equation { latex, nodes } => {
                equations.push(nodes);
                word.blocks.push(basic_paragraph(
                    vec![Inline::Equation {
                        linear: math::to_linear(nodes),
                        display: true,
                    }],
                    true,
                ));
                let anchor = format!("PALIKOIMATH{}END", anchors.len());
                tex.blocks.push(basic_paragraph(
                    vec![Inline::Text(anchor.clone(), Fmt::default())],
                    false,
                ));
                anchors.push((anchor, format!("\\[{latex}\\]")));
            }
        }
    }
    if output.docx() {
        craft_docx::set_application_name("Palikoi Paper");
        let mut doc = to_doc(&word);
        doc.last_section.page_w = PAGE_WIDTH;
        doc.last_section.page_h = PAGE_HEIGHT;
        doc.last_section.margin_top = PAGE_MARGIN;
        doc.last_section.margin_bottom = PAGE_MARGIN;
        doc.last_section.margin_left = PAGE_MARGIN;
        doc.last_section.margin_right = PAGE_MARGIN;
        let mut nodes = equations.into_iter();
        for block in &mut doc.body {
            if let Block::Para(paragraph) = Arc::make_mut(block) {
                for object in &mut paragraph.objects {
                    if let InlineObject::Equation { math, .. } = object {
                        math.nodes
                            .clone_from(nodes.next().ok_or("Unexpected Word equation.")?);
                    }
                }
            }
        }
        if nodes.next().is_some() {
            return Err("The Word exporter lost an equation.".into());
        }
        bundle.write("paper.docx", &craft_docx::write(&doc)?)?;
    }
    let exported = craft_latex::export(&to_doc(&tex));
    let mut latex = tex_symbols(&tex_table_widths(&exported, &table_widths)?).replacen(
        "\\begin{document}",
        "\\usepackage[a4paper,margin=20.5mm]{geometry}\n\\usepackage{graphicx,amsmath,amssymb,xurl}\n\\urlstyle{same}\n\\setlength{\\emergencystretch}{3em}\n\\begin{document}",
        1,
    );
    for (index, url) in urls.iter().enumerate() {
        let anchor = format!("PALIKOIURL{index}END");
        let Some((start, _)) = latex.match_indices(&anchor).next() else {
            return Err("The LaTeX exporter lost a source link.".into());
        };
        if latex[start + anchor.len()..].contains(&anchor) {
            return Err("The LaTeX export contains an ambiguous source link.".into());
        }
        latex.replace_range(
            start..start + anchor.len(),
            &format!(r"\nolinkurl{{{url}}}"),
        );
    }
    for (name, content) in anchors {
        replace_anchor(&mut latex, &name, &content)?;
    }
    bundle.write("paper.tex", latex.as_bytes())?;
    let vectors = crate::pdf::export_figures(figures, bundle)?;
    if output.pdf() {
        bundle.write(
            "paper.pdf",
            &crate::pdf::render(layout, subtitle, elements, figures, &vectors)?,
        )?;
    }
    Ok(())
}

pub(crate) fn write(
    evidence: &Value,
    layout: &mut Manuscript,
    layout_directory: &Path,
    figures: &[Figure],
    output: Output,
    bundle: &mut Bundle,
) -> Result<String> {
    let elements = assemble(evidence, layout, layout_directory, figures, bundle)?;
    print(
        &elements,
        layout,
        text(evidence, "/summary")?,
        figures,
        output,
        bundle,
    )?;
    bundle.write(
        "references.json",
        &serde_json::to_vec_pretty(array(evidence, "/references")?)?,
    )?;
    bundle.write(
        "citations.json",
        &serde_json::to_vec_pretty(&json!({
            "style": layout.citation_style.name(), "guide": layout.citation_style.guide(),
            "records": layout.references
        }))?,
    )?;
    references::exchange::write(&layout.references, bundle)?;
    bundle.write("manuscript.json", &serde_json::to_vec_pretty(layout)?)?;
    Ok(elements
        .iter()
        .filter_map(|element| match element {
            Element::Prose(_, runs) => Some(join(runs)),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_tables_preserve_empty_cells_below_the_header() {
        let table = custom_table("Phase\tMode\nQuartz\t10.5\nUnknown\t").unwrap();
        assert_eq!(
            table,
            [["Phase", "Mode"], ["Quartz", "10.5"], ["Unknown", ""]]
        );
        for invalid in [
            "Phase\tMode",
            "Phase\t\nQuartz\t10.5",
            "Phase\tMode\nQuartz",
        ] {
            assert!(custom_table(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn latex_replaces_one_standalone_anchor_and_guards_user_text() {
        let anchor = "PALIKOIMATH0END";
        let mut latex = format!("Mention {anchor} here.\n\n{anchor}\n\nContinue.\n");
        replace_anchor(&mut latex, anchor, r"\[q=kG\]").unwrap();
        assert_eq!(
            latex,
            "Mention PALIKOIMATH0END here.\n\n\\[q=kG\\]\n\nContinue.\n"
        );
        assert!(replace_anchor(&mut latex, anchor, "duplicate").is_err());
        let mut duplicate = format!("{anchor}\n{anchor}\n");
        assert!(replace_anchor(&mut duplicate, anchor, "ambiguous").is_err());
        assert_eq!(duplicate, format!("{anchor}\n{anchor}\n"));
    }

    #[test]
    fn latex_preserves_scientific_digits_and_citation_punctuation() {
        assert_eq!(
            tex_symbols("²⁰⁶Pb and H₂O in ‘Δσ’"),
            r"\textsuperscript{2}\textsuperscript{0}\textsuperscript{6}Pb and H\textsubscript{2}O in \textquoteleft{}\ensuremath{\Delta}\ensuremath{\sigma}\textquoteright{}"
        );
    }

    #[test]
    fn exports_consistency_manuscript_with_orcid_credit_and_all_citation_styles() {
        let evidence = json!({
            "format": crate::ANALYSIS_FORMAT,
            "generator": "Palikoi test",
            "analysis_sha256": "0000000000000000000000000000000000000000000000000000000000000000",
            "summary": "Cross-disciplinary consistency audit",
            "method_description": "The audit quantifies cross-disciplinary sigma separation.",
            "references": [
                {
                    "key": "methods",
                    "citation": "Palikoi methods",
                    "url": "https://github.com/bnelabs/palikoi/blob/main/docs/wiki/Methods.md"
                }
            ],
            "analysis": {
                "format": "palikoi-consistency-audit/1",
                "result": {
                    "overall_status": "major_tensions",
                    "verified_agreements": [
                        {
                            "id": "qa-blockers-vs-models",
                            "domains": ["qa_report", "modeling_inputs"],
                            "observed_value": 0.0,
                            "expected_value": 0.0,
                            "unit": "count",
                            "abs_z_score": 0.0
                        }
                    ],
                    "quantitative_tensions": [
                        {
                            "id": "isotopes-vs-dry-petrology",
                            "domains": ["isotopes", "pt_history"],
                            "severity": "major",
                            "observed_value": -6.5,
                            "expected_value": 0.0,
                            "residual": -6.5,
                            "unit": "‰",
                            "abs_z_score": 14.2
                        }
                    ],
                    "ranked_falsifiable_next_steps": [
                        {
                            "rank": 1,
                            "tension_id": "isotopes-vs-dry-petrology",
                            "priority_sigma": 14.2,
                            "recommended_test": "Couple Taylor water-rock trajectory with hydrous phase equilibria",
                            "palikoi_workflow": "palikoi isotopes stable",
                            "falsification_criterion": "Falsify dry closure if shift exceeds protolith scatter."
                        }
                    ],
                    "consistency_svg": "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 720 180\" width=\"720\" height=\"180\"><rect width=\"720\" height=\"180\" fill=\"#ffffff\"/><rect x=\"240\" y=\"62\" width=\"120\" height=\"20\" fill=\"#b34926\"/></svg>"
                }
            }
        });
        for style in [
            references::Style::Harvard,
            references::Style::Agu,
            references::Style::Gsa,
            references::Style::Nature,
            references::Style::Elsevier,
        ] {
            let options = crate::Options {
                citation_style: Some(style),
                ..crate::Options::default()
            };
            let mut layout = crate::layout::template(&evidence, &options)
                .unwrap()
                .manuscript;
            layout.authors = vec![crate::layout::Contributor {
                name: "Ada Lovelace".into(),
                affiliations: vec!["Palikoi Earth Lab".into()],
                orcid: Some("https://orcid.org/0000-0001-5109-3700".into()),
                credit_roles: vec!["Conceptualization".into(), "Formal analysis".into()],
            }];
            let dir = std::env::temp_dir().join(format!(
                "palikoi-paper-ms-{:?}-{}",
                style,
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            let mut bundle = Bundle::new(dir.clone()).unwrap();
            let figs = crate::figures::export(&evidence, &mut bundle).unwrap();
            let prose_text = write(
                &evidence,
                &mut layout,
                &dir,
                &figs,
                Output::Both,
                &mut bundle,
            )
            .unwrap();
            let prose_check = crate::verify_prose::manuscript(&evidence, &layout).unwrap();
            assert_eq!(
                prose_check["status"], "checks-passed",
                "warnings for {style:?}: {prose_check}"
            );
            assert!(prose_text.contains("Cross-Disciplinary Consistency & Open Tensions"));
            assert!(prose_text.contains("CRediT author contributions"));
            assert!(dir.join("paper.docx").is_file());
            assert!(dir.join("paper.pdf").is_file());
            assert!(dir.join("references.bib").is_file());
            assert!(dir.join("references.ris").is_file());
            assert!(dir.join("references.csl.json").is_file());
            drop(bundle);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
