//! Native provider and pre-send review controls.

use super::{Pending, Profile, review};
use crate::native::{
    APP,
    ffi::{
        NIL, Obj, Rect, Sel, allocation, class, register, release, rust_string, selector, send,
        string,
    },
    redraw,
};
use crate::project::study;

pub(in crate::native) struct Form {
    window: Obj,
    target: Obj,
    provider: Obj,
    question: Obj,
    endpoint: Obj,
    model: Obj,
    key_env: Obj,
    minimize: Obj,
    preview: Obj,
    status: Obj,
    send_button: Obj,
    attachment_label: Obj,
    pending: Option<Pending>,
    attachment: Option<review::Attachment>,
}

struct Preset {
    name: &'static str,
    id: &'static str,
    endpoint: &'static str,
    key_env: Option<&'static str>,
}

const PROFILES: &[Preset] = &[
    Preset {
        name: "Local loopback",
        id: "Local",
        endpoint: "",
        key_env: None,
    },
    Preset {
        name: "Ollama",
        id: "Ollama",
        endpoint: "http://127.0.0.1:11434/v1",
        key_env: None,
    },
    Preset {
        name: "LM Studio",
        id: "LMStudio",
        endpoint: "http://127.0.0.1:1234/v1",
        key_env: None,
    },
    Preset {
        name: "llama.cpp",
        id: "LlamaCpp",
        endpoint: "http://127.0.0.1:8080/v1",
        key_env: None,
    },
    Preset {
        name: "vLLM",
        id: "VLLM",
        endpoint: "http://127.0.0.1:8000/v1",
        key_env: None,
    },
    Preset {
        name: "OpenAI HTTPS",
        id: "OpenAI",
        endpoint: "https://api.openai.com/v1",
        key_env: Some("OPENAI_API_KEY"),
    },
    Preset {
        name: "Claude compatibility HTTPS",
        id: "Claude",
        endpoint: "https://api.anthropic.com/v1",
        key_env: Some("ANTHROPIC_API_KEY"),
    },
    Preset {
        name: "Gemini compatibility HTTPS",
        id: "Gemini",
        endpoint: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_env: Some("GEMINI_API_KEY"),
    },
    Preset {
        name: "Custom compatible HTTPS",
        id: "Remote",
        endpoint: "",
        key_env: Some(""),
    },
];

impl Drop for Form {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn set(control: Obj, text: &str) {
    unsafe {
        send!(control, "setStringValue:" => (), string(text) => Obj);
    }
}

fn value(control: Obj) -> String {
    unsafe {
        rust_string(send!(control, "stringValue" => Obj))
            .trim()
            .to_owned()
    }
}

fn set_preview(control: Obj, text: &str) {
    unsafe {
        send!(control, "setString:" => (), string(text) => Obj);
    }
}

fn controls<R>(read: impl FnOnce(&Form) -> R) -> Option<R> {
    APP.with(|app| app.assistant_form.borrow().as_ref().map(read))
}

fn clear(message: &str) {
    let handles = APP.with(|app| {
        let mut state = app.assistant_form.borrow_mut();
        let form = state.as_mut()?;
        form.pending = None;
        Some((form.status, form.preview, form.send_button))
    });
    if let Some((status, preview, send_button)) = handles {
        set(status, message);
        set_preview(preview, "");
        unsafe {
            send!(send_button, "setEnabled:" => (), false => bool);
        }
    }
}

fn preset(provider: Obj) -> &'static Preset {
    let index = unsafe { send!(provider, "indexOfSelectedItem" => isize) };
    PROFILES.get(index.max(0) as usize).unwrap_or(&PROFILES[0])
}

fn preference(prefix: &str, item: &str) -> String {
    format!("PalikoiStudyAssistant{prefix}{item}")
}

fn load(profile: &Preset, item: &str, fallback: &str) -> String {
    unsafe {
        let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
        let value =
            send!(defaults, "stringForKey:" => Obj, string(&preference(profile.id, item)) => Obj);
        if value.is_null() {
            fallback.into()
        } else {
            rust_string(value)
        }
    }
}

