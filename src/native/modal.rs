use super::ffi::{Obj, Sel, class, send};
use super::{
    basin_view, diagram_view, geochronology_view, metamorphic_view, structural_view,
    subsurface_view, transect_view,
};
use crate::packs::profile::Profile;
use std::cell::RefCell;

pub(super) struct Views {
    pub(super) basin: Slot<basin_view::Chart>,
    pub(super) diagram: Slot<diagram_view::View>,
    pub(super) geochronology: Slot<geochronology_view::Plot>,
    pub(super) metamorphic: Slot<metamorphic_view::Plot>,
    pub(super) structural: Slot<structural_view::Chart>,
    pub(super) subsurface: Slot<subsurface_view::View>,
    pub(super) terrain: Slot<Profile>,
    pub(super) transect: Slot<transect_view::View>,
}

impl Views {
    pub(super) const fn new() -> Self {
        Self {
            basin: Slot::new(),
            diagram: Slot::new(),
            geochronology: Slot::new(),
            metamorphic: Slot::new(),
            structural: Slot::new(),
            subsurface: Slot::new(),
            terrain: Slot::new(),
            transect: Slot::new(),
        }
    }
}

pub(super) struct Slot<T>(RefCell<Option<T>>);

impl<T> Slot<T> {
    const fn new() -> Self {
        Self(RefCell::new(None))
    }

    pub(super) fn read<R>(&self, read: impl FnOnce(&T) -> R) -> Option<R> {
        self.0.try_borrow().ok()?.as_ref().map(read)
    }

    pub(super) fn update<R>(&self, update: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.0.try_borrow_mut().ok()?.as_mut().map(update)
    }

    pub(super) fn present<R>(&self, view: T, run: impl FnOnce() -> R) -> Result<(R, T), String> {
        {
            let mut slot = self
                .0
                .try_borrow_mut()
                .map_err(|_| "This view is already in use.".to_string())?;
            if slot.is_some() {
                return Err("This view is already open.".into());
            }
            *slot = Some(view);
        }
        // AppKit's modal event loop invokes draw and control callbacks on this slot.
        let response = run();
        let view = self
            .0
            .take()
            .ok_or_else(|| "The modal view closed without its state.".to_string())?;
        Ok((response, view))
    }
}

pub(super) fn stop(code: isize) {
    unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        send!(app, "stopModalWithCode:" => (), code => isize);
    }
}

pub(super) extern "C" fn close(_: Obj, _: Sel, _: Obj) -> bool {
    stop(0);
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modal_callbacks_can_update_and_nested_views_keep_their_state() {
        let outer = Slot::new();
        let inner = Slot::new();
        let (response, outer_value) = outer
            .present(10, || {
                assert_eq!(outer.read(|value| *value), Some(10));
                assert!(
                    outer
                        .present(99, || panic!("an already open view must stay active"))
                        .is_err()
                );
                inner
                    .present(20, || {
                        outer.update(|value| *value += 1);
                        inner.update(|value| *value += 2);
                        7
                    })
                    .unwrap()
            })
            .unwrap();
        assert_eq!((response, outer_value), ((7, 22), 11));
        assert_eq!(outer.read(|value| *value), None);
        assert_eq!(inner.read(|value| *value), None);
    }
}
