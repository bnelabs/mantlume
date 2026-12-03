use super::ffi::{Obj, Pool, Rect, allocation, class, release, rust_string, send, string};
use std::path::PathBuf;

pub(super) fn open_source(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    unsafe {
        let workspace = send!(class(c"NSWorkspace"), "sharedWorkspace" => Obj);
        let url = send!(class(c"NSURL"), "URLWithString:" => Obj, string(url) => Obj);
        send!(workspace, "openURL:" => bool, url => Obj);
    }
}

pub(super) fn text_input(title: &str, message: &str, initial: &str) -> Option<String> {
    let _pool = Pool::new();
    unsafe {
        let alert = alert(title, message);
        send!(alert, "addButtonWithTitle:" => Obj, string("Continue") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let field = send!(allocation(class(c"NSTextField")), "initWithFrame:" => Obj, Rect::new(0., 0., 405., 25.) => Rect);
        send!(field, "setStringValue:" => (), string(initial) => Obj);
        send!(alert, "setAccessoryView:" => (), field => Obj);
        let window = send!(alert, "window" => Obj);
        send!(window, "setInitialFirstResponder:" => (), field => Obj);
        let response = send!(alert, "runModal" => isize);
        let result = (response == 1000).then(|| rust_string(send!(field, "stringValue" => Obj)));
        release(field);
        release(alert);
        result
    }
}

pub(super) fn alert(title: &str, message: &str) -> Obj {
    unsafe {
        let alert = send!(allocation(class(c"NSAlert")), "init" => Obj);
        send!(alert, "setMessageText:" => (), string(title) => Obj);
        send!(alert, "setInformativeText:" => (), string(message) => Obj);
        alert
    }
}

pub(super) fn popup(origin: Rect, labels: &[String]) -> Obj {
    unsafe {
        let picker = send!(allocation(class(c"NSPopUpButton")), "initWithFrame:pullsDown:" => Obj, origin => Rect, false => bool);
        for label in labels {
            send!(picker, "addItemWithTitle:" => (), string(label) => Obj);
        }
        picker
    }
}

pub(super) fn choose(title: &str, message: &str, labels: &[String]) -> Option<usize> {
    let _pool = Pool::new();
    unsafe {
        let alert = alert(title, message);
        send!(alert, "addButtonWithTitle:" => Obj, string("Continue") => Obj);
        send!(alert, "addButtonWithTitle:" => Obj, string("Cancel") => Obj);
        let picker = popup(Rect::new(0., 0., 405., 28.), labels);
        send!(alert, "setAccessoryView:" => (), picker => Obj);
        let response = send!(alert, "runModal" => isize);
        let result =
            (response == 1000).then(|| send!(picker, "indexOfSelectedItem" => isize) as usize);
        release(picker);
        release(alert);
        result
    }
}

pub(super) fn panel_path(panel: Obj) -> Option<PathBuf> {
    unsafe {
        if send!(panel, "runModal" => isize) != 1 {
            return None;
        }
        let url = send!(panel, "URL" => Obj);
        let path = rust_string(send!(url, "path" => Obj));
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

pub(super) fn show_source_records(title: &str, summary: &str, report: &str) {
    let _pool = Pool::new();
    unsafe {
        let dialog = alert(title, summary);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Copy JSON") => Obj);
        let scroll = send!(allocation(class(c"NSScrollView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        let text = send!(allocation(class(c"NSTextView")), "initWithFrame:" => Obj, Rect::new(0., 0., 550., 270.) => Rect);
        send!(text, "setEditable:" => (), false => bool);
        send!(text, "setString:" => (), string(report) => Obj);
        send!(scroll, "setHasVerticalScroller:" => (), true => bool);
        send!(scroll, "setDocumentView:" => (), text => Obj);
        send!(dialog, "setAccessoryView:" => (), scroll => Obj);
        if send!(dialog, "runModal" => isize) == 1001 {
            let pasteboard = send!(class(c"NSPasteboard"), "generalPasteboard" => Obj);
            send!(pasteboard, "clearContents" => isize);
            send!(pasteboard, "setString:forType:" => bool, string(report) => Obj, string("public.utf8-plain-text") => Obj);
        }
        release(text);
        release(scroll);
        release(dialog);
    }
}

pub(super) fn experiment_notice(title: &str, message: &str) {
    unsafe {
        let dialog = alert(title, message);
        send!(dialog, "runModal" => isize);
        release(dialog);
    }
}
