//! Keep local inference optional and independent of the scientific engine.

pub(super) mod form;
pub(super) mod review;

use super::{study_view, with_state};
use crate::json::{self, Value};
use crate::project::study;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(super) struct Reply {
    scope: String,
    question: String,
    attachment: Option<review::Attachment>,
    result: Result<Value, String>,
}

pub(super) type Job = Receiver<Reply>;

#[derive(Clone)]
struct Profile {
    endpoint: String,
    model: String,
    key_env: Option<String>,
}

struct Pending {
    profile: Profile,
    question: String,
    scope: String,
    context: String,
    preview: Value,
    attachment: Option<review::Attachment>,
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
    companion().ok_or("Install the optional Palikoi Paper companion.")?;
    if with_state(|state| state.assistant_job.is_some()) {
        return Err("A local study question is already in progress.".into());
    }
    form::open();
    Ok(())
}

fn prepare(
    profile: Profile,
    question: String,
    minimize: bool,
    attachment: Option<review::Attachment>,
) -> Result<Pending, String> {
    let executable = companion().ok_or("Install the optional Palikoi Paper companion.")?;
    let context = with_state(|state| study_view::assistant_context(state));
    let scope = study::digest(&context);
    let Value::Object(mut input) = context else {
        return Err("No study context is available.".into());
    };
    if minimize {
        input.remove("location");
        input.remove("radius_km");
        input.remove("prior_advisory_turns");
        if let Some(Value::Array(rows)) = input.get_mut("records") {
            rows.truncate(1);
        }
    }
    if let Some(attachment) = &attachment {
        attachment.check()?;
        input.insert("action_target".into(), attachment.context.clone());
    }
    input.insert("question".into(), question.as_str().into());
    let context = Value::Object(input).encode();
    let preview = request(executable, "preview-study", &profile, &context, None)?;
    if study::text(&preview, "format") != Some("palikoi-assistant-request-preview/1") {
        return Err("The companion returned an unexpected request preview.".into());
    }
    Ok(Pending {
        profile,
        question,
        scope,
        context,
        preview,
        attachment,
    })
}

fn submit(prepared: Pending) -> Result<(), String> {
    if with_state(|state| state.assistant_job.is_some()) {
        return Err("A study question is already in progress.".into());
    }
    if prepared.scope != with_state(|state| study::digest(&study_view::assistant_context(state))) {
        return Err("The study selection changed. Prepare a new request preview.".into());
    }
    let executable = companion().ok_or("Install the optional Palikoi Paper companion.")?;
    let approval = study::text(&prepared.preview, "approval_sha256")
        .ok_or("Prepare a request for approval first.")?
        .to_owned();
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("palikoi-study-assistant".into())
        .spawn(move || {
            let reply = request(
                executable,
                "ask-study",
                &prepared.profile,
                &prepared.context,
                Some(&approval),
            )
            .and_then(|reply| {
                if study::text(&reply, "format") == Some("palikoi-study-advice/2") {
                    Ok(reply)
                } else {
                    Err("The companion returned an unsupported advice format.".into())
                }
            });
            let _ = send.send(Reply {
                scope: prepared.scope,
                question: prepared.question,
                attachment: prepared.attachment,
                result: reply,
            });
        })
        .map_err(|error| error.to_string())?;
    with_state(|state| {
        state.assistant_job = Some(receive);
        state.status = "Waiting for the model provider…".into();
    });
    Ok(())
}

fn request(
    executable: PathBuf,
    action: &str,
    profile: &Profile,
    input: &str,
    approval: Option<&str>,
) -> Result<Value, String> {
    let mut command = Command::new(executable);
    command.args([action, &profile.endpoint, &profile.model]);
    if let Some(name) = &profile.key_env {
        command.args(["--key-env", name]);
    }
    if let Some(digest) = approval {
        command.args(["--approve", digest]);
    }
    run_json(command, input)
}

fn run_json(mut command: Command, input: &str) -> Result<Value, String> {
    let mut child = command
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
    let mut completion = None;
    let model_changed = with_state(|state| {
        let Some(job) = &state.assistant_job else {
            return false;
        };
        let Reply {
            scope,
            question,
            attachment,
            result,
        } = match job.try_recv() {
            Ok(reply) => reply,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Reply {
                scope: String::new(),
                question: String::new(),
                attachment: None,
                result: Err("The assistant worker stopped.".into()),
            },
        };
        state.assistant_job = None;
        if !scope.is_empty() && scope != study::digest(&study_view::assistant_context(state)) {
            state.status = "The study selection changed while the model replied.".into();
            completion = Some(Err(state.status.clone()));
            return true;
        }
        match result {
            Ok(advice) => {
                let summary = study::text(&advice, "summary")
                    .unwrap_or("")
                    .chars()
                    .take(1800)
                    .collect::<String>();
                state.study.assistant_turns.push(Value::object([
                    ("question", question.into()),
                    ("advisory_reply", summary.into()),
                ]));
                if state.study.assistant_turns.len() > 4 {
                    state.study.assistant_turns.remove(0);
                }
                completion = Some(Ok(advice.clone()));
                state.study.advice = Some(advice);
                state.study.assistant_target = attachment;
                state.status = "Model advice is ready for review.".into();
            }
            Err(error) => {
                state.status = format!("Model unavailable. {error}");
                completion = Some(Err(state.status.clone()));
            }
        }
        true
    });
    if let Some(result) = completion {
        form::received(&result);
    }
    review::poll() || model_changed
}
