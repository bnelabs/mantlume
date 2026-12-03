//! Expose controls in the drawn workspace through AppKit accessibility.

use super::ffi::{
    NIL, Obj, Rect, Sel, allocation, class, register, release, rust_string, selector, send, string,
};
use super::{APP, Action, Mode, State, perform, redraw, study_view, try_with_state, with_state};
use std::cell::{Cell, RefCell};

#[derive(PartialEq)]
struct Element {
    frame: [f64; 4],
    label: String,
    index: Option<usize>,
}

struct View {
    specs: Vec<Element>,
    array: Obj,
}

impl Drop for View {
    fn drop(&mut self) {
        release(self.array);
    }
}

pub(super) struct Accessibility {
    element_class: Cell<Obj>,
    view: RefCell<Option<View>>,
}

impl Accessibility {
    pub(super) const fn new() -> Self {
        Self {
            element_class: Cell::new(NIL),
            view: RefCell::new(None),
        }
    }
}

pub(super) fn register_elements() {
    let element_class = register(
        c"PalikoiStudyAccessibilityButton",
        class(c"NSAccessibilityElement"),
        &[(
            selector("accessibilityPerformPress\0"),
            press as *const (),
            c"B@:",
        )],
    );
    APP.with(|app| app.accessibility.element_class.set(element_class));
}

fn spec(rect: Rect, label: String, index: Option<usize>) -> Element {
    Element {
        frame: [rect.x(), rect.y(), rect.w(), rect.h()],
        label,
        index,
    }
}

pub(super) fn synchronize(view: Obj) {
    let specs = with_state(|state| {
        let mut elements = Vec::new();
        if state.study.open {
            elements.push(spec(
                state.layout().right,
                study_view::accessibility_summary(state),
                None,
            ));
        }
        elements.extend(state.hits.iter().enumerate().filter_map(|(index, hit)| {
            let name = hit.label.as_ref()?;
            let label = match hit.action {
                Action::Zoom(by) if by > 1.0 => "Zoom in",
                Action::Zoom(_) => "Zoom out",
                Action::Reset => "Reset map",
                _ => name,
            };
            Some(spec(hit.rect, label.into(), Some(index)))
        }));
        elements
    });
    if APP.with(|app| {
        app.accessibility
            .view
            .borrow()
            .as_ref()
            .is_some_and(|current| current.specs == specs)
    }) {
        return;
    }
    let element_class = APP.with(|app| app.accessibility.element_class.get());
    let array = unsafe {
        let array = send!(allocation(class(c"NSMutableArray")), "initWithCapacity:" => Obj, specs.len() => usize);
        for spec in &specs {
            let [x, y, width, height] = spec.frame;
            let button = spec.index.is_some();
            let cls = if button {
                element_class
            } else {
                class(c"NSAccessibilityElement")
            };
            let node = send!(allocation(cls), "init" => Obj);
            send!(node, "setAccessibilityElement:" => (), true => bool);
            send!(node, "setAccessibilityParent:" => (), view => Obj);
            send!(node, "setAccessibilityLabel:" => (), string(&spec.label) => Obj);
            send!(node, "setAccessibilityRole:" => (), string(if button { "AXButton" } else { "AXStaticText" }) => Obj);
            send!(node, "setAccessibilityFrameInParentSpace:" => (), Rect::new(x, y, width, height) => Rect);
            if let Some(index) = spec.index {
                send!(node, "setAccessibilityEnabled:" => (), true => bool);
                send!(node, "setAccessibilityIdentifier:" => (), string(&index.to_string()) => Obj);
            }
            send!(array, "addObject:" => (), node => Obj);
            release(node);
        }
        array
    };
    let previous = APP.with(|app| app.accessibility.view.replace(Some(View { specs, array })));
    drop(previous);
}

pub(super) extern "C" fn children(_: Obj, _: Sel) -> Obj {
    APP.with(|app| {
        app.accessibility
            .view
            .borrow()
            .as_ref()
            .map_or(NIL, |view| view.array)
    })
}

