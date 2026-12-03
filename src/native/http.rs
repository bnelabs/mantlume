use super::ffi::{
    NIL, Obj, Sel, allocation, class, register, release, rust_string, selector, send, string,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::{LazyLock, Mutex, OnceLock};

type Completion = Box<dyn FnOnce(Result<Response, String>) + Send>;

#[derive(Debug)]
pub(crate) struct Response {
    pub(crate) bytes: Vec<u8>,
    pub(crate) status: isize,
    pub(crate) final_url: String,
    pub(crate) headers: BTreeMap<String, String>,
}

struct Transfer {
    done: Completion,
    bytes: Vec<u8>,
    limit: usize,
    oversized: bool,
    with_metadata: bool,
    is_json_post: bool,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct TaskKey {
    session: usize,
    identifier: usize,
}

static TRANSFERS: LazyLock<Mutex<HashMap<TaskKey, Transfer>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn key(session: Obj, task: Obj) -> TaskKey {
    TaskKey {
        session: session as usize,
        identifier: unsafe { send!(task, "taskIdentifier" => usize) },
    }
}

extern "C" fn receive(_: Obj, _: Sel, session: Obj, task: Obj, data: Obj) {
    let key = key(session, task);
    let length = unsafe { send!(data, "length" => usize) };
    let bytes = unsafe { send!(data, "bytes" => *const u8) };
    let mut transfers = TRANSFERS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(transfer) = transfers.get_mut(&key) else {
        return;
    };
    if transfer.oversized {
        return;
    }
    if length > transfer.limit.saturating_sub(transfer.bytes.len()) {
        transfer.oversized = true;
        drop(transfers);
        unsafe {
            send!(task, "cancel" => ());
        }
    } else if length > 0 && !bytes.is_null() {
        transfer
            .bytes
            .extend_from_slice(unsafe { std::slice::from_raw_parts(bytes, length) });
    }
}

fn failure(error: Obj) -> String {
    unsafe {
        let domain = rust_string(send!(error, "domain" => Obj));
        let code = send!(error, "code" => isize);
        let description = rust_string(send!(error, "localizedDescription" => Obj));
        format!("The publisher request failed ({domain} {code}). {description}")
    }
}

extern "C" fn finish(_: Obj, _: Sel, session: Obj, task: Obj, error: Obj) {
    let key = key(session, task);
    let transfer = TRANSFERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key);
    let Some(transfer) = transfer else {
        return;
    };
    let result = if transfer.oversized {
        Err(format!(
            "The response exceeds the {} byte limit.",
            transfer.limit
        ))
    } else if !error.is_null() {
        Err(failure(error))
    } else {
        let response = unsafe { send!(task, "response" => Obj) };
        let status = unsafe {
            if send!(response, "isKindOfClass:" => bool, class(c"NSHTTPURLResponse") => Obj) {
                send!(response, "statusCode" => isize)
            } else {
                0
            }
        };
        if transfer.is_json_post {
            if !(200..300).contains(&status) {
                let snippet: String = String::from_utf8_lossy(&transfer.bytes)
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .take(240)
                    .collect();
                let detail = snippet.trim();
                Err(if detail.is_empty() {
                    format!("The provider returned HTTP status {status}.")
                } else {
                    format!("The provider returned HTTP {status}: {detail}")
                })
            } else if transfer.bytes.is_empty() {
                Err("The provider returned an empty response.".into())
            } else {
                let (final_url, headers) = if transfer.with_metadata {
                    details(response)
                } else {
                    (String::new(), BTreeMap::new())
                };
                Ok(Response {
                    bytes: transfer.bytes,
                    status,
                    final_url,
                    headers,
                })
            }
        } else if status != 200 {
            Err(format!("The publisher returned HTTP status {status}."))
        } else if transfer.bytes.is_empty() {
            Err("The publisher returned an empty response.".into())
        } else {
            let (final_url, headers) = if transfer.with_metadata {
                details(response)
            } else {
                (String::new(), BTreeMap::new())
            };
            Ok(Response {
                bytes: transfer.bytes,
                status,
                final_url,
                headers,
            })
        }
    };
    (transfer.done)(result);
}

fn details(response: Obj) -> (String, BTreeMap<String, String>) {
    unsafe {
        let url = send!(response, "URL" => Obj);
        let url = rust_string(send!(url, "absoluteString" => Obj));
        let fields = send!(response, "allHeaderFields" => Obj);
        let keys = send!(fields, "allKeys" => Obj);
        let count = send!(keys, "count" => usize);
        let headers = (0..count)
            .map(|index| {
                let key = send!(keys, "objectAtIndex:" => Obj, index => usize);
                let value = send!(fields, "objectForKey:" => Obj, key => Obj);
                (
                    rust_string(send!(key, "description" => Obj)),
                    rust_string(send!(value, "description" => Obj)),
                )
            })
            .collect();
        (url, headers)
    }
}

pub(crate) fn valid_ai_url(url: &str) -> bool {
    if url.is_empty()
        || url.len() > 2048
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split('/').next().unwrap_or("");
        return !authority.is_empty()
            && !authority.contains('@')
            && !authority.contains('?')
            && !authority.contains('#');
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') || authority.contains('?') || authority.contains('#') {
        return false;
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix("[::1]") {
        match bracketed {
            "" => ("[::1]", None),
            _ if bracketed.starts_with(':') => ("[::1]", Some(&bracketed[1..])),
            _ => return false,
        }
    } else if let Some((h, p)) = authority.split_once(':') {
        (h, Some(p))
    } else {
        (authority, None)
    };
    let is_loopback_host =
        host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") || host == "[::1]";
    is_loopback_host && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|n| n > 0))
}

