//! Keep local inference optional and independent of the scientific engine.

use super::{study_view, with_state};
use crate::json::{self, Value};
use crate::project::study;
use std::cell::RefCell;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Reply = (String, Result<Value, String>);

thread_local! {
    static JOB: RefCell<Option<Receiver<Reply>>> = const { RefCell::new(None) };
}

fn companion() -> Option<PathBuf> {
    let executable = std::env::current_exe()
        .ok()?
        .with_file_name("palikoi-paper");
    executable.is_file().then_some(executable)
}

pub(super) fn installed() -> bool {
    companion().is_some()
}

pub(super) fn ask() -> Result<(), String> {
    let executable = companion().ok_or("Install the optional Palikoi Paper companion.")?;
    if JOB.with_borrow(Option::is_some) {
        return Err("A local study question is already in progress.".into());
    }
    let Some(question) = super::text_input(
        "Ask the local study assistant",
        "Ask about the selected source, the current model or an evidence gap.",
        "Explain this specimen's mineral assemblage.",
    ) else {
        return Ok(());
    };
    let Some(endpoint) = super::text_input(
        "Local provider",
        "Enter the HTTP loopback API root including /v1.",
        "",
    ) else {
        return Ok(());
    };
    let Some(model) = super::text_input(
        "Local model ID",
        "Enter the model served by that provider.",
        "",
    ) else {
        return Ok(());
    };
    let context = with_state(|state| study_view::assistant_context(state));
    let scope = study::digest(&context);
    let Value::Object(mut input) = context else {
        return Err("No study context is available.".into());
    };
    input.insert("question".into(), question.into());
    let input = Value::Object(input);
    super::show_source_records(
        "Review data for the local model",
        "Selected coordinates, nearby cited records and the current model comparison.",
        &input.encode_pretty(),
    );
    let choices = ["Send to local model".into(), "Cancel".into()];
    if super::choose(
        "Share this study context?",
        &format!("{model} · {endpoint}"),
        &choices,
    ) != Some(0)
    {
        return Ok(());
    }
    let input = input.encode();
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("palikoi-study-assistant".into())
        .spawn(move || {
            let reply = request(executable, &endpoint, &model, &input);
            let _ = send.send((scope, reply));
        })
        .map_err(|error| error.to_string())?;
    JOB.with_borrow_mut(|slot| *slot = Some(receive));
    with_state(|state| state.status = "Waiting for the local model…".into());
    Ok(())
}

fn request(executable: PathBuf, endpoint: &str, model: &str, input: &str) -> Result<Value, String> {
    let mut child = Command::new(executable)
        .args(["ask-study", endpoint.trim(), model.trim()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let sent = child
        .stdin
        .take()
        .ok_or("Could not open the companion input.")
        .and_then(|mut pipe| {
            pipe.write_all(input.as_bytes())
                .map_err(|_| "The companion stopped reading.")
        });
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .lines()
            .next()
            .unwrap_or("The local model is unavailable.")
            .chars()
            .take(280)
            .collect());
    }
    sent?;
    json::parse(std::str::from_utf8(&output.stdout).map_err(|error| error.to_string())?)
}

pub(super) fn poll() -> bool {
    let reply = JOB.with_borrow_mut(|slot| {
        let result = match slot.as_ref()?.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                (String::new(), Err("The local model worker stopped.".into()))
            }
        };
        *slot = None;
        Some(result)
    });
    let Some((scope, reply)) = reply else {
        return false;
    };
    with_state(|state| {
        if scope != study::digest(&study_view::assistant_context(state)) {
            state.status = "Study selection changed while the local model replied.".into();
            return;
        }
        match reply {
            Ok(advice) => {
                state.study.advice = Some(advice);
                state.status = "Local model advice is ready for review.".into();
            }
            Err(error) => {
                state.status = format!("Local model unavailable. {error}");
            }
        }
    });
    true
}
