use crate::figures::Figure;
use crate::layout::{Manuscript, join};
use crate::references::{self, GUIDE, Harvard, Run, STYLE};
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
    let citations = Harvard::new(
        &layout.references,
        layout
            .blocks
            .iter()
            .filter(|block| block.enabled && block.kind != "custom_table")
            .map(|block| block.text.as_str()),
    )?;
    let mut result = vec![Element::Prose(Role::Title, vec![Run::plain(&layout.title)])];
    for name in [&layout.author, &layout.affiliation] {
        if !name.trim().is_empty() {
            result.push(Element::Prose(Role::Byline, vec![Run::plain(name)]));
        }
    }
    if !layout.keywords.trim().is_empty() {
        result.push(Element::Prose(
            Role::Byline,
            vec![Run::plain(format!("Keywords  {}", layout.keywords))],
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

fn word_table(rows: &[Vec<String>]) -> FBlock {
    FBlock::Table(FTable {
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
    })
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
    let mut equations = Vec::new();
    for element in elements {
        match element {
            Element::Prose(role, runs) => {
                let paragraph = word_paragraph(*role, runs);
                tex.blocks.push(paragraph.clone());
                word.blocks.push(paragraph);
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
                    let image = make_img(
                        figure.png.clone(),
                        Some(440.),
                        Some(440. * 485. / 900.),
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
                anchors.push((anchor, format!(r"\noindent\begin{{minipage}}{{\linewidth}}\includegraphics[width=\linewidth]{{{}}}\par\smallskip", figure.file)));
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
    let mut latex = craft_latex::export(&to_doc(&tex))
        .replace('–', "--").replace('—', "---").replace('°', "\\textdegree{}")
        .replacen("\\begin{document}", "\\usepackage{graphicx,amsmath,amssymb}\n\\setlength{\\emergencystretch}{3em}\n\\begin{document}", 1);
    for (name, content) in anchors {
        replace_anchor(&mut latex, &name, &content)?;
    }
    bundle.write("paper.tex", latex.as_bytes())?;
    if output.pdf() {
        bundle.write(
            "paper.pdf",
            &crate::pdf::render(layout, subtitle, elements, figures)?,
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
            "style": STYLE, "guide": GUIDE, "records": layout.references
        }))?,
    )?;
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
}
