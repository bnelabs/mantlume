//! A local data-quality inspector hosted in an AppKit window.

use super::{
    APP,
    dialogs::{experiment_notice, panel_path},
    ffi::{NIL, Obj, Pool, Rect, allocation, class, release, send, string},
    try_with_state,
};
use crate::json::Value;

#[link(name = "WebKit", kind = "framework")]
unsafe extern "C" {
    #[link_name = "OBJC_CLASS_$_WKWebView"]
    static WEB_VIEW_CLASS: u8;
}

pub(super) struct Panel {
    window: Obj,
    view: Obj,
}

impl Panel {
    fn new() -> Self {
        unsafe {
            let frame = Rect::new(0.0, 0.0, 1120.0, 760.0);
            let window = send!(allocation(class(c"NSWindow")), "initWithContentRect:styleMask:backing:defer:" => Obj,
                frame => Rect, 15usize => usize, 2usize => usize, false => bool);
            send!(window, "setReleasedWhenClosed:" => (), false => bool);
            send!(window, "setTitle:" => (), string("Data quality") => Obj);
            let configuration = send!(allocation(class(c"WKWebViewConfiguration")), "init" => Obj);
            let store = send!(class(c"WKWebsiteDataStore"), "nonPersistentDataStore" => Obj);
            send!(configuration, "setWebsiteDataStore:" => (), store => Obj);
            let view_class: Obj = (&raw const WEB_VIEW_CLASS).cast_mut().cast();
            let view = send!(allocation(view_class), "initWithFrame:configuration:" => Obj,
                frame => Rect, configuration => Obj);
            release(configuration);
            send!(view, "setAccessibilityLabel:" => (), string("Data quality findings, map, and diagnostic plots") => Obj);
            send!(view, "setAutoresizingMask:" => (), 18usize => usize);
            send!(window, "setContentView:" => (), view => Obj);
            release(view);
            send!(window, "center" => ());
            Self { window, view }
        }
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        release(self.window);
    }
}

pub(super) fn review(report: &Value) -> Result<(), String> {
    let html = crate::qa::dashboard(report)?;
    let (window, view) = APP.with(|app| {
        let mut state = app.quality_view.borrow_mut();
        let panel = state.get_or_insert_with(Panel::new);
        (panel.window, panel.view)
    });
    unsafe {
        let _ = send!(view, "loadHTMLString:baseURL:" => Obj, string(&html) => Obj, NIL => Obj);
        send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
    }
    Ok(())
}

pub(super) fn open() {
    let _pool = Pool::new();
    let picker = unsafe {
        let panel = send!(class(c"NSOpenPanel"), "openPanel" => Obj);
        send!(panel, "setTitle:" => (), string("Audit data quality") => Obj);
        send!(panel, "setPrompt:" => (), string("Audit") => Obj);
        send!(panel, "setMessage:" => (), string("Choose a table, atlas pack, ingest pack, or saved project.") => Obj);
        send!(panel, "setCanChooseDirectories:" => (), true => bool);
        panel
    };
    let Some(path) = panel_path(picker) else {
        return;
    };
    let result = try_with_state(|state| {
        let installed = state
            .datasets
            .iter()
            .map(|layer| &layer.pack)
            .collect::<Vec<_>>();
        crate::qa::audit(&path, &installed)
    })
    .unwrap_or_else(|| {
        Err("The atlas is refreshing. Open the data quality inspector again.".into())
    });
    if let Err(error) = result.and_then(|report| review(&report)) {
        experiment_notice("Data quality", &error);
    }
}