fn save(preset: &Preset, profile: &Profile) {
    for (name, value) in [
        ("Endpoint", profile.endpoint.as_str()),
        ("Model", profile.model.as_str()),
        ("KeyEnv", profile.key_env.as_deref().unwrap_or("")),
    ] {
        unsafe {
            let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
            send!(defaults, "setObject:forKey:" => (), string(value) => Obj,
                string(&preference(preset.id, name)) => Obj);
        }
    }
}

extern "C" fn choose_provider(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, key_env)) =
        controls(|form| (form.provider, form.endpoint, form.model, form.key_env))
    else {
        return;
    };
    let selected = preset(provider);
    let remote = selected.key_env.is_some();
    set(endpoint, &load(selected, "Endpoint", selected.endpoint));
    set(model, &load(selected, "Model", ""));
    set(
        key_env,
        &load(selected, "KeyEnv", selected.key_env.unwrap_or("")),
    );
    unsafe {
        send!(key_env, "setEnabled:" => (), remote => bool);
    }
    clear("Prepare the exact request to review the data and destination.");
}

extern "C" fn invalidate(_: Obj, _: Sel, _: Obj) {
    clear("Prepare a new request preview after editing.");
}

extern "C" fn compose(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, key_env, question, minimize, attachment)) =
        controls(|form| {
            (
                form.provider,
                form.endpoint,
                form.model,
                form.key_env,
                form.question,
                form.minimize,
                form.attachment.clone(),
            )
        })
    else {
        return;
    };
    let selected = preset(provider);
    let profile = Profile {
        endpoint: value(endpoint),
        model: value(model),
        key_env: selected.key_env.map(|_| value(key_env)),
    };
    let minimize = unsafe { send!(minimize, "state" => isize) == 1 };
    match super::prepare(profile, value(question), minimize, attachment) {
        Ok(pending) => {
            let destination = study::text(&pending.preview, "destination").unwrap_or("");
            let bytes = pending
                .preview
                .get("body_bytes")
                .and_then(crate::json::Value::u64)
                .unwrap_or_default();
            let body = study::text(&pending.preview, "payload").unwrap_or("");
            let title = format!("{bytes} UTF-8 bytes · {}", pending.profile.model);
            let review = format!("{destination}\n\n{body}");
            save(selected, &pending.profile);
            let handles = APP.with(|app| {
                let mut forms = app.assistant_form.borrow_mut();
                let form = forms.as_mut()?;
                form.pending = Some(pending);
                Some((form.status, form.preview, form.send_button))
            });
            if let Some((status, preview, send_button)) = handles {
                set(status, &title);
                set_preview(preview, &review);
                unsafe {
                    send!(send_button, "setEnabled:" => (), true => bool);
                }
            }
        }
        Err(error) => clear(&error),
    }
}

extern "C" fn send_request(_: Obj, _: Sel, _: Obj) {
    let state = APP.with(|app| {
        let mut state = app.assistant_form.borrow_mut();
        let form = state.as_mut()?;
        Some((form.window, form.pending.take()?))
    });
    let Some((_window, request)) = state else {
        return;
    };
    match super::submit(request) {
        Ok(()) => {
            clear("Waiting for the reviewed model reply…");
            unsafe {
                let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
                let main = send!(app, "mainWindow" => Obj);
                if !main.is_null() {
                    let view = send!(main, "contentView" => Obj);
                    redraw(view);
                }
            }
        }
        Err(error) => clear(&error),
    }
}

extern "C" fn select_target(_: Obj, _: Sel, button: Obj) {
    let clear_target = unsafe { send!(button,"tag"=>isize) == 1 };
    let attachment = if clear_target {
        None
    } else {
        let Some(path) = review::choose_attachment() else {
            return;
        };
        match review::Attachment::open(path) {
            Ok(input) => Some(input),
            Err(error) => {
                clear(&error);
                return;
            }
        }
    };
    let name = attachment
        .as_ref()
        .map_or_else(|| "No input selected".into(), review::Attachment::name);
    let label = APP.with(|app| {
        let mut state = app.assistant_form.borrow_mut();
        let form = state.as_mut()?;
        form.attachment = attachment;
        Some(form.attachment_label)
    });
    if let Some(label) = label {
        set(label, &name);
    }
    clear("Prepare a new request to review the selected data.");
    if let Some(window) = controls(|form| form.window) {
        unsafe {
            send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        }
    }
}

