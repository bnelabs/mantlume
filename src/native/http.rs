use super::ffi::{NIL, Obj, Sel, allocation, class, register, release, selector, send, string};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

type Completion = Box<dyn FnOnce(Result<Vec<u8>, String>) + Send>;

struct Transfer {
    done: Completion,
    bytes: Vec<u8>,
    limit: usize,
    oversized: bool,
}

static TRANSFERS: LazyLock<Mutex<HashMap<usize, Transfer>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

extern "C" fn receive(_: Obj, _: Sel, _: Obj, task: Obj, data: Obj) {
    let mut transfers = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(transfer) = transfers.get_mut(&(task as usize)) else {
        return;
    };
    unsafe {
        let length = send!(data, "length" => usize);
        if length > transfer.limit.saturating_sub(transfer.bytes.len()) {
            transfer.oversized = true;
            drop(transfers);
            send!(task, "cancel" => ());
            return;
        }
        let bytes = send!(data, "bytes" => *const u8);
        if length > 0 && !bytes.is_null() {
            transfer
                .bytes
                .extend_from_slice(std::slice::from_raw_parts(bytes, length));
        }
    }
}

extern "C" fn finish(_: Obj, _: Sel, _: Obj, task: Obj, error: Obj) {
    let Some(transfer) = TRANSFERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&(task as usize))
    else {
        return;
    };
    let result = if transfer.oversized {
        Err(format!(
            "The response exceeds the {} byte limit.",
            transfer.limit
        ))
    } else if !error.is_null() {
        Err("The publisher could not be reached or the request timed out.".into())
    } else {
        let status = unsafe {
            let response = send!(task, "response" => Obj);
            if send!(response, "isKindOfClass:" => bool, class(c"NSHTTPURLResponse") => Obj) {
                send!(response, "statusCode" => isize)
            } else {
                0
            }
        };
        if status != 200 {
            Err(format!("The publisher returned HTTP status {status}."))
        } else if transfer.bytes.is_empty() {
            Err("The publisher returned an empty response.".into())
        } else {
            Ok(transfer.bytes)
        }
    };
    (transfer.done)(result);
}

pub(super) struct Session(Obj);

impl Session {
    pub(super) fn new(connections: usize, request_timeout: f64, resource_timeout: f64) -> Self {
        let mut delegate_class = class(c"PalikoiHTTPDelegate");
        if delegate_class.is_null() {
            delegate_class = register(
                c"PalikoiHTTPDelegate",
                class(c"NSObject"),
                &[
                    (
                        selector("URLSession:dataTask:didReceiveData:\0"),
                        receive as *const (),
                        c"v@:@@@",
                    ),
                    (
                        selector("URLSession:task:didCompleteWithError:\0"),
                        finish as *const (),
                        c"v@:@@@",
                    ),
                ],
            );
        }
        unsafe {
            let configuration =
                send!(class(c"NSURLSessionConfiguration"), "ephemeralSessionConfiguration" => Obj);
            send!(configuration, "setURLCache:" => (), NIL => Obj);
            send!(configuration, "setHTTPMaximumConnectionsPerHost:" => (), connections as isize => isize);
            send!(configuration, "setTimeoutIntervalForRequest:" => (), request_timeout => f64);
            send!(configuration, "setTimeoutIntervalForResource:" => (), resource_timeout => f64);
            let delegate = send!(allocation(delegate_class), "init" => Obj);
            let session = send!(class(c"NSURLSession"), "sessionWithConfiguration:delegate:delegateQueue:" => Obj,
                configuration => Obj, delegate => Obj, NIL => Obj);
            release(delegate);
            Self(send!(session, "retain" => Obj))
        }
    }

    pub(super) fn fetch(
        &self,
        url: &str,
        accept: Option<&str>,
        timeout: f64,
        limit: usize,
        done: impl FnOnce(Result<Vec<u8>, String>) + Send + 'static,
    ) -> bool {
        if !url.starts_with("https://") {
            return false;
        }
        unsafe {
            let url = send!(class(c"NSURL"), "URLWithString:" => Obj, string(url) => Obj);
            if url.is_null() {
                return false;
            }
            let request = send!(class(c"NSMutableURLRequest"), "requestWithURL:cachePolicy:timeoutInterval:" => Obj,
                url => Obj, 1_usize => usize, timeout => f64);
            if let Some(accept) = accept {
                send!(request, "setValue:forHTTPHeaderField:" => (), string(accept) => Obj, string("Accept") => Obj);
            }
            let task = send!(self.0, "dataTaskWithRequest:" => Obj, request => Obj);
            if task.is_null() {
                return false;
            }
            TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).insert(
                task as usize,
                Transfer {
                    done: Box::new(done),
                    bytes: Vec::new(),
                    limit,
                    oversized: false,
                },
            );
            send!(task, "resume" => ());
        }
        true
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            send!(self.0, "invalidateAndCancel" => ());
            release(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::ffi::Pool;
    use crate::packs::public_data::{MAX_RESPONSE_BYTES, Response, product};
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    #[ignore = "requires the public Geoscience Australia and NASA PDS APIs"]
    fn native_session_loads_publisher_json() {
        let _pool = Pool::new();
        let session = Session::new(1, 12.0, 35.0);
        for (id, region) in [
            ("au-interpreted-ages", "WA"),
            ("pds-supercam-collections", "all"),
        ] {
            let product = product(id).unwrap();
            let url = product.query(region, 3, 0).unwrap();
            let (sender, receiver) = mpsc::channel();
            assert!(session.fetch(
                &url,
                Some("application/json"),
                12.0,
                MAX_RESPONSE_BYTES as usize,
                move |result| {
                    let _ = sender.send(result);
                }
            ));
            let bytes = receiver
                .recv_timeout(Duration::from_secs(36))
                .unwrap()
                .unwrap();
            let response = Response::parse(product, bytes).unwrap();
            response.matches_query(region, 3).unwrap();
            assert_eq!(response.records().len(), 3);
        }
    }
}
