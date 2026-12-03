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
    api_key: Obj,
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
    default_model: &'static str,
    key_env: Option<&'static str>,
}

const PROFILES: &[Preset] = &[
    Preset {
        name: "OpenAI (HTTPS)",
        id: "OpenAI",
        endpoint: "https://api.openai.com/v1",
        default_model: "gpt-4.1-mini",
        key_env: Some("OPENAI_API_KEY"),
    },
    Preset {
        name: "Anthropic Claude (HTTPS)",
        id: "Claude",
        endpoint: "https://api.anthropic.com/v1/messages",
        default_model: "claude-sonnet-4-20250514",
        key_env: Some("ANTHROPIC_API_KEY"),
    },
    Preset {
        name: "Google Gemini (HTTPS)",
        id: "Gemini",
        endpoint: "https://generativelanguage.googleapis.com/v1beta/openai",
        default_model: "gemini-2.5-flash",
        key_env: Some("GEMINI_API_KEY"),
    },
    Preset {
        name: "Ollama (Local)",
        id: "Ollama",
        endpoint: "http://127.0.0.1:11434/v1",
        default_model: "llama3.1",
        key_env: None,
    },
    Preset {
        name: "LM Studio (Local)",
        id: "LMStudio",
        endpoint: "http://127.0.0.1:1234/v1",
        default_model: "local-model",
        key_env: None,
    },
    Preset {
        name: "OpenRouter (HTTPS)",
        id: "OpenRouter",
        endpoint: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-sonnet-4",
        key_env: Some("OPENROUTER_API_KEY"),
    },
    Preset {
        name: "llama.cpp (Local)",
        id: "LlamaCpp",
        endpoint: "http://127.0.0.1:8080/v1",
        default_model: "local-model",
        key_env: None,
    },
    Preset {
        name: "vLLM (Local)",
        id: "VLLM",
        endpoint: "http://127.0.0.1:8000/v1",
        default_model: "local-model",
        key_env: None,
    },
    Preset {
        name: "Custom OpenAI-compatible",
        id: "Remote",
        endpoint: "",
        default_model: "",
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

fn save(preset: &Preset, endpoint: &str, model: &str) {
    for (name, value) in [("Endpoint", endpoint), ("Model", model)] {
        unsafe {
            let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
            send!(defaults, "setObject:forKey:" => (), string(value) => Obj,
                string(&preference(preset.id, name)) => Obj);
        }
    }
}

extern "C" fn choose_provider(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, api_key)) =
        controls(|form| (form.provider, form.endpoint, form.model, form.api_key))
    else {
        return;
    };
    let selected = preset(provider);
    set(endpoint, &load(selected, "Endpoint", selected.endpoint));
    set(model, &load(selected, "Model", selected.default_model));
    if super::has_saved_key(selected.id) {
        set(
            api_key,
            &super::load_api_key(selected.id, selected.key_env).unwrap_or_default(),
        );
    } else {
        set(api_key, "");
    }
    let placeholder = match selected.key_env {
        Some(env) if !env.is_empty() && std::env::var_os(env).is_some() => {
            format!("Using {env} from environment (or paste key)")
        }
        Some(env) if !env.is_empty() => format!("Paste API key (or set {env})"),
        _ => "Optional API key (not needed for local loopback)".into(),
    };
    unsafe {
        send!(api_key, "setPlaceholderString:" => (), string(&placeholder) => Obj);
    }
    clear("Prepare the exact request to review what will be sent, or copy MCP config.");
}

extern "C" fn clear_key(_: Obj, _: Sel, _: Obj) {
    let Some((provider, api_key)) = controls(|form| (form.provider, form.api_key)) else {
        return;
    };
    let selected = preset(provider);
    set(api_key, "");
    match super::save_api_key(selected.id, "") {
        Ok(()) => clear(&format!("Cleared saved API key for {}.", selected.name)),
        Err(error) => clear(&error),
    }
}

