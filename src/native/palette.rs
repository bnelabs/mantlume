//! Nonblocking native command search.

use super::{
    APP, Action, Mode, State, app,
    ffi::{
        NIL, Obj, Rect, Sel, allocation, class, register, release, rust_string, selector, send,
        string,
    },
    study_view,
};
use crate::data::Body;

const RESULTS: usize = 8;

pub(super) struct Panel {
    window: Obj,
    search: Obj,
    results: [Obj; RESULTS],
    status: Obj,
    target: Obj,
    view: Obj,
    actions: Vec<Action>,
}

impl Drop for Panel {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn commands(state: &State) -> Vec<(String, Action)> {
    let mut results = [
        ("AI assistant & provider setup", Action::AskAssistant),
        ("Grab map data for current view", Action::GrabCurrentView),
        ("Study workspace", Action::StudyWorkspace),
        ("Import data or open study", Action::Import),
        ("Preview a dataset or mapping recipe", Action::IngestPreview),
        ("Audit data quality", Action::AuditData),
        ("Stereonet & structural fabric", Action::StructuralView),
        ("Data sources and atlas packs", Action::OfflineLayers),
        ("Find a place", Action::Search),
        ("Go to coordinates", Action::Locate),
        ("Compare scientific scenarios", Action::Experiment),
        ("Dated specimens and geochronology", Action::DatedSamples),
        ("Export current workspace", Action::Export),
        ("Atlas", Action::Mode(Mode::Atlas)),
        ("Simulation", Action::Mode(Mode::Simulation)),
        ("Crystals", Action::Mode(Mode::Crystals)),
        ("Research guide", Action::Mode(Mode::Guide)),
        ("Whole-rock Gibbs equilibrium", Action::WholeRockExample),
        (
            "Amphibolite capsule benchmark",
            Action::AmphiboliteBenchmark,
        ),
    ]
    .map(|(title, action)| (title.to_owned(), action))
    .to_vec();
    if state.study.open {
        results.extend([
            (
                "Study evidence".into(),
                Action::Study(study_view::Action::Tab(study_view::Tab::Evidence)),
            ),
            (
                "Study assistant".into(),
                Action::Study(study_view::Action::Tab(study_view::Tab::Assistant)),
            ),
            (
                "Study cross-section".into(),
                Action::Study(study_view::Action::Section),
            ),
            (
                "Export research paper".into(),
                Action::Study(study_view::Action::Paper),
            ),
        ]);
    }
    results.extend(
        Body::ALL
            .into_iter()
            .map(|body| (format!("Show {}", body.name()), Action::Body(body))),
    );
    for (index, site) in state.sites.iter().enumerate() {
        results.push((
            format!("{} · {}", site.name, site.body.name()),
            Action::CataloguedSite(index),
        ));
    }
    results
}

fn match_score(title: &str, query: &str) -> Option<usize> {
    let title = title.to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    if let Some(start) = title.find(query) {
        return Some(start);
    }
    let mut next = title.chars();
    let mut gaps = 0;
    for character in query.chars().filter(|character| !character.is_whitespace()) {
        gaps += next.position(|value| value == character)?;
    }
    Some(100 + gaps)
}

fn update(query: &str) {
    let query = query.trim().to_lowercase();
    let Some(commands) = super::try_with_state(commands_for_state) else {
        return;
    };
    let mut matches = commands
        .into_iter()
        .filter_map(|(title, action)| Some((match_score(&title, &query)?, title, action)))
        .collect::<Vec<_>>();
    matches.sort_by_key(|(score, _, _)| *score);
    matches.truncate(RESULTS);
    let controls = APP.with(|app| {
        let mut state = app.palette.borrow_mut();
        let panel = state.as_mut()?;
        panel.actions = matches.iter().map(|(_, _, action)| *action).collect();
        Some((panel.results, panel.status))
    });
    let Some((controls, status)) = controls else {
        return;
    };
    unsafe {
        send!(status, "setHidden:" => (), !matches.is_empty() => bool);
        for (index, control) in controls.into_iter().enumerate() {
            send!(control, "setHidden:" => (), index >= matches.len() => bool);
            if let Some((_, title, _)) = matches.get(index) {
                send!(control, "setTitle:" => (), string(title) => Obj);
            }
        }
    }
}

fn commands_for_state(state: &mut State) -> Vec<(String, Action)> {
    commands(state)
}

extern "C" fn changed(_: Obj, _: Sel, notification: Obj) {
    let query = unsafe {
        let field = send!(notification, "object" => Obj);
        rust_string(send!(field, "stringValue" => Obj))
    };
    update(&query);
}

fn choose(index: usize) -> bool {
    let choice = APP.with(|app| {
        let panel = app.palette.borrow();
        let panel = panel.as_ref()?;
        Some((panel.window, panel.view, *panel.actions.get(index)?))
    });
    let Some((window, view, action)) = choice else {
        return false;
    };
    unsafe {
        send!(window, "orderOut:" => (), NIL => Obj);
        let main = send!(view, "window" => Obj);
        send!(main, "makeKeyAndOrderFront:" => (), NIL => Obj);
        let _ = send!(main, "makeFirstResponder:" => bool, view => Obj);
    }
    app::perform(view, action);
    true
}

extern "C" fn pressed(_: Obj, _: Sel, button: Obj) {
    let index = unsafe { send!(button, "tag" => isize) };
    if let Ok(index) = usize::try_from(index) {
        choose(index);
    }
}

extern "C" fn control_command(_: Obj, _: Sel, _: Obj, editor: Obj, command: Sel) -> bool {
    if command == selector("insertNewline:\0") {
        if !editor.is_null() {
            let query = unsafe { rust_string(send!(editor, "string" => Obj)) };
            update(&query);
        }
        return choose(0);
    }
    if command == selector("cancelOperation:\0") {
        let window = APP.with(|app| app.palette.borrow().as_ref().map(|panel| panel.window));
        if let Some(window) = window {
            unsafe {
                send!(window, "orderOut:" => (), NIL => Obj);
            }
        }
        return true;
    }
    false
}

pub(super) fn show(view: Obj) {
    if !APP.with(|app| app.palette.borrow().is_some()) {
        let target_class = register(
            c"PalikoiCommandPaletteTarget",
            class(c"NSObject"),
            &[
                (
                    selector("controlTextDidChange:\0"),
                    changed as *const (),
                    c"v@:@",
                ),
                (selector("chooseCommand:\0"), pressed as *const (), c"v@:@"),
                (
                    selector("control:textView:doCommandBySelector:\0"),
                    control_command as *const (),
                    c"B@:@@:",
                ),
            ],
        );
        let panel = unsafe {
            let target = send!(allocation(target_class), "init" => Obj);
            let window = send!(allocation(class(c"NSPanel")), "initWithContentRect:styleMask:backing:defer:" => Obj,
                Rect::new(0., 0., 490., 389.) => Rect, 3_usize => usize, 2_usize => usize, false => bool);
            send!(window, "setTitle:" => (), string("Palikoi Commands") => Obj);
            send!(window, "setReleasedWhenClosed:" => (), false => bool);
            let content = send!(window, "contentView" => Obj);
            let search = send!(allocation(class(c"NSSearchField")), "initWithFrame:" => Obj,
                Rect::new(18., 342., 454., 30.) => Rect);
            send!(search, "setPlaceholderString:" => (), string("Search commands, bodies and places") => Obj);
            send!(search, "setAccessibilityLabel:" => (), string("Search Palikoi commands") => Obj);
            send!(search, "setDelegate:" => (), target => Obj);
            send!(content, "addSubview:" => (), search => Obj);
            release(search);
            let status = send!(class(c"NSTextField"), "labelWithString:" => Obj, string("No matching commands") => Obj);
            send!(status, "setFrame:" => (), Rect::new(26., 302., 438., 22.) => Rect);
            send!(content, "addSubview:" => (), status => Obj);
            let results = std::array::from_fn(|index| {
                let button = send!(class(c"NSButton"), "buttonWithTitle:target:action:" => Obj,
                    string("") => Obj, target => Obj, selector("chooseCommand:\0") => Sel);
                send!(button, "setTag:" => (), index as isize => isize);
                send!(button, "setFrame:" => (), Rect::new(18., 300. - index as f64 * 37., 454., 31.) => Rect);
                send!(content, "addSubview:" => (), button => Obj);
                button
            });
            Panel {
                window,
                search,
                results,
                status,
                target,
                view,
                actions: Vec::new(),
            }
        };
        APP.with(|app| app.palette.replace(Some(panel)));
    }
    let (window, search) = APP.with(|app| {
        let palette = app.palette.borrow();
        let panel = palette.as_ref().expect("Command panel constructed");
        (panel.window, panel.search)
    });
    update("");
    unsafe {
        send!(search, "setStringValue:" => (), string("") => Obj);
        send!(window, "center" => ());
        send!(window, "makeKeyAndOrderFront:" => (), NIL => Obj);
        let _ = send!(window, "makeFirstResponder:" => bool, search => Obj);
    }
}