pub(crate) fn capture(url: &str, limit: usize) -> Result<Response, String> {
    let _pool = super::ffi::Pool::new();
    let session = Session::new(1, 12.0, 35.0);
    let (send, receive) = std::sync::mpsc::channel();
    if !session.fetch_response(url, None, 12.0, limit, true, move |response| {
        let _ = send.send(response);
    }) {
        return Err("Use a valid HTTPS data URL.".into());
    }
    receive
        .recv_timeout(std::time::Duration::from_secs(38))
        .map_err(|error| format!("Wait for the publisher response: {error}"))?
}

pub(crate) fn post_json(
    url: &str,
    body: &[u8],
    headers: &[(&str, &str)],
    timeout: f64,
    limit: usize,
) -> Result<Response, String> {
    if !valid_ai_url(url) {
        return Err(
            "Use an https:// URL or a local loopback URL (127.0.0.1, localhost, [::1]).".into(),
        );
    }
    let _pool = super::ffi::Pool::new();
    let session = Session::new(1, timeout.min(30.0), timeout);
    let (send, receive) = std::sync::mpsc::channel();
    if !session.post_json_response(url, body, headers, timeout, limit, move |response| {
        let _ = send.send(response);
    }) {
        return Err("Could not prepare the HTTPS JSON request.".into());
    }
    receive
        .recv_timeout(std::time::Duration::from_secs_f64(timeout + 5.0))
        .map_err(|error| format!("Wait for the AI provider response: {error}"))?
}

pub(super) struct Session(Obj);

impl Session {
    pub(super) fn new(connections: usize, request_timeout: f64, resource_timeout: f64) -> Self {
        static DELEGATE_CLASS: OnceLock<usize> = OnceLock::new();
        let delegate_class = *DELEGATE_CLASS.get_or_init(|| {
            register(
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
            ) as usize
        }) as Obj;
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
        self.fetch_response(url, accept, timeout, limit, false, move |response| {
            done(response.map(|response| response.bytes));
        })
    }