extern "C" fn review_reply(_: Obj, _: Sel, _: Obj) {
    if let Err(error) = review::open() {
        clear(&error);
    }
}

pub(super) fn received(result: &Result<crate::json::Value, String>) {
    if let Some((status, preview, pending)) =
        controls(|form| (form.status, form.preview, form.pending.is_some()))
    {
        match result {
            Ok(reply) => {
                let count = reply
                    .get("prose_verification")
                    .map_or(0, |report| study::rows(report, "warnings").len());
                set(status, &format!("Reply ready · {count} prose warnings"));
                if !pending {
                    set_preview(preview, study::text(reply, "summary").unwrap_or(""));
                }
            }
            Err(error) => set(status, error),
        }
    }
}

pub(super) unsafe fn add(content: Obj, control: Obj, rect: Rect) {
    unsafe {
        send!(control, "setFrame:" => (), rect => Rect);
        send!(content, "addSubview:" => (), control => Obj);
    }
}

pub(super) unsafe fn label(content: Obj, name: &str, x: f64, y: f64, width: f64) -> Obj {
    unsafe {
        let label = send!(class(c"NSTextField"), "labelWithString:" => Obj, string(name) => Obj);
        add(content, label, Rect::new(x, y, width, 20.));
        label
    }
}

unsafe fn input(content: Obj, target: Obj, name: &str, placeholder: &str, y: f64) -> Obj {
    unsafe {
        label(content, name, 22., y + 1., 138.);
        let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj,
            Rect::new(164., y, 512., 24.) => Rect);
        send!(field, "setAccessibilityLabel:" => (), string(name) => Obj);
        send!(field, "setPlaceholderString:" => (), string(placeholder) => Obj);
        send!(field, "setDelegate:" => (), target => Obj);
        send!(content, "addSubview:" => (), field => Obj);
        release(field);
        field
    }
}

