//! Cross-platform HTTPS chunked and paginated capture up to 256 MiB,
//! with full page-digest manifests and strict secret scrubbing.

use super::{Result, digest};
use native_tls::TlsConnector;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::Path,
    time::Duration,
};

pub(super) const DEFAULT_MAX_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_ALLOWED_BYTES: usize = 256 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;
const DEFAULT_MAX_PAGES: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Pagination {
    None,
    OgcFeatures,
    ErddapOffset,
    LinkNext,
}

impl Pagination {
    pub(super) fn parse(value: &str) -> Result<Self> {
        match value {
            "none" => Ok(Self::None),
            "ogc-features" => Ok(Self::OgcFeatures),
            "erddap-offset" => Ok(Self::ErddapOffset),
            "link-next" => Ok(Self::LinkNext),
            _ => Err(
                "Choose none, ogc-features, erddap-offset, or link-next for --pagination.".into(),
            ),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::OgcFeatures => "ogc-features",
            Self::ErddapOffset => "erddap-offset",
            Self::LinkNext => "link-next",
        }
    }
}

pub(super) struct FetchConfig {
    pub(super) url: String,
    pub(super) max_bytes: usize,
    pub(super) pagination: Pagination,
    pub(super) max_pages: usize,
    pub(super) page_size: usize,
    pub(super) auth_env: Option<String>,
    pub(super) auth_header: Option<String>,
    pub(super) allow_loopback_http: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct ParsedUrl {
    scheme: String,
    host: String,
    port: u16,
    path_and_query: String,
    is_loopback: bool,
}

impl ParsedUrl {
    fn origin(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.host, self.port)
    }
}

fn parse_url(raw: &str, allow_loopback_http: bool) -> Result<ParsedUrl> {
    if raw.len() > 8192 || raw.chars().any(char::is_control) {
        return Err("Enter a valid URL of at most 8192 bytes.".into());
    }
    let (scheme, rest) = if let Some(r) = raw.strip_prefix("https://") {
        ("https".to_owned(), r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        ("http".to_owned(), r)
    } else {
        return Err(
            "Only https:// URLs are permitted (or loopback http:// in local tests).".into(),
        );
    };
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty() || authority.contains('@') {
        return Err("URLs cannot embed credentials in authority.".into());
    }
    let (host, port) = if authority.starts_with('[') {
        let close = authority.find(']').ok_or("Invalid IPv6 host in URL.")?;
        let h = &authority[1..close];
        let after = &authority[close + 1..];
        let p = if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>()?
        } else if after.is_empty() {
            if scheme == "https" { 443 } else { 80 }
        } else {
            return Err("Invalid port syntax in URL.".into());
        };
        (h.to_owned(), p)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        (h.to_owned(), p_str.parse::<u16>()?)
    } else {
        (
            authority.to_owned(),
            if scheme == "https" { 443 } else { 80 },
        )
    };
    if host.is_empty() {
        return Err("Missing host in URL.".into());
    }
    let is_loopback = matches!(host.as_str(), "127.0.0.1" | "::1" | "localhost");
    if scheme == "http" && !(allow_loopback_http && is_loopback) {
        return Err("Refusing non-HTTPS URL. HTTPS is required for remote capture.".into());
    }
    Ok(ParsedUrl {
        scheme,
        host,
        port,
        path_and_query: path_and_query.to_owned(),
        is_loopback,
    })
}

fn resolve_relative_url(base: &ParsedUrl, location: &str) -> Result<String> {
    if location.starts_with("https://") || location.starts_with("http://") {
        return Ok(location.to_owned());
    }
    if location.starts_with('/') {
        return Ok(format!(
            "{}://{}:{}{}",
            base.scheme, base.host, base.port, location
        ));
    }
    let base_path = base.path_and_query.split('?').next().unwrap_or("/");
    let dir = match base_path.rfind('/') {
        Some(idx) => &base_path[..=idx],
        None => "/",
    };
    Ok(format!(
        "{}://{}:{}{}{}",
        base.scheme, base.host, base.port, dir, location
    ))
}

