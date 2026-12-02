use super::Rect;
use super::ffi::{Obj, Pool, allocation, class, release, rust_string, send, string};
use super::{alert, panel_path, with_state};
use crate::{json::Value, project::paper_evidence};
use std::cell::RefCell;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

thread_local! {
    static JOB: RefCell<Option<Receiver<Result<String, String>>>> = const { RefCell::new(None) };
}

fn build(document: &Value, radius: f64) -> Result<Value, String> {
    with_state(|state| {
        let packs = state
            .datasets
            .iter()
            .map(|entry| &entry.pack)
            .collect::<Vec<_>>();
        paper_evidence::build(document, &packs, radius)
    })
}

pub(super) fn open(document: &Value) -> Result<(), String> {
    let _pool = Pool::new();
    let editor = std::env::current_exe().ok().and_then(|path| {
        if !path.with_file_name("palikoi-paper").is_file() {
            return None;
        }
        let editor = path
            .parent()?
            .parent()?
            .join("Helpers/Palikoi Manuscript.app/Contents/MacOS/palikoi-paper-editor");
        editor.is_file().then_some(editor)
    });
    let (response, entered) = unsafe {
        let dialog = alert(
            "Research manuscript",
            "Choose the radius in kilometres for nearby records from installed sources.",
        );
        if editor.is_some() {
            send!(dialog, "addButtonWithTitle:" => Obj, string("Open manuscript editor") => Obj);
        }
        send!(dialog, "addButtonWithTitle:" => Obj, string("Save evidence JSON…") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj,
            Rect::new(0., 0., 300., 24.) => Rect);
        send!(field, "setStringValue:" => (), string(&paper_evidence::DEFAULT_RADIUS_KM.to_string()) => Obj);
        send!(field, "setAccessibilityLabel:" => (), string("Study area radius in kilometres") => Obj);
        send!(dialog, "setAccessoryView:" => (), field => Obj);
        let response = send!(dialog, "runModal" => isize);
        let entered = rust_string(send!(field, "stringValue" => Obj));
        release(field);
        release(dialog);
        (response, entered)
    };
    let save_response = 1000 + isize::from(editor.is_some());
    if response < 1000 || response > save_response {
        return Ok(());
    }
    let radius = entered
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .map_err(|_| "Enter a radius between 0.1 and 500 km.")?;
    if response == save_response {
        let panel = unsafe { send!(class(c"NSSavePanel"), "savePanel" => Obj) };
        unsafe {
            send!(panel, "setTitle:" => (), string("Save verified manuscript evidence") => Obj);
            send!(panel, "setNameFieldStringValue:" => (), string("paper-evidence.json") => Obj);
        }
        if let Some(path) = panel_path(panel) {
            paper_evidence::save(&path, &build(document, radius)?)?;
            with_state(|state| state.status = "Saved verified paper evidence.".into());
        }
        return Ok(());
    }
    if JOB.with_borrow(Option::is_some) {
        return Err("A Palikoi manuscript editor is already open.".into());
    }
    let editor = editor.ok_or("The manuscript editor is unavailable.")?;
    let evidence = build(document, radius)?.encode();
    let (writer, reader) = mpsc::channel();
    std::thread::Builder::new()
        .name("mantlume-manuscript-editor".into())
        .spawn(move || {
            let _ = writer.send(run_editor(&editor, evidence));
        })
        .map_err(|error| format!("Open the manuscript editor: {error}"))?;
    JOB.with_borrow_mut(|slot| *slot = Some(reader));
    with_state(|state| state.status = "Manuscript editor open.".into());
    Ok(())
}

fn run_editor(path: &Path, evidence: String) -> Result<String, String> {
    let mut child = Command::new(path)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let sent = child
        .stdin
        .take()
        .ok_or("The editor could not receive evidence.")
        .and_then(|mut stdin| {
            stdin
                .write_all(evidence.as_bytes())
                .map_err(|_| "The editor stopped reading evidence.")
        });
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .next()
            .unwrap_or("The manuscript editor stopped.")
            .to_owned());
    }
    sent?;
    Ok("Manuscript editor closed.".into())
}

pub(super) fn poll() -> bool {
    let result = JOB.with_borrow_mut(|slot| {
        let result = match slot.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("The manuscript editor closed unexpectedly.".into())
            }
        };
        *slot = None;
        Some(result)
    });
    if let Some(result) = result {
        with_state(|state| {
            state.status = result.unwrap_or_else(|error| format!("Research paper · {error}"))
        });
        return true;
    }
    false
}