pub(super) fn open() {
    if controls(|_| ()).is_none() {
        let target_class = register(
            c"PalikoiAssistantFormTarget",
            class(c"NSObject"),
            &[
                (
                    selector("changeProvider:\0"),
                    choose_provider as *const (),
                    c"v@:@",
                ),
                (
                    selector("controlTextDidChange:\0"),
                    invalidate as *const (),
                    c"v@:@",
                ),
                (
                    selector("invalidatePreview:\0"),
                    invalidate as *const (),
                    c"v@:@",
                ),
                (selector("composeRequest:\0"), compose as *const (), c"v@:@"),
                (
                    selector("selectTarget:\0"),
                    select_target as *const (),
                    c"v@:@",
                ),
                (
                    selector("reviewReply:\0"),
                    review_reply as *const (),
                    c"v@:@",
                ),
                (
                    selector("sendStudiedRequest:\0"),
                    send_request as *const (),
                    c"v@:@",
                ),
            ],
        );
        let form = unsafe {
            let window = send!(allocation(class(c"NSPanel")), "initWithContentRect:styleMask:backing:defer:" => Obj,
                Rect::new(0., 0., 698., 530.) => Rect, 3_usize => usize, 2_usize => usize, false => bool);
            send!(window, "setTitle:" => (), string("Research assistant") => Obj);
            send!(window, "setReleasedWhenClosed:" => (), false => bool);
            let content = send!(window, "contentView" => Obj);
            let target = send!(allocation(target_class), "init" => Obj);
            label(content, "Provider", 22., 482., 138.);
            let provider = send!(allocation(class(c"NSPopUpButton")), "initWithFrame:pullsDown:" => Obj,
                Rect::new(164., 476., 512., 30.) => Rect, false => bool);
            for preset in PROFILES {
                send!(provider, "addItemWithTitle:" => (), string(preset.name) => Obj);
            }
            send!(provider, "setAccessibilityLabel:" => (), string("Provider profile") => Obj);
            send!(provider, "setTarget:" => (), target => Obj);
            send!(provider, "setAction:" => (), selector("changeProvider:\0") => Sel);
            send!(content, "addSubview:" => (), provider => Obj);
            release(provider);
            let endpoint = input(
                content,
                target,
                "API root",
                "http://127.0.0.1:11434/v1",
                448.,
            );
            let model = input(
                content,
                target,
                "Model ID",
                "Model served by this provider",
                415.,
            );
            let key_env = input(
                content,
                target,
                "API key variable",
                "Environment variable name",
                382.,
            );
            let question = input(
                content,
                target,
                "Question",
                "Ask about observations or a model result",
                349.,
            );
            let minimize = send!(class(c"NSButton"), "checkboxWithTitle:target:action:" => Obj,
                string("Minimize Study coordinates, nearby records and prior turns") => Obj, target => Obj, selector("invalidatePreview:\0") => Sel);
            send!(minimize, "setState:" => (), 1_isize => isize);
            add(content, minimize, Rect::new(164., 318., 512., 26.));
            let file_button = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                string("Choose action input…")=>Obj,target=>Obj,selector("selectTarget:\0")=>Sel);
            add(content, file_button, Rect::new(18., 285., 156., 27.));
            let attachment_label = label(content, "No input selected", 181., 289., 391.);
            let remove = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                string("Clear input")=>Obj,target=>Obj,selector("selectTarget:\0")=>Sel);
            send!(remove,"setTag:"=>(),1isize=>isize);
            add(content, remove, Rect::new(577., 285., 99., 27.));
            let status = label(content, "", 22., 255., 650.);
            let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, Rect::new(22., 63., 654., 184.) => Rect);
            send!(scroll, "setHasVerticalScroller:" => (), true => bool);
            send!(scroll, "setBorderType:" => (), 1_usize => usize);
            let preview = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, Rect::new(0., 0., 650., 210.) => Rect);
            send!(preview, "setEditable:" => (), false => bool);
            send!(preview, "setAccessibilityLabel:" => (), string("Exact outgoing JSON and destination") => Obj);
            let font = send!(class(c"NSFont"), "monospacedSystemFontOfSize:weight:" => Obj, 12_f64 => f64, 0_f64 => f64);
            send!(preview, "setFont:" => (), font => Obj);
            send!(scroll, "setDocumentView:" => (), preview => Obj);
            send!(content, "addSubview:" => (), scroll => Obj);
            release(preview);
            release(scroll);
            let prepare = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Prepare request") => Obj, target => Obj, selector("composeRequest:\0") => Sel);
            add(content, prepare, Rect::new(324., 19., 155., 33.));
            let read = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Review reply and actions…") => Obj, target => Obj, selector("reviewReply:\0") => Sel);
            add(content, read, Rect::new(18., 19., 212., 33.));
            let send_button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Send reviewed request") => Obj, target => Obj, selector("sendStudiedRequest:\0") => Sel);
            add(content, send_button, Rect::new(486., 19., 190., 33.));
            set(
                question,
                "Explain the modeled assemblage and any discrepancies.",
            );
            Form {
                window,
                target,
                provider,
                question,
                endpoint,
                model,
                key_env,
                minimize,
                preview,
                status,
                send_button,
                attachment_label,
                pending: None,
                attachment: None,
            }
        };
        APP.with(|app| app.assistant_form.replace(Some(form)));
        choose_provider(NIL, selector("changeProvider:\0"), NIL);
    }
    clear("Prepare the exact request to review the data and destination.");
    if let Some((window, question)) = controls(|form| (form.window, form.question)) {
        unsafe {
            send!(window, "center" => ());
            send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
            let _ = send!(window, "makeFirstResponder:" => bool, question => Obj);
        }
    }
}