    fn fetch_response(
        &self,
        url: &str,
        accept: Option<&str>,
        timeout: f64,
        limit: usize,
        with_metadata: bool,
        done: impl FnOnce(Result<Response, String>) + Send + 'static,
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
            if with_metadata {
                send!(request, "setValue:forHTTPHeaderField:" => (), string("identity") => Obj, string("Accept-Encoding") => Obj);
            }
            let task = send!(self.0, "dataTaskWithRequest:" => Obj, request => Obj);
            if task.is_null() {
                return false;
            }
            let key = key(self.0, task);
            TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).insert(
                key,
                Transfer {
                    done: Box::new(done),
                    bytes: Vec::new(),
                    limit,
                    oversized: false,
                    with_metadata,
                    is_json_post: false,
                },
            );
            send!(task, "resume" => ());
        }
        true
    }

    fn post_json_response(
        &self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
        timeout: f64,
        limit: usize,
        done: impl FnOnce(Result<Response, String>) + Send + 'static,
    ) -> bool {
        if !valid_ai_url(url) {
            return false;
        }
        unsafe {
            let url = send!(class(c"NSURL"), "URLWithString:" => Obj, string(url) => Obj);
            if url.is_null() {
                return false;
            }
            let request = send!(
                class(c"NSMutableURLRequest"),
                "requestWithURL:cachePolicy:timeoutInterval:" => Obj,
                url => Obj,
                1_usize => usize,
                timeout => f64
            );
            send!(request, "setHTTPMethod:" => (), string("POST") => Obj);
            send!(request, "setValue:forHTTPHeaderField:" => (), string("application/json") => Obj, string("Content-Type") => Obj);
            send!(request, "setValue:forHTTPHeaderField:" => (), string("application/json") => Obj, string("Accept") => Obj);
            for (name, value) in headers {
                send!(request, "setValue:forHTTPHeaderField:" => (), string(value) => Obj, string(name) => Obj);
            }
            let data = send!(
                class(c"NSData"),
                "dataWithBytes:length:" => Obj,
                body.as_ptr() as *const std::ffi::c_void => *const std::ffi::c_void,
                body.len() => usize
            );
            send!(request, "setHTTPBody:" => (), data => Obj);
            let task = send!(self.0, "dataTaskWithRequest:" => Obj, request => Obj);
            if task.is_null() {
                return false;
            }
            let key = key(self.0, task);
            TRANSFERS.lock().unwrap_or_else(|e| e.into_inner()).insert(
                key,
                Transfer {
                    done: Box::new(done),
                    bytes: Vec::new(),
                    limit,
                    oversized: false,
                    with_metadata: false,
                    is_json_post: true,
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
    fn cancelled_tasks_report_foundation_errors_without_network() {
        let _pool = Pool::new();
        let left = Session::new(1, 1.0, 1.0);
        let right = Session::new(1, 1.0, 1.0);
        let (sender, receiver) = mpsc::channel();
        let request = unsafe {
            let url = send!(class(c"NSURL"), "URLWithString:" => Obj, string("https://example.invalid") => Obj);
            send!(class(c"NSURLRequest"), "requestWithURL:" => Obj, url => Obj)
        };
        for (index, session) in [&left, &right].into_iter().enumerate() {
            unsafe {
                // Fresh tasks start suspended. Cancelling them exercises Foundation's
                // completion callbacks without opening a network connection.
                let task = send!(session.0, "dataTaskWithRequest:" => Obj, request => Obj);
                let sender = sender.clone();
                TRANSFERS.lock().unwrap().insert(
                    key(session.0, task),
                    Transfer {
                        done: Box::new(move |result| {
                            let _ = sender.send((index, result));
                        }),
                        bytes: Vec::new(),
                        limit: 1024,
                        oversized: false,
                        with_metadata: false,
                        is_json_post: false,
                    },
                );
                send!(task, "cancel" => ());
            }
        }
        let mut completed = [false, false];
        for _ in 0..2 {
            let (index, result) = receiver.recv_timeout(Duration::from_secs(4)).unwrap();
            let error = result.unwrap_err();
            assert!(error.contains("NSURLErrorDomain -999"), "{error}");
            completed[index] = true;
        }
        assert_eq!(completed, [true, true]);
    }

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

    #[test]
    fn valid_ai_url_accepts_https_and_loopback_only() {
        for ok in [
            "https://api.openai.com/v1/chat/completions",
            "https://api.anthropic.com/v1/messages",
            "http://127.0.0.1:11434/v1/chat/completions",
            "http://localhost:1234/v1/chat/completions",
            "http://[::1]:8080/v1/chat/completions",
        ] {
            assert!(valid_ai_url(ok), "expected valid AI url: {ok}");
        }
        for bad in [
            "http://api.openai.com/v1/chat/completions",
            "http://192.168.1.5:11434/v1/chat/completions",
            "http://127.0.0.1:0/v1/chat/completions",
            "https://user:pass@api.openai.com/v1/chat/completions",
            "https://api.openai.com/v1/chat completions",
        ] {
            assert!(!valid_ai_url(bad), "expected rejected AI url: {bad}");
        }
    }
}