pub(super) extern "C" fn role(_: Obj, _: Sel) -> Obj {
    string("AXGroup")
}

pub(super) extern "C" fn label(_: Obj, _: Sel) -> Obj {
    string("Palikoi workspace")
}

extern "C" fn press(element: Obj, _: Sel) -> bool {
    let (index, view, name) = unsafe {
        (
            rust_string(send!(element, "accessibilityIdentifier" => Obj)).parse::<usize>(),
            send!(element, "accessibilityParent" => Obj),
            rust_string(send!(element, "accessibilityLabel" => Obj)),
        )
    };
    let Ok(index) = index else {
        return false;
    };
    let current = APP.with(|app| {
        app.accessibility
            .view
            .borrow()
            .as_ref()
            .is_some_and(|view| {
                view.specs
                    .iter()
                    .any(|item| item.index == Some(index) && item.label == name)
            })
    });
    if !current || view.is_null() {
        return false;
    }
    let action = try_with_state(|state| state.hits.get(index).map(|hit| hit.action)).flatten();
    if let Some(action) = action {
        perform(view, action);
        true
    } else {
        false
    }
}

fn move_focus(state: &mut State, reverse: bool) {
    let order = state
        .hits
        .iter()
        .filter(|hit| hit.label.is_some())
        .collect::<Vec<_>>();
    let len = order.len();
    if len == 0 {
        return;
    }
    let next = order
        .iter()
        .position(|hit| Some(hit.action) == state.study.focus)
        .map_or(if reverse { len - 1 } else { 0 }, |index| {
            (index + if reverse { len - 1 } else { 1 }) % len
        });
    state.study.focus = Some(order[next].action);
}

pub(super) fn keyboard(view: Obj, event: Obj, key: &str) -> bool {
    if !with_state(|state| state.mode == Mode::Atlas && state.study.open) {
        return false;
    }
    let modifiers = unsafe { send!(event, "modifierFlags" => usize) };
    if modifiers & (1 << 20) != 0 {
        return false;
    }
    match key {
        "\t" | "\u{19}" => {
            with_state(|state| move_focus(state, modifiers & (1 << 17) != 0 || key == "\u{19}"));
            redraw(view);
        }
        "\r" | " " => {
            let action = with_state(|state| {
                state.study.focus.filter(|action| {
                    state
                        .hits
                        .iter()
                        .any(|hit| hit.action == *action && hit.label.is_some())
                })
            });
            if let Some(action) = action {
                perform(view, action);
            }
        }
        "\u{f702}" | "\u{f703}" => {
            with_state(|state| {
                study_view::frame_step(state, if key == "\u{f702}" { -1 } else { 1 })
            });
            redraw(view);
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn voiceover_accessibility_audit_covers_native_inspectors() {
        let panels: [(&str, &str); 14] = [
            ("basin_view.rs", include_str!("basin_view.rs")),
            ("chart_view.rs", include_str!("chart_view.rs")),
            ("diagram_view.rs", include_str!("diagram_view.rs")),
            (
                "geochronology_view.rs",
                include_str!("geochronology_view.rs"),
            ),
            ("ingest_view.rs", include_str!("ingest_view.rs")),
            ("metamorphic_view.rs", include_str!("metamorphic_view.rs")),
            ("palette.rs", include_str!("palette.rs")),
            ("quality_view.rs", include_str!("quality_view.rs")),
            ("structural_view.rs", include_str!("structural_view.rs")),
            ("study_controls.rs", include_str!("study_controls.rs")),
            ("subsurface_view.rs", include_str!("subsurface_view.rs")),
            ("terrain_view.rs", include_str!("terrain_view.rs")),
            ("thin_section.rs", include_str!("thin_section.rs")),
            ("transect_view.rs", include_str!("transect_view.rs")),
        ];
        for (name, src) in panels {
            assert!(
                src.contains("setAccessibilityLabel:"),
                "native panel {name} is missing VoiceOver setAccessibilityLabel:"
            );
        }
    }
}
