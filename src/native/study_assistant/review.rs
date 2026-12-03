//! Native inspection and approval of model suggestions.

use super::{companion, form, run_json};
use crate::native::{
    APP,
    ffi::{NIL, Obj, Rect, Sel, allocation, class, register, release, selector, send, string},
    panel_path, study_view, try_with_state,
};
use crate::{assistant, experiment, json::Value, packs::Pack, project::study};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone)]
pub(in crate::native) struct Attachment {
    path: PathBuf,
    evidence: Option<PathBuf>,
    pub(super) context: Value,
}

impl Attachment {
    pub(super) fn open(path: PathBuf) -> Result<Self, String> {
        let is_layout = path.extension().and_then(|suffix| suffix.to_str()) == Some("json")
            && experiment::read_request(&path).is_ok_and(|value| {
                matches!(
                    study::text(&value, "format"),
                    Some("palikoi-manuscript/1" | "mantlume-manuscript/1")
                )
            });
        let evidence = is_layout.then(|| path.with_file_name("evidence.json"));
        let context = attachment_context(&path, evidence.as_deref())?;
        Ok(Self {
            path,
            evidence,
            context,
        })
    }

    pub(super) fn check(&self) -> Result<(), String> {
        if attachment_context(&self.path, self.evidence.as_deref())? != self.context {
            return Err(
                "The selected input changed. Choose it again before reviewing a new suggestion."
                    .into(),
            );
        }
        Ok(())
    }