fn validate_env_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.len() > 128
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("Provide a valid environment variable name for --auth-env.".into());
    }
    Ok(())
}

fn validate_header_name(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 128 || name.bytes().any(|b| b <= 32 || b >= 127 || b == b':')
    {
        return Err("Provide a valid HTTP header name for --auth-header.".into());
    }
    Ok(())
}

fn scrub_headers(
    headers: &BTreeMap<String, String>,
    custom_auth_header: Option<&str>,
    secret: Option<&str>,
) -> BTreeMap<String, String> {
    let custom_lower = custom_auth_header.map(|h| h.to_ascii_lowercase());
    headers
        .iter()
        .map(|(k, v)| {
            let kl = k.to_ascii_lowercase();
            let sensitive = matches!(
                kl.as_str(),
                "authorization" | "proxy-authorization" | "x-api-key" | "cookie" | "set-cookie"
            ) || custom_lower.as_deref() == Some(kl.as_str())
                || secret.is_some_and(|s| !s.is_empty() && v.contains(s));
            if sensitive {
                (k.clone(), "[REDACTED]".to_owned())
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

struct HttpPage {
    request_url: String,
    response_url: String,
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

fn read_until_double_crlf<R: Read>(stream: &mut R, buf: &mut Vec<u8>) -> Result<usize> {
    let mut tmp = [0u8; 4096];
    loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            return Ok(pos);
        }
        if buf.len() > 65536 {
            return Err("HTTP response headers exceed 64 KiB.".into());
        }
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            return Err("Connection closed before HTTP headers completed.".into());
        }
        buf.extend_from_slice(&tmp[..n]);
    }
}

fn read_exact_or_chunked<R: Read>(
    stream: &mut R,
    initial: &[u8],
    headers: &BTreeMap<String, String>,
    max_bytes: usize,
) -> Result<Vec<u8>> {
    let is_chunked = headers
        .get("transfer-encoding")
        .is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    if is_chunked {
        return read_chunked_body(stream, initial, max_bytes);
    }
    let content_length = headers
        .get("content-length")
        .map(|v| v.trim().parse::<usize>())
        .transpose()?;
    if let Some(len) = content_length {
        if len > max_bytes {
            return Err(format!(
                "Response Content-Length ({len} bytes) exceeds limit ({max_bytes} bytes)."
            )
            .into());
        }
        let mut body = Vec::with_capacity(len);
        let take = initial.len().min(len);
        body.extend_from_slice(&initial[..take]);
        while body.len() < len {
            let mut tmp = [0u8; 16384];
            let need = (len - body.len()).min(tmp.len());
            let n = stream.read(&mut tmp[..need])?;
            if n == 0 {
                return Err("Truncated HTTP response body before Content-Length.".into());
            }
            body.extend_from_slice(&tmp[..n]);
        }
        return Ok(body);
    }
    let mut body = Vec::new();
    if initial.len() > max_bytes {
        return Err(format!("Response exceeds {max_bytes} byte limit.").into());
    }
    body.extend_from_slice(initial);
    let mut tmp = [0u8; 16384];
    loop {
        let n = stream.read(&mut tmp)?;
        if n == 0 {
            break;
        }
        if body.len() + n > max_bytes {
            return Err(format!("Response exceeds {max_bytes} byte limit.").into());
        }
        body.extend_from_slice(&tmp[..n]);
    }
    Ok(body)
}

fn ensure_chunk_bytes<R: Read>(
    stream: &mut R,
    buf: &mut Vec<u8>,
    tmp: &mut [u8],
    min_len: usize,
) -> Result<bool> {
    while buf.len() < min_len {
        let n = stream.read(tmp)?;
        if n == 0 {
            return Ok(false);
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    Ok(true)
}

fn read_chunked_body<R: Read>(stream: &mut R, initial: &[u8], max_bytes: usize) -> Result<Vec<u8>> {
    let mut buf = initial.to_vec();
    let mut out = Vec::new();
    let mut tmp = [0u8; 16384];

    loop {
        loop {
            if let Some(pos) = buf.windows(2).position(|w| w == b"\r\n") {
                let line = std::str::from_utf8(&buf[..pos])?.trim();
                let hex_part = line.split(';').next().unwrap_or("").trim();
                let chunk_size = usize::from_str_radix(hex_part, 16)
                    .map_err(|_| format!("Invalid HTTP chunk size: {hex_part}"))?;
                buf.drain(..pos + 2);
                if chunk_size == 0 {
                    return Ok(out);
                }
                if out.len().saturating_add(chunk_size) > max_bytes {
                    return Err(format!("Chunked response exceeds {max_bytes} byte limit.").into());
                }
                if !ensure_chunk_bytes(stream, &mut buf, &mut tmp, chunk_size + 2)? {
                    return Err("Truncated HTTP chunked body.".into());
                }
                out.extend_from_slice(&buf[..chunk_size]);
                if &buf[chunk_size..chunk_size + 2] != b"\r\n" {
                    return Err("Malformed HTTP chunk terminator.".into());
                }
                buf.drain(..chunk_size + 2);
                break;
            }
            let n = stream.read(&mut tmp)?;
            if n == 0 {
                return Err("Truncated HTTP chunk header.".into());
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.len() > 16384 && !buf.windows(2).any(|w| w == b"\r\n") {
                return Err("Oversized HTTP chunk size line.".into());
            }
        }
    }
}

fn send_and_read_once(
    parsed: &ParsedUrl,
    auth_header: Option<(&str, &str)>,
    max_bytes: usize,
) -> Result<(u16, BTreeMap<String, String>, Vec<u8>)> {
    let addr = if parsed.host.contains(':') {
        format!("[{}]:{}", parsed.host, parsed.port)
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };
    let stream = TcpStream::connect(&addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.set_write_timeout(Some(Duration::from_secs(15)))?;

    let mut req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: palikoi-ingest/0.1\r\nAccept-Encoding: identity\r\nConnection: close\r\n",
        parsed.path_and_query, parsed.host
    );
    if let Some((hname, hval)) = auth_header {
        req.push_str(&format!("{hname}: {hval}\r\n"));
    }
    req.push_str("\r\n");

    let mut raw = Vec::new();
    let (status, headers, body) = if parsed.scheme == "https" {
        let connector = TlsConnector::new()?;
        let mut tls = connector.connect(&parsed.host, stream)?;
        tls.write_all(req.as_bytes())?;
        tls.flush()?;
        let hdr_end = read_until_double_crlf(&mut tls, &mut raw)?;
        let (status, headers) = parse_headers(&raw[..hdr_end])?;
        let rest = &raw[hdr_end + 4..];
        let body = read_exact_or_chunked(&mut tls, rest, &headers, max_bytes)?;
        (status, headers, body)
    } else {
        let mut tcp = stream;
        tcp.write_all(req.as_bytes())?;
        tcp.flush()?;
        let hdr_end = read_until_double_crlf(&mut tcp, &mut raw)?;
        let (status, headers) = parse_headers(&raw[..hdr_end])?;
        let rest = &raw[hdr_end + 4..];
        let body = read_exact_or_chunked(&mut tcp, rest, &headers, max_bytes)?;
        (status, headers, body)
    };
    Ok((status, headers, body))
}

fn parse_headers(raw: &[u8]) -> Result<(u16, BTreeMap<String, String>)> {
    let text = std::str::from_utf8(raw)?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next().ok_or("Missing HTTP status line.")?;
    let mut parts = status_line.split_whitespace();
    let _proto = parts.next().ok_or("Malformed HTTP status line.")?;
    let status: u16 = parts.next().ok_or("Missing HTTP status code.")?.parse()?;
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            headers
                .entry(key)
                .and_modify(|existing: &mut String| {
                    existing.push_str(", ");
                    existing.push_str(&val);
                })
                .or_insert(val);
        }
    }
    Ok((status, headers))
}

fn fetch_with_redirects(
    url: &str,
    auth_header: Option<(&str, &str)>,
    max_bytes: usize,
    allow_loopback_http: bool,
) -> Result<HttpPage> {
    let initial_parsed = parse_url(url, allow_loopback_http)?;
    let initial_origin = initial_parsed.origin();
    let mut current_url = url.to_owned();
    let mut current_parsed = initial_parsed;

    for _ in 0..=MAX_REDIRECTS {
        let same_origin = current_parsed.origin() == initial_origin;
        let auth = if same_origin { auth_header } else { None };
        let (status, headers, body) = send_and_read_once(&current_parsed, auth, max_bytes)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let loc = headers
                .get("location")
                .ok_or("HTTP redirect response missing Location header.")?;
            let next_url = resolve_relative_url(&current_parsed, loc)?;
            let next_parsed = parse_url(&next_url, allow_loopback_http)?;
            if current_parsed.scheme == "https" && next_parsed.scheme != "https" {
                return Err("Refusing HTTPS-to-HTTP redirect downgrade.".into());
            }
            current_url = next_url;
            current_parsed = next_parsed;
            continue;
        }
        if status != 200 {
            return Err(format!("Publisher returned HTTP status {status}.").into());
        }
        return Ok(HttpPage {
            request_url: url.to_owned(),
            response_url: current_url,
            status,
            headers,
            body,
        });
    }
    Err("Exceeded maximum HTTP redirect limit (5).".into())
}

fn parse_link_next(header_val: &str) -> Option<String> {
    for part in header_val.split(',') {
        let mut segments = part.split(';');
        let url_part = segments.next()?.trim();
        let is_next = segments.any(|s| {
            let s = s.trim().to_ascii_lowercase();
            s == "rel=\"next\"" || s == "rel=next"
        });
        if is_next && url_part.starts_with('<') && url_part.ends_with('>') {
            return Some(url_part[1..url_part.len() - 1].to_owned());
        }
    }
    None
}

fn ogc_next_url(page: &HttpPage) -> Option<String> {
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&page.body)
        && let Some(Value::Array(links)) = map.get("links")
    {
        for link in links {
            if link.get("rel").and_then(Value::as_str) == Some("next")
                && let Some(href) = link.get("href").and_then(Value::as_str)
            {
                return Some(href.to_owned());
            }
        }
    }
    page.headers.get("link").and_then(|h| parse_link_next(h))
}

fn erddap_next_url(
    base_url: &str,
    page_index: usize,
    page_size: usize,
    body: &[u8],
) -> Option<String> {
    // Stop when ERDDAP JSON table has fewer rows than page_size or is empty.
    if let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) {
        if let Some(table) = map.get("table")
            && let Some(Value::Array(rows)) = table.get("rows")
            && (rows.is_empty() || rows.len() < page_size)
        {
            return None;
        }
    } else if body.is_empty() {
        return None;
    }
    let next_offset = page_index * page_size;
    let (base, query) = match base_url.split_once('?') {
        Some((b, q)) => (b, q),
        None => (base_url, ""),
    };
    let mut params: Vec<String> = query
        .split('&')
        .filter(|p| !p.is_empty() && !p.starts_with("offset=") && !p.starts_with("limit="))
        .map(str::to_owned)
        .collect();
    params.push(format!("offset={next_offset}"));
    params.push(format!("limit={page_size}"));
    Some(format!("{base}?{}", params.join("&")))
}

