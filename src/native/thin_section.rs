use super::ffi::{Obj, Pool, Rect, allocation, class, release, send, string};
use super::http::Session;
use super::{alert, choose, experiment_notice, open_source, with_state};
use crate::packs::{public_data::KINNAIRDY_SECTION, sha256_hex};
use std::cell::RefCell;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const CREDIT: &str =
    "Contains British Geological Survey materials © UKRI 2026 · Open Government Licence";

struct Image {
    name: &'static str,
    url: &'static str,
    digest: &'static str,
}

const IMAGES: [Image; 2] = [
    Image {
        name: "Plane-polarized light",
        url: "https://resources.bgs.ac.uk/petrologyThinSections/280000/281196.jpg",
        digest: "8798a80a5c3c59f2d2c6b3505cb72aa6df99a0c2490af66814e055e0dfc72970",
    },
    Image {
        name: "Cross-polarized light",
        url: "https://resources.bgs.ac.uk/petrologyThinSections/280000/281195.jpg",
        digest: "7f3d35c20531022cf76f5a7d180a665a0cdbf04aacbd6b62229bce1b02efc210",
    },
];

struct Pending {
    image: &'static Image,
    result: Receiver<Result<Vec<u8>, String>>,
    _session: Session,
}

thread_local! {
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
}

pub(super) const STUDY_NAME: &str = "West Buchan";

pub(super) fn browse() {
    let labels = [
        IMAGES[0].name.into(),
        IMAGES[1].name.into(),
        "Open BGS specimen record ↗".into(),
    ];
    match choose(
        "Kinnairdy thin sections · S93839",
        "BGS BRITROCKS 113799 · semipelite · approximately 31 mm field of view",
        &labels,
    ) {
        Some(index @ 0..=1) => fetch(&IMAGES[index]),
        Some(2) => open_source(KINNAIRDY_SECTION),
        _ => {}
    }
}

fn fetch(image: &'static Image) {
    if PENDING.with_borrow(Option::is_some) {
        experiment_notice("BGS thin sections", "An image request is in progress.");
        return;
    }
    let session = Session::new(1, 12.0, 30.0);
    let (send, result) = mpsc::channel();
    if session.fetch(
        image.url,
        Some("image/jpeg"),
        12.0,
        1024 * 1024,
        move |data| {
            let _ = send.send(data);
        },
    ) {
        PENDING.with_borrow_mut(|slot| {
            *slot = Some(Pending {
                image,
                result,
                _session: session,
            })
        });
        with_state(|state| state.status = format!("Loading S93839 · {}…", image.name));
    } else {
        experiment_notice("BGS thin sections", "The image request could not start.");
    }
}

pub(super) fn poll() -> bool {
    if !PENDING.with_borrow(Option::is_some) {
        return false;
    }
    let _pool = Pool::new();
    let modal = unsafe {
        let app = send!(class(c"NSApplication"), "sharedApplication" => Obj);
        send!(app, "modalWindow" => Obj)
    };
    if !modal.is_null() {
        return false;
    }
    let ready = PENDING.with_borrow_mut(|slot| {
        let result = match slot.as_ref()?.result.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err("The image request ended early.".into()),
            Err(TryRecvError::Empty) => return None,
        };
        Some((slot.take()?.image, result))
    });
    let Some((image, result)) = ready else {
        return false;
    };
    with_state(|state| state.status.clear());
    match result {
        Ok(bytes) if sha256_hex(&bytes) == image.digest => preview(image, &bytes),
        Ok(_) => experiment_notice(
            "BGS thin sections",
            "The publisher image differs from the verified rendition. The current file is available from the specimen record.",
        ),
        Err(error) => experiment_notice("BGS thin sections", &error),
    }
    true
}

fn preview(image: &Image, bytes: &[u8]) {
    unsafe {
        let data = send!(class(c"NSData"), "dataWithBytes:length:" => Obj,
            bytes.as_ptr() => *const u8, bytes.len() => usize);
        let photo = send!(allocation(class(c"NSImage")), "initWithData:" => Obj, data => Obj);
        if photo.is_null() {
            experiment_notice(
                "BGS thin sections",
                "AppKit could not decode the published JPEG.",
            );
            return;
        }
        let view = send!(allocation(class(c"NSImageView")), "initWithFrame:" => Obj,
            Rect::new(0.0, 0.0, 460.0, 304.52) => Rect);
        send!(view, "setImageScaling:" => (), 3isize => isize);
        send!(view, "setImage:" => (), photo => Obj);
        send!(view, "setAccessibilityLabel:" => (), string(image.name) => Obj);
        let caption = format!(
            "BGS S93839 · BRITROCKS 113799 · 1000 × 662 source pixels\nApprox. 31 mm field of view\n{CREDIT}"
        );
        let dialog = alert(image.name, &caption);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Done") => Obj);
        send!(dialog, "addButtonWithTitle:" => Obj, string("Open source image") => Obj);
        send!(dialog, "setAccessoryView:" => (), view => Obj);
        if send!(dialog, "runModal" => isize) == 1001 {
            open_source(image.url);
        }
        release(dialog);
        release(view);
        release(photo);
    }
}
