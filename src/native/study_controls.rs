//! Nonblocking parameter and manuscript controls, owned by the workspace.

use super::{
    APP,
    app::redraw,
    ffi::{
        NIL, Obj, Rect, Sel, allocation, class, register, release, rust_string, selector, send,
        string,
    },
    paper_view, try_with_state,
};
use crate::{json::Value, project::study};

pub(super) type SensitivityInput = (&'static study::Sensitivity, f64);

enum Task {
    Radius,
    Sensitivity {
        digest: String,
        values: Vec<SensitivityInput>,
    },
    Paper {
        document: Box<Value>,
        editor: bool,
    },
}

pub(super) struct Form {
    window: Obj,
    target: Obj,
    main: Obj,
    input: Obj,
    description: Obj,
    task: Task,
}

impl Drop for Form {
    fn drop(&mut self) {
        release(self.window);
        release(self.target);
    }
}

fn describe(message: &str) {
    let label = APP.with(|app| {
        app.study_controls
            .try_borrow()
            .ok()?
            .as_ref()
            .map(|form| form.description)
    });
    if let Some(label) = label {
        unsafe {
            send!(label,"setStringValue:"=>(),string(message)=>Obj);
        }
    }
}

fn sensitivity_label(input: &study::Sensitivity) -> String {
    format!("{}–{} {}", input.min, input.max, input.units)
}

extern "C" fn changed(_: Obj, _: Sel, sender: Obj) {
    let index = unsafe { send!(sender,"indexOfSelectedItem"=>isize) }.max(0) as usize;
    let input = APP.with(|app| {
        let state = app.study_controls.try_borrow().ok()?;
        let form = state.as_ref()?;
        let Task::Sensitivity { values, .. } = &form.task else {
            return None;
        };
        let (parameter, baseline) = *values.get(index)?;
        Some((form.input, parameter, baseline))
    });
    if let Some((control, parameter, baseline)) = input {
        unsafe {
            send!(control,"setStringValue:"=>(),string(&baseline.to_string())=>Obj);
        }
        describe(&sensitivity_label(parameter));
    }
}

extern "C" fn action(_: Obj, _: Sel, sender: Obj) {
    let code = unsafe { send!(sender,"tag"=>isize) };
    let Some((window, main, text, chooser, task)) = APP.with(|app| {
        let state = app.study_controls.try_borrow().ok()?;
        let form = state.as_ref()?;
        let text = unsafe { rust_string(send!(form.input,"stringValue"=>Obj)) };
        let window = form.window;
        let content = unsafe { send!(window,"contentView"=>Obj) };
        let chooser = unsafe { send!(content,"viewWithTag:"=>Obj,100isize=>isize) };
        let task = match &form.task {
            Task::Radius => Task::Radius,
            Task::Sensitivity { digest, values } => Task::Sensitivity {
                digest: digest.clone(),
                values: values.clone(),
            },
            Task::Paper { document, editor } => Task::Paper {
                document: document.clone(),
                editor: *editor,
            },
        };
        Some((window, form.main, text, chooser, task))
    }) else {
        return;
    };
    if code == 0 {
        unsafe {
            send!(window,"close"=>());
        }
        return;
    }
    let Ok(number) = text.trim().replace(',', ".").parse::<f64>() else {
        describe("Enter a finite numerical value.");
        return;
    };
    let result = match task {
        Task::Radius => {
            if (0.001..=500.0).contains(&number) {
                try_with_state(|state| super::study_view::radius(state, number))
                    .ok_or_else(|| "The Study workspace is refreshing.".to_owned())
            } else {
                Err("Enter a radius from 0.001 to 500 km.".into())
            }
        }
        Task::Sensitivity { digest, values } => {
            let index = unsafe { send!(chooser,"indexOfSelectedItem"=>isize) }.max(0) as usize;
            values
                .get(index)
                .ok_or_else(|| "Select a model parameter.".to_owned())
                .and_then(|(parameter, _)| {
                    super::study_view::prepare_for_project(&digest, parameter.key, number)
                })
        }
        Task::Paper { document, .. } => paper_view::write_or_edit(&document, number, code == 2),
    };
    if let Err(error) = result {
        describe(&error);
    } else {
        unsafe {
            send!(window,"close"=>());
        }
        if !main.is_null() {
            redraw(main);
        }
    }
}

pub(super) fn radius(main: Obj) {
    if let Some(value) = try_with_state(|state| super::study_view::current_radius(state)) {
        open(main, Task::Radius, value);
    }
}

pub(super) fn sensitivity(main: Obj) -> Result<(), String> {
    let (digest, values) = try_with_state(|state| super::study_view::sensitivity_inputs(state))
        .ok_or("The Study workspace is refreshing.")??;
    let start = values
        .first()
        .ok_or("The project has no available sensitivity input.")?
        .1;
    open(main, Task::Sensitivity { digest, values }, start);
    Ok(())
}

pub(super) fn paper(document: &Value) {
    open(
        NIL,
        Task::Paper {
            document: Box::new(document.clone()),
            editor: paper_view::editor_path().is_some(),
        },
        crate::project::paper_evidence::DEFAULT_RADIUS_KM,
    );
}

fn open(main: Obj, task: Task, start: f64) {
    let target_class = register(
        c"PalikoiStudyControlTarget",
        class(c"NSObject"),
        &[
            (
                selector("changeParameter:\0"),
                changed as *const (),
                c"v@:@",
            ),
            (selector("applyControl:\0"), action as *const (), c"v@:@"),
        ],
    );
    let (title, label, description, primary, editor) = match &task {
        Task::Radius => (
            "Study area",
            "Search radius (km)",
            "0.001–500 km".into(),
            "Apply radius",
            false,
        ),
        Task::Sensitivity { values, .. } => (
            "Preview sensitivity",
            "Proposed value",
            sensitivity_label(values[0].0),
            "Prepare preview",
            false,
        ),
        Task::Paper { editor, .. } => (
            "Research manuscript",
            "Study radius (km)",
            "0.1–500 km of nearby atlas records".into(),
            "Save evidence…",
            *editor,
        ),
    };
    let form = unsafe {
        let target = send!(allocation(target_class),"init"=>Obj);
        let window = send!(allocation(class(c"NSPanel")),"initWithContentRect:styleMask:backing:defer:"=>Obj,
            Rect::new(0.,0.,550.,202.)=>Rect,3usize=>usize,2usize=>usize,false=>bool);
        send!(window,"setTitle:"=>(),string(title)=>Obj);
        send!(window,"setReleasedWhenClosed:"=>(),false=>bool);
        let content = send!(window,"contentView"=>Obj);
        if let Task::Sensitivity { values, .. } = &task {
            let chooser = send!(allocation(class(c"NSPopUpButton")),"initWithFrame:pullsDown:"=>Obj,
                Rect::new(18.,153.,506.,28.)=>Rect,false=>bool);
            for (parameter, _) in values {
                send!(chooser,"addItemWithTitle:"=>(),string(parameter.label)=>Obj);
            }
            send!(chooser,"setAccessibilityLabel:"=>(),string("Model sensitivity parameter")=>Obj);
            send!(chooser,"setTarget:"=>(),target=>Obj);
            send!(chooser,"setAction:"=>(),selector("changeParameter:\0")=>Sel);
            send!(chooser,"setTag:"=>(),100isize=>isize);
            send!(content,"addSubview:"=>(),chooser=>Obj);
            release(chooser);
        }
        let label_control = send!(class(c"NSTextField"),"labelWithString:"=>Obj,string(label)=>Obj);
        send!(label_control,"setFrame:"=>(),Rect::new(23.,115.,158.,24.)=>Rect);
        send!(content,"addSubview:"=>(),label_control=>Obj);
        let input = send!(allocation(class(c"NSTextField")),"initWithFrame:"=>Obj,Rect::new(185.,115.,342.,27.)=>Rect);
        send!(input,"setStringValue:"=>(),string(&start.to_string())=>Obj);
        send!(input,"setAccessibilityLabel:"=>(),string(label)=>Obj);
        send!(content,"addSubview:"=>(),input=>Obj);
        release(input);
        let note = send!(class(c"NSTextField"),"labelWithString:"=>Obj,string(&description)=>Obj);
        send!(note,"setFrame:"=>(),Rect::new(23.,77.,514.,23.)=>Rect);
        send!(content,"addSubview:"=>(),note=>Obj);
        for (index, name, x, width) in [
            (0, "Close", 19., 81.),
            (1, primary, 357., 169.),
            (2, "Open manuscript editor", 176., 174.),
        ] {
            if index == 2 && !editor {
                continue;
            }
            let button = send!(class(c"NSButton"),"buttonWithTitle:target:action:"=>Obj,
                string(name)=>Obj,target=>Obj,selector("applyControl:\0")=>Sel);
            send!(button,"setFrame:"=>(),Rect::new(x,19.,width,30.)=>Rect);
            send!(button,"setTag:"=>(),index=>isize);
            send!(button,"setAccessibilityLabel:"=>(),string(name)=>Obj);
            if index == 1 {
                send!(button,"setKeyEquivalent:"=>(),string("\r")=>Obj);
            }
            if index == 0 {
                send!(button,"setKeyEquivalent:"=>(),string("\u{1b}")=>Obj);
            }
            send!(content,"addSubview:"=>(),button=>Obj);
        }
        send!(window,"center"=>());
        Form {
            window,
            target,
            main,
            input,
            description: note,
            task,
        }
    };
    let (window, input) = (form.window, form.input);
    if let Some(old) = APP.with(|app| app.study_controls.replace(Some(form))) {
        unsafe {
            send!(old.window,"close"=>());
        }
    }
    unsafe {
        send!(window,"makeKeyAndOrderFront:"=>(),NIL=>Obj);
        let _ = send!(window,"makeFirstResponder:"=>bool,input=>Obj);
    }
}
