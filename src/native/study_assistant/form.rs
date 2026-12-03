//! Native provider and pre-send review controls.

use super::{Pending, Profile};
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
    pending: Option<Pending>,
}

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

fn mode(provider: Obj) -> bool {
    unsafe { send!(provider, "indexOfSelectedItem" => isize) == 1 }
}

fn preference(remote: bool, item: &str) -> String {
    let prefix = if remote { "Remote" } else { "Local" };
    format!("PalikoiStudyAssistant{prefix}{item}")
}

fn load(remote: bool, item: &str) -> String {
    unsafe {
        let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
        rust_string(
            send!(defaults, "stringForKey:" => Obj, string(&preference(remote, item)) => Obj),
        )
    }
}

fn save(profile: &Profile) {
    let remote = profile.key_env.is_some();
    for (name, value) in [
        ("Endpoint", profile.endpoint.as_str()),
        ("Model", profile.model.as_str()),
        ("KeyEnv", profile.key_env.as_deref().unwrap_or("")),
    ] {
        unsafe {
            let defaults = send!(class(c"NSUserDefaults"), "standardUserDefaults" => Obj);
            send!(defaults, "setObject:forKey:" => (), string(value) => Obj,
                string(&preference(remote, name)) => Obj);
        }
    }
}

extern "C" fn choose_provider(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, key_env)) =
        controls(|form| (form.provider, form.endpoint, form.model, form.key_env))
    else {
        return;
    };
    let remote = mode(provider);
    set(endpoint, &load(remote, "Endpoint"));
    set(model, &load(remote, "Model"));
    set(key_env, &load(remote, "KeyEnv"));
    unsafe {
        send!(key_env, "setEnabled:" => (), remote => bool);
    }
    clear("Prepare the exact request to review the data and destination.");
}

extern "C" fn invalidate(_: Obj, _: Sel, _: Obj) {
    clear("Prepare a new request preview after editing.");
}

extern "C" fn compose(_: Obj, _: Sel, _: Obj) {
    let Some((provider, endpoint, model, key_env, question, minimize)) = controls(|form| {
        (
            form.provider,
            form.endpoint,
            form.model,
            form.key_env,
            form.question,
            form.minimize,
        )
    }) else {
        return;
    };
    let profile = Profile {
        endpoint: value(endpoint),
        model: value(model),
        key_env: mode(provider).then(|| value(key_env)),
    };
    let minimize = unsafe { send!(minimize, "state" => isize) == 1 };
    match super::prepare(profile, value(question), minimize) {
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
            save(&pending.profile);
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
    let Some((window, request)) = state else {
        return;
    };
    match super::submit(request) {
        Ok(()) => {
            clear("The reviewed request was sent.");
            unsafe {
                send!(window, "orderOut:" => (), NIL => Obj);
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

unsafe fn add(content: Obj, control: Obj, rect: Rect) {
    unsafe {
        send!(control, "setFrame:" => (), rect => Rect);
        send!(content, "addSubview:" => (), control => Obj);
    }
}

unsafe fn label(content: Obj, name: &str, x: f64, y: f64, width: f64) -> Obj {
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
            send!(provider, "addItemWithTitle:" => (), string("Local loopback") => Obj);
            send!(provider, "addItemWithTitle:" => (), string("Remote HTTPS · OpenAI compatible") => Obj);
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
                string("Omit coordinates, nearby records and prior turns") => Obj, target => Obj, selector("invalidatePreview:\0") => Sel);
            send!(minimize, "setState:" => (), 1_isize => isize);
            add(content, minimize, Rect::new(164., 318., 512., 26.));
            let status = label(content, "", 22., 283., 650.);
            let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, Rect::new(22., 63., 654., 212.) => Rect);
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
                pending: None,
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