    pub(super) fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

fn paper_command(verb: &str, layout: &Path, evidence: &Path) -> Result<Command, String> {
    let path = companion().ok_or("Install the optional Palikoi Paper companion.")?;
    let mut command = Command::new(path);
    command.arg(verb).arg(evidence).arg(layout);
    Ok(command)
}

fn attachment_context(layout: &Path, evidence: Option<&Path>) -> Result<Value, String> {
    match evidence {
        Some(evidence) => run_json(paper_command("edit-context", layout, evidence)?, ""),
        None => assistant::target_context(layout),
    }
}

pub(super) fn choose_attachment() -> Option<PathBuf> {
    unsafe {
        let picker = send!(class(c"NSOpenPanel"),"openPanel"=>Obj);
        send!(picker,"setTitle:"=>(),string("Choose a local input for an action")=>Obj);
        send!(picker,"setMessage:"=>(),string("Choose a table, a saved hypothesis/Sobol/inversion request, or a manuscript layout next to its evidence.json.")=>Obj);
        send!(picker,"setPrompt:"=>(),string("Review input")=>Obj);
        panel_path(picker)
    }
}

fn destination(name: &str) -> Option<PathBuf> {
    unsafe {
        let picker = send!(class(c"NSSavePanel"),"savePanel"=>Obj);
        send!(picker,"setNameFieldStringValue:"=>(),string(name)=>Obj);
        send!(picker,"setPrompt:"=>(),string("Use this path")=>Obj);
        panel_path(picker)
    }
}

#[derive(Clone)]
enum Reviewed {
    Core {
        preview: Value,
        project: Option<Box<Value>>,
        target: Option<Attachment>,
    },
    Edit {
        action: Value,
        target: Attachment,
        path: PathBuf,
    },
}

#[derive(Clone)]
struct Pending {
    sha: String,
    review: Reviewed,
}

pub(in crate::native) struct Inspector {
    window: Obj,
    target: Obj,
    picker: Obj,
    report: Obj,
    status: Obj,
    preview_button: Obj,
    approve: Obj,
    save: Obj,
    advice: Value,
    subject: Option<Attachment>,
    cards: Vec<Value>,
    pending: Option<Pending>,
    receipt: Option<Value>,
    work: Option<Receiver<Result<Value, String>>>,
}

impl Drop for Inspector {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn read<R>(operation: impl FnOnce(&Inspector) -> R) -> Option<R> {
    APP.with(|app| {
        app.assistant_review
            .try_borrow()
            .ok()?
            .as_ref()
            .map(operation)
    })
}

fn update<R>(operation: impl FnOnce(&mut Inspector) -> R) -> Option<R> {
    APP.with(|app| {
        app.assistant_review
            .try_borrow_mut()
            .ok()?
            .as_mut()
            .map(operation)
    })
}

fn write(message: &str, report: Option<&str>) {
    if let Some((status, target, approve, save, preview, pending, finished, active, cards)) =
        read(|p| {
            (
                p.status,
                p.report,
                p.approve,
                p.save,
                p.preview_button,
                p.pending.is_some(),
                p.receipt.is_some(),
                p.work.is_some(),
                !p.cards.is_empty(),
            )
        })
    {
        unsafe {
            send!(status,"setStringValue:"=>(),string(message)=>Obj);
            if let Some(report) = report {
                send!(target,"setString:"=>(),string(report)=>Obj);
            }
            send!(approve,"setEnabled:"=>(),pending && !active=>bool);
            send!(save,"setEnabled:"=>(),finished && !active=>bool);
            send!(preview,"setEnabled:"=>(),cards && !active=>bool);
        }
    }
}

fn card_name(card: &Value) -> &'static str {
    match assistant::kind(card).ok() {
        Some("hypotheses") => "Competing hypotheses",
        Some("sobol") => "Sobol sensitivity",
        Some("inversion") => "Bayesian inversion",
        Some("ingest") => "Ingest and quality audit",
        Some("edit-manuscript") => "Edit manuscript prose",
        _ => "Sensitivity scenario",
    }
}

fn selected() -> Option<(Value, Value, Option<Attachment>)> {
    let (picker, advice, cards, attachment) = read(|p| {
        (
            p.picker,
            p.advice.clone(),
            p.cards.clone(),
            p.subject.clone(),
        )
    })?;
    let index = unsafe { send!(picker,"indexOfSelectedItem"=>isize) };
    Some((
        advice,
        cards.get(usize::try_from(index).ok()?)?.clone(),
        attachment,
    ))
}

fn reply_text(advice: &Value) -> String {
    let summary = study::text(advice, "summary").unwrap_or("");
    let refs = study::rows(advice, "citations")
        .iter()
        .map(|r| {
            format!(
                "{}  {}",
                study::text(r, "id").unwrap_or(""),
                study::text(r, "citation_url").unwrap_or("")
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let verification = advice
        .get("prose_verification")
        .map_or_else(String::new, Value::encode_pretty);
    let hash = study::text(advice, "prompt_sha256").unwrap_or("");
    let request = study::text(advice, "request_sha256").unwrap_or("");
    let reply = study::text(advice, "reply_sha256").unwrap_or("");
    format!(
        "{summary}\n\nRecord citations\n{refs}\n\nProse verification\n{verification}\n\nPrompt SHA-256 {hash}\nRequest SHA-256 {request}\nReply SHA-256 {reply}"
    )
}

fn still_current(old: &Value) -> bool {
    try_with_state(|state| state.study.advice.as_ref() == Some(old)).unwrap_or(false)
}

fn choose_card() {
    let _ = update(|p| p.pending.take());
    if let Some((advice, card, _)) = selected() {
        write(
            "Review the proposal, then prepare local execution.",
            Some(&format!(
                "{}\n\nSuggested action\n{}",
                reply_text(&advice),
                card.encode_pretty()
            )),
        );
    } else if let Some(advice) = read(|p| p.advice.clone()) {
        write(
            "Review the reply and verification warnings.",
            Some(&reply_text(&advice)),
        );
    }
}

fn prepare() -> Result<(), String> {
    let (advice, action, target) = selected().ok_or("Choose an action card.")?;
    if !still_current(&advice) {
        return Err("The current Study no longer has this reply.".into());
    }
    let kind = assistant::kind(&action)?;
    let _ = update(|panel| panel.pending.take());
    let destination = match kind {
        "ingest" => destination("assay-offline-pack"),
        "edit-manuscript" => destination("reviewed-layout.json"),
        _ => None,
    };
    if let Some(window) = read(|panel| panel.window) {
        unsafe {
            send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        }
    }
    if matches!(kind, "ingest" | "edit-manuscript") && destination.is_none() {
        choose_card();
        return Ok(());
    }
    if !still_current(&advice) || selected().is_none_or(|(_, current, _)| current != action) {
        return Err("The Study selection changed. Review the current action.".into());
    }
    if let Some(target) = &target {
        target.check()?;
    }
    let (review, report) = if kind == "edit-manuscript" {
        let target = target.ok_or("Choose the original layout and its pinned evidence.")?;
        let path = destination.ok_or("Choose a new layout path.")?;
        let mut command = paper_command(
            "preview-edit",
            &target.path,
            target
                .evidence
                .as_deref()
                .ok_or("Missing adjacent evidence.json.")?,
        )?;
        command.arg(&path);
        let prepared = run_json(command, &action.encode())?;
        let recorded = experiment::field(&prepared, "review")?;
        let diff = study::text(recorded, "diff").unwrap_or("");
        let verification = experiment::field(recorded, "prose_verification")?;
        (
            Pending {
                sha: experiment::label(&prepared, "approval_sha256")?.to_owned(),
                review: Reviewed::Edit {
                    action,
                    target,
                    path,
                },
            },
            format!(
                "{diff}\n\nDestination\n{}\n\nProse verification\n{}",
                experiment::label(recorded, "destination")?,
                verification.encode_pretty()
            ),
        )
    } else {
        let attach_project = matches!(kind, "hypotheses" | "sensitivity");
        let (project, preview) = try_with_state(|state| {
            let project = if attach_project {
                study_view::selected_project(state)
            } else {
                None
            };
            let packs = state
                .datasets
                .iter()
                .map(|entry| &entry.pack)
                .collect::<Vec<_>>();
            assistant::preview(
                &action,
                project,
                target.as_ref().map(|item| item.path.as_path()),
                destination.as_deref(),
                &packs,
            )
            .map(|review| (project.cloned().map(Box::new), review))
        })
        .ok_or("The Study is refreshing.")??;
        let sha = study::digest(&preview);
        let report = preview.encode_pretty();
        (
            Pending {
                sha,
                review: Reviewed::Core {
                    preview,
                    project,
                    target,
                },
            },
            report,
        )
    };
    let message = format!("Review complete · SHA-256 {}", &review.sha[..12]);
    let _ = update(|p| {
        p.pending = Some(review);
        p.receipt = None;
    });
    write(&message, Some(&report));
    Ok(())
}

fn approve() -> Result<(), String> {
    let (advice, pending) =
        read(|p| (p.advice.clone(), p.pending.clone())).ok_or("Open an action preview.")?;
    let pending = pending.ok_or("Prepare the exact action preview first.")?;
    if !still_current(&advice) {
        return Err("The Study changed after preview. Review the current input.".into());
    }
    let inputs = try_with_state(|state| {
        let pack_paths = state
            .datasets
            .iter()
            .map(|entry| entry.pack.path.clone())
            .collect::<Vec<_>>();
        let project_matches = match &pending.review {
            Reviewed::Core {
                project: Some(project),
                ..
            } => study_view::selected_project(state) == Some(project.as_ref()),
            _ => true,
        };
        (pack_paths, project_matches)
    })
    .ok_or("The Study is refreshing.")?;
    if !inputs.1 {
        return Err("The project changed after preview.".into());
    }
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("palikoi-assistant-action".into())
        .spawn(move || {
            let _ = send.send(execute(pending, &inputs.0));
        })
        .map_err(|error| error.to_string())?;
    let _ = update(|p| {
        p.pending = None;
        p.work = Some(receive);
    });
    write("Running the approved action locally…", None);
    Ok(())
}

fn execute(pending: Pending, paths: &[PathBuf]) -> Result<Value, String> {
    match pending.review {
        Reviewed::Edit {
            action,
            target,
            path,
        } => {
            target.check()?;
            let mut command = paper_command(
                "apply-edit",
                &target.path,
                target
                    .evidence
                    .as_deref()
                    .ok_or("Missing adjacent evidence.json.")?,
            )?;
            command.arg(path).arg("--approve").arg(&pending.sha);
            run_json(command, &action.encode())
        }
        Reviewed::Core {
            preview,
            project,
            target,
        } => {
            if let Some(target) = &target {
                target.check()?;
            }
            let packs = paths
                .iter()
                .map(|path| Pack::open(path))
                .collect::<Result<Vec<_>, _>>()?;
            let installed = packs.iter().collect::<Vec<_>>();
            assistant::execute(
                &preview,
                &pending.sha,
                project.as_deref(),
                target.as_ref().map(|item| item.path.as_path()),
                &installed,
            )
        }
    }
}

fn save() -> Result<(), String> {
    let receipt = read(|p| p.receipt.clone())
        .flatten()
        .ok_or("No completed receipt.")?;
    if let Some(path) = destination("palikoi-action-receipt.json") {
        crate::export::atomic_create(&path, |file| {
            file.write_all(receipt.encode_pretty().as_bytes())
        })
        .map_err(|error| error.to_string())?;
        write(&format!("Saved receipt · {}", path.display()), None);
    }
    if let Some(window) = read(|panel| panel.window) {
        unsafe {
            send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        }
    }
    Ok(())
}

pub(super) fn poll() -> bool {
    let Some(reply) = update(|p| {
        let result = match p.work.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The local worker stopped.".into()),
        };
        p.work = None;
        Some(result)
    })
    .flatten() else {
        return false;
    };
    match reply {
        Ok(receipt) => {
            let report = receipt.encode_pretty();
            let _ = update(|p| p.receipt = Some(receipt));
            write(
                "Approved action completed. Save the receipt for replay.",
                Some(&report),
            );
        }
        Err(error) => write(&error, None),
    }
    true
}

extern "C" fn dispatch(_: Obj, _: Sel, sender: Obj) {
    let code = unsafe { send!(sender,"tag"=>isize) };
    let result = match code {
        1 => prepare(),
        2 => approve(),
        3 => save(),
        _ => {
            choose_card();
            Ok(())
        }
    };
    if let Err(error) = result {
        write(&error, None);
    }
}

pub(in crate::native) fn open() -> Result<(), String> {
    let (advice, subject) = try_with_state(|state| {
        (
            state.study.advice.clone(),
            state.study.assistant_target.clone(),
        )
    })
    .ok_or("The Study is refreshing.")?;
    let advice = advice.ok_or("Prepare and send a Study question first.")?;
    if let Some((window, busy, current)) =
        read(|p| (p.window, p.work.is_some(), p.advice == advice))
        && (busy || current)
    {
        unsafe {
            send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        }
        return Ok(());
    }
    let mut cards = study::rows(&advice, "actions").to_vec();
    if cards.is_empty()
        && let Some(value) = advice
            .get("propose_water_g_per_100g_dry")
            .and_then(Value::number)
    {
        cards.push(Value::object([
            ("parameter", "h2o_g_per_100g_dry".into()),
            ("value", value.into()),
        ]));
    }
    let panel = Inspector::new(advice, subject, cards);
    let window = panel.window;
    let previous = APP.with(|app| app.assistant_review.replace(Some(panel)));
    if let Some(previous) = previous {
        unsafe {
            send!(previous.window,"close"=>());
        }
    }
    choose_card();
    unsafe {
        send!(window,"center"=>());
        send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
    }
    Ok(())
}

impl Inspector {
    fn new(advice: Value, subject: Option<Attachment>, cards: Vec<Value>) -> Self {
        let target_class = register(
            c"PalikoiAssistantReviewTarget",
            class(c"NSObject"),
            &[(selector("dispatch:\0"), dispatch as *const (), c"v@:@")],
        );
        unsafe {
            let window = send!(allocation(class(c"NSPanel")), "initWithContentRect:styleMask:backing:defer:"=>Obj,
                Rect::new(0.,0.,796.,555.)=>Rect,3usize=>usize,2usize=>usize,false=>bool);
            send!(window,"setTitle:"=>(),string("Assistant reply and action review")=>Obj);
            send!(window,"setReleasedWhenClosed:"=>(),false=>bool);
            let target = send!(allocation(target_class),"init"=>Obj);
            let content = send!(window,"contentView"=>Obj);
            let picker = send!(allocation(class(c"NSPopUpButton")),"initWithFrame:pullsDown:"=>Obj,Rect::new(20.,502.,363.,30.)=>Rect,false=>bool);
            send!(picker,"setAccessibilityLabel:"=>(),string("Suggested action")=>Obj);
            if cards.is_empty() {
                send!(picker,"addItemWithTitle:"=>(),string("Advisory reply")=>Obj);
            } else {
                for (index, card) in cards.iter().enumerate() {
                    send!(picker,"addItemWithTitle:"=>(),string(&format!("{} · {}", index + 1, card_name(card)))=>Obj);
                }
            }
            send!(picker,"setTarget:"=>(),target=>Obj);
            send!(picker,"setAction:"=>(),selector("dispatch:\0")=>Sel);
            send!(content,"addSubview:"=>(),picker=>Obj);
            release(picker);
            let scroll = send!(allocation(class(c"NSScrollView")),"initWithFrame:"=>Obj,Rect::new(20.,79.,756.,410.)=>Rect);
            send!(scroll,"setHasVerticalScroller:"=>(),true=>bool);
            send!(scroll,"setBorderType:"=>(),1usize=>usize);
            let report = send!(allocation(class(c"NSTextView")),"initWithFrame:"=>Obj,Rect::new(0.,0.,750.,405.)=>Rect);
            send!(report,"setAccessibilityLabel:"=>(),string("Reply, prose warnings and approved action preview")=>Obj);
            send!(report,"setEditable:"=>(),false=>bool);
            send!(report,"setVerticallyResizable:"=>(),true=>bool);
            let font = send!(class(c"NSFont"),"monospacedSystemFontOfSize:weight:"=>Obj,12f64=>f64,0f64=>f64);
            send!(report,"setFont:"=>(),font=>Obj);
            send!(scroll,"setDocumentView:"=>(),report=>Obj);
            release(report);
            send!(content,"addSubview:"=>(),scroll=>Obj);
            release(scroll);
            let status = form::label(content, "", 20., 51., 750.);
            let button = |index, name: &str, x, width| {
                let control = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                    string(name)=>Obj,target=>Obj,selector("dispatch:\0")=>Sel);
                send!(control,"setTag:"=>(),index=>isize);
                form::add(content, control, Rect::new(x, 14., width, 30.));
                control
            };
            let preview_button = button(1, "Prepare action preview", 198., 181.);
            let approve = button(2, "Approve and run locally", 385., 204.);
            let save = button(3, "Save receipt…", 600., 176.);
            Self {
                window,
                target,
                picker,
                report,
                status,
                preview_button,
                approve,
                save,
                advice,
                subject,
                cards,
                pending: None,
                receipt: None,
                work: None,
            }
        }
    }
}