pub(super) fn capture(cfg: &FetchConfig, destination: &Path) -> Result<Value> {
    if cfg.max_bytes == 0 || cfg.max_bytes > MAX_ALLOWED_BYTES {
        return Err("Choose --max-bytes between 1 and 268435456 (256 MiB).".into());
    }
    if cfg.max_pages == 0 || cfg.max_pages > 1000 {
        return Err("Choose --max-pages between 1 and 1000.".into());
    }
    if destination.exists() {
        return Err(format!("Destination {} already exists.", destination.display()).into());
    }

    let custom_header = cfg.auth_header.as_deref();
    if let Some(h) = custom_header {
        validate_header_name(h)?;
    }

    let secret = if let Some(env_var) = &cfg.auth_env {
        validate_env_name(env_var)?;
        Some(std::env::var(env_var).map_err(|_| {
            format!("Set {env_var} in the environment before authenticated capture.")
        })?)
    } else {
        None
    };

    let auth_header_pair = secret.as_deref().map(|token| {
        if let Some(name) = custom_header {
            (name.to_owned(), token.to_owned())
        } else {
            ("Authorization".to_owned(), format!("Bearer {token}"))
        }
    });
    let auth_ref = auth_header_pair
        .as_ref()
        .map(|(k, v)| (k.as_str(), v.as_str()));

    let mut pages = Vec::new();
    let mut total_bytes = 0usize;
    let mut next_url = Some(cfg.url.clone());
    let mut visited_urls = std::collections::BTreeSet::new();

    while let Some(url) = next_url.take() {
        if pages.len() >= cfg.max_pages || !visited_urls.insert(url.clone()) {
            break;
        }
        let remaining = cfg.max_bytes.saturating_sub(total_bytes);
        if remaining == 0 {
            return Err(
                format!("Capture exceeded total size cap ({} bytes).", cfg.max_bytes).into(),
            );
        }
        let page = fetch_with_redirects(&url, auth_ref, remaining, cfg.allow_loopback_http)?;
        if page.body.is_empty() && pages.is_empty() {
            return Err("Publisher returned an empty response.".into());
        }
        total_bytes = total_bytes
            .checked_add(page.body.len())
            .filter(|&sum| sum <= cfg.max_bytes)
            .ok_or_else(|| format!("Capture exceeded total size cap ({} bytes).", cfg.max_bytes))?;

        next_url = match cfg.pagination {
            Pagination::None => None,
            Pagination::OgcFeatures => ogc_next_url(&page),
            Pagination::LinkNext => page.headers.get("link").and_then(|h| parse_link_next(h)),
            Pagination::ErddapOffset => {
                if pages.len() + 1 >= cfg.max_pages {
                    None
                } else {
                    erddap_next_url(&cfg.url, pages.len() + 1, cfg.page_size, &page.body)
                }
            }
        };
        pages.push(page);
    }

    fs::create_dir(destination)?;
    let write_result = (|| -> Result<Value> {
        let manifest = if pages.len() == 1 && cfg.pagination == Pagination::None {
            let p = &pages[0];
            fs::write(destination.join("source.bin"), &p.body)?;
            let headers = scrub_headers(&p.headers, custom_header, secret.as_deref());
            json!({
                "format": "palikoi-ingest-response/1",
                "algorithm": "palikoi-ingest-http-get/v1",
                "request_url": scrub_url_if_needed(&p.request_url, secret.as_deref()),
                "response_url": scrub_url_if_needed(&p.response_url, secret.as_deref()),
                "status": p.status,
                "headers": headers,
                "body_file": "source.bin",
                "body_bytes": p.body.len(),
                "body_sha256": digest(&p.body),
                "auth_env": cfg.auth_env,
                "auth_header_scrubbed": true,
            })
        } else {
            let mut hasher = Sha256::new();
            let mut page_entries = Vec::with_capacity(pages.len());
            for (idx, p) in pages.iter().enumerate() {
                let filename = format!("page-{:04}.bin", idx + 1);
                fs::write(destination.join(&filename), &p.body)?;
                hasher.update(&p.body);
                let headers = scrub_headers(&p.headers, custom_header, secret.as_deref());
                page_entries.push(json!({
                    "index": idx + 1,
                    "request_url": scrub_url_if_needed(&p.request_url, secret.as_deref()),
                    "response_url": scrub_url_if_needed(&p.response_url, secret.as_deref()),
                    "status": p.status,
                    "headers": headers,
                    "body_file": filename,
                    "body_bytes": p.body.len(),
                    "body_sha256": digest(&p.body),
                }));
            }
            let combined_sha256 = {
                use std::fmt::Write as _;
                let mut out = String::with_capacity(64);
                for b in hasher.finalize() {
                    let _ = write!(out, "{b:02x}");
                }
                out
            };
            json!({
                "format": "palikoi-ingest-response/2",
                "algorithm": "palikoi-ingest-paginated-http/v1",
                "pagination": cfg.pagination.as_str(),
                "max_bytes": cfg.max_bytes,
                "page_count": page_entries.len(),
                "total_bytes": total_bytes,
                "combined_sha256": combined_sha256,
                "pages": page_entries,
                "auth_env": cfg.auth_env,
                "auth_header_scrubbed": true,
            })
        };
        let manifest_bytes = serde_json::to_vec(&manifest)?;
        if let Some(token) = secret.as_deref()
            && !token.is_empty()
            && manifest_bytes
                .windows(token.len())
                .any(|w| w == token.as_bytes())
        {
            return Err("Internal error: secret token appeared in manifest.".into());
        }
        fs::write(destination.join("manifest.json"), &manifest_bytes)?;
        Ok(manifest)
    })();

    if write_result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    write_result
}