extern "C" fn copy_mcp(_: Obj, _: Sel, _: Obj) {
    let exe = std::env::current_exe().ok().map_or_else(
        || "palikoi".to_owned(),
        |p| p.to_string_lossy().into_owned(),
    );
    let config = crate::json::Value::object([(
        "mcpServers",
        crate::json::Value::object([(
            "palikoi",
            crate::json::Value::object([
                ("command", exe.into()),
                ("args", crate::json::Value::Array(vec!["mcp".into()])),
            ]),
        )]),
    )])
    .encode_pretty();
    unsafe {
        let pasteboard = send!(class(c"NSPasteboard"), "generalPasteboard" => Obj);
        send!(pasteboard, "clearContents" => isize);
        send!(
            pasteboard,
            "setString:forType:" => bool,
            string(&config) => Obj,
            string("public.utf8-plain-text") => Obj
        );
    }
    let message = format!(
        "Copied MCP config to clipboard.\nPaste into Claude Desktop, Cursor, Codex, or Antigravity MCP settings:\n\n{config}"
    );
    if let Some((status, preview, send_button)) =
        controls(|form| (form.status, form.preview, form.send_button))
    {
        set(status, "Copied Palikoi MCP configuration to clipboard.");
        set_preview(preview, &message);
        unsafe {
            send!(send_button, "setEnabled:" => (), false => bool);
        }
    }
}

extern "C" fn invalidate(_: Obj, _: Sel, _: Obj) {
    clear("Prepare a new request preview after editing.");
}

extern "C" fn compose(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, api_key, question, minimize, attachment)) =
        controls(|form| {
            (
                form.provider,
                form.endpoint,
                form.model,
                form.api_key,
                form.question,
                form.minimize,
                form.attachment.clone(),
            )
        })
    else {
        return;
    };
    let selected = preset(provider);
    let entered_key = value(api_key);
    let resolved_key = if !entered_key.is_empty() {
        if let Err(error) = super::save_api_key(selected.id, &entered_key) {
            clear(&error);
            return;
        }
        Some(entered_key)
    } else {
        super::load_api_key(selected.id, selected.key_env)
    };
    let profile = Profile {
        endpoint: value(endpoint),
        model: value(model),
        api_key: resolved_key,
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
            save(selected, &pending.profile.endpoint, &pending.profile.model);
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

unsafe fn secure_input(
    content: Obj,
    target: Obj,
    name: &str,
    placeholder: &str,
    y: f64,
    width: f64,
) -> Obj {
    unsafe {
        label(content, name, 22., y + 1., 138.);
        let field = send!(allocation(class(c"NSSecureTextField")), "initWithFrame:" => Obj,
            Rect::new(164., y, width, 24.) => Rect);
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
                (selector("clearApiKey:\0"), clear_key as *const (), c"v@:@"),
                (selector("copyMcpConfig:\0"), copy_mcp as *const (), c"v@:@"),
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
            send!(window, "setTitle:" => (), string("AI assistant & provider setup") => Obj);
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
                "https://api.openai.com/v1 or http://127.0.0.1:11434/v1",
                448.,
            );
            let model = input(
                content,
                target,
                "Model ID",
                "Model served by this provider",
                415.,
            );
            let api_key = secure_input(
                content,
                target,
                "API key",
                "Paste API key (saved locally with 0600 permissions)",
                382.,
                408.,
            );
            let clear_key_button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Clear key") => Obj, target => Obj, selector("clearApiKey:\0") => Sel);
            add(content, clear_key_button, Rect::new(577., 380., 99., 27.));
            let question = input(
                content,
                target,
                "Question",
                "Ask about geology, seismicity, observations, or a model result",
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
            let mcp_button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Copy MCP config") => Obj, target => Obj, selector("copyMcpConfig:\0") => Sel);
            add(content, mcp_button, Rect::new(18., 19., 140., 33.));
            let read = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Review reply…") => Obj, target => Obj, selector("reviewReply:\0") => Sel);
            add(content, read, Rect::new(166., 19., 145., 33.));
            let prepare = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Prepare request") => Obj, target => Obj, selector("composeRequest:\0") => Sel);
            add(content, prepare, Rect::new(324., 19., 155., 33.));
            let send_button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                string("Send reviewed request") => Obj, target => Obj, selector("sendStudiedRequest:\0") => Sel);
            add(content, send_button, Rect::new(486., 19., 190., 33.));
            set(
                question,
                "Explain the geology, observations, or modeled assemblage in this view.",
            );
            Form {
                window,
                target,
                provider,
                question,
                endpoint,
                model,
                api_key,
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