fn scrub_url_if_needed(url: &str, secret: Option<&str>) -> String {
    match secret {
        Some(s) if !s.is_empty() && url.contains(s) => url.replace(s, "[REDACTED]"),
        _ => url.to_owned(),
    }
}

pub(super) fn parse_cli_args(args: &[String]) -> Result<(FetchConfig, String)> {
    if args.len() < 2 {
        return Err("Usage: palikoi-ingest fetch URL OUTPUT_PACK [--max-bytes N] [--pagination none|ogc-features|erddap-offset|link-next] [--max-pages N] [--page-size N] [--auth-env VAR] [--auth-header NAME] [--allow-loopback-http]".into());
    }
    let url = args[0].clone();
    let destination = args[1].clone();
    let mut cfg = FetchConfig {
        url,
        max_bytes: DEFAULT_MAX_BYTES,
        pagination: Pagination::None,
        max_pages: DEFAULT_MAX_PAGES,
        page_size: 100,
        auth_env: None,
        auth_header: None,
        allow_loopback_http: false,
    };
    let mut i = 2usize;
    while i < args.len() {
        match args[i].as_str() {
            "--max-bytes" => {
                i += 1;
                cfg.max_bytes = args
                    .get(i)
                    .ok_or("Missing value for --max-bytes.")?
                    .parse()?;
            }
            "--pagination" => {
                i += 1;
                cfg.pagination =
                    Pagination::parse(args.get(i).ok_or("Missing value for --pagination.")?)?;
            }
            "--max-pages" => {
                i += 1;
                cfg.max_pages = args
                    .get(i)
                    .ok_or("Missing value for --max-pages.")?
                    .parse()?;
            }
            "--page-size" => {
                i += 1;
                cfg.page_size = args
                    .get(i)
                    .ok_or("Missing value for --page-size.")?
                    .parse()?;
            }
            "--auth-env" => {
                i += 1;
                cfg.auth_env = Some(args.get(i).ok_or("Missing value for --auth-env.")?.clone());
            }
            "--auth-header" => {
                i += 1;
                cfg.auth_header = Some(
                    args.get(i)
                        .ok_or("Missing value for --auth-header.")?
                        .clone(),
                );
            }
            "--allow-loopback-http" => {
                cfg.allow_loopback_http = true;
            }
            other => return Err(format!("Unknown fetch option {other}.").into()),
        }
        i += 1;
    }
    Ok((cfg, destination))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn spawn_server(
        responses: Vec<(&'static str, String)>,
    ) -> (
        u16,
        std::sync::mpsc::Receiver<String>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            for (hdrs, body) in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut req_text = String::new();
                loop {
                    let mut line = String::new();
                    let n = reader.read_line(&mut line).unwrap();
                    if n == 0 || line == "\r\n" {
                        break;
                    }
                    req_text.push_str(&line);
                }
                let _ = tx.send(req_text);
                let resp = format!("HTTP/1.1 200 OK\r\n{hdrs}\r\n{body}");
                stream.write_all(resp.as_bytes()).unwrap();
                stream.flush().unwrap();
            }
        });
        (port, rx, handle)
    }

    #[test]
    fn captures_chunked_ogc_paginated_and_scrubs_auth_secrets() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let out_dir = std::env::temp_dir().join(format!("palikoi-fetch-test-{nanos}"));

        // Two-page OGC API Features server with Transfer-Encoding: chunked and echoed auth header in X-Debug
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let p1_json = format!(
            r#"{{"type":"FeatureCollection","features":[{{"id":1}}],"links":[{{"rel":"next","href":"http://127.0.0.1:{port}/items?page=2"}}]}}"#
        );
        let p2_json = r#"{"type":"FeatureCollection","features":[{"id":2}],"links":[]}"#.to_owned();
        let chunked_p1 = format!("{:x}\r\n{}\r\n0\r\n\r\n", p1_json.len(), p1_json);
        let chunked_p2 = format!("{:x}\r\n{}\r\n0\r\n\r\n", p2_json.len(), p2_json);

        let handle = thread::spawn(move || {
            for body in [chunked_p1, chunked_p2] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut saw_auth = false;
                loop {
                    let mut line = String::new();
                    let n = reader.read_line(&mut line).unwrap();
                    if n == 0 || line == "\r\n" {
                        break;
                    }
                    if line.contains("Authorization: Bearer top-secret-token-xyz") {
                        saw_auth = true;
                    }
                }
                assert!(saw_auth, "expected Authorization header");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nSet-Cookie: session=top-secret-token-xyz\r\n\r\n{body}"
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });

        unsafe {
            std::env::set_var("PALIKOI_TEST_TOKEN", "top-secret-token-xyz");
        }
        let cfg = FetchConfig {
            url: format!("http://127.0.0.1:{port}/items"),
            max_bytes: 1_048_576,
            pagination: Pagination::OgcFeatures,
            max_pages: 5,
            page_size: 10,
            auth_env: Some("PALIKOI_TEST_TOKEN".into()),
            auth_header: None,
            allow_loopback_http: true,
        };
        let manifest = capture(&cfg, &out_dir).unwrap();
        unsafe {
            std::env::remove_var("PALIKOI_TEST_TOKEN");
        }
        handle.join().unwrap();

        assert_eq!(manifest["format"], "palikoi-ingest-response/2");
        assert_eq!(manifest["page_count"], 2);
        let manifest_text = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
        assert!(!manifest_text.contains("top-secret-token-xyz"));
        assert!(manifest_text.contains("[REDACTED]"));
        assert_eq!(
            fs::read_to_string(out_dir.join("page-0001.bin")).unwrap(),
            p1_json
        );
        assert_eq!(
            fs::read_to_string(out_dir.join("page-0002.bin")).unwrap(),
            p2_json
        );
        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn enforces_max_bytes_cap_and_erddap_pagination() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let out_dir = std::env::temp_dir().join(format!("palikoi-erddap-test-{nanos}"));
        let e1 = r#"{"table":{"columnNames":["id"],"rows":[[1],[2]]}}"#.to_owned();
        let e2 = r#"{"table":{"columnNames":["id"],"rows":[[3]]}}"#.to_owned();
        let (port, _rx, handle) = spawn_server(vec![
            ("Content-Type: application/json\r\n", e1.clone()),
            ("Content-Type: application/json\r\n", e2.clone()),
        ]);
        let cfg = FetchConfig {
            url: format!("http://127.0.0.1:{port}/table.json"),
            max_bytes: 1024,
            pagination: Pagination::ErddapOffset,
            max_pages: 5,
            page_size: 2,
            auth_env: None,
            auth_header: None,
            allow_loopback_http: true,
        };
        let m = capture(&cfg, &out_dir).unwrap();
        handle.join().unwrap();
        assert_eq!(m["page_count"], 2);
        let _ = fs::remove_dir_all(&out_dir);

        // Oversized response must fail
        let (port2, _rx2, handle2) =
            spawn_server(vec![("Content-Length: 500\r\n", "x".repeat(500))]);
        let bad_dir = std::env::temp_dir().join(format!("palikoi-cap-test-{nanos}"));
        let cfg_small = FetchConfig {
            url: format!("http://127.0.0.1:{port2}/big"),
            max_bytes: 100,
            pagination: Pagination::None,
            max_pages: 1,
            page_size: 10,
            auth_env: None,
            auth_header: None,
            allow_loopback_http: true,
        };
        assert!(capture(&cfg_small, &bad_dir).is_err());
        assert!(!bad_dir.exists());
        handle2.join().unwrap();
    }
}
