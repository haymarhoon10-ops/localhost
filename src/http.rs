use crate::config::Method;
use std::collections::HashMap;

/// HTTP Status Codes and reason phrases
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusCode(pub u16);

impl StatusCode {
    pub const OK: StatusCode = StatusCode(200);
    pub const CREATED: StatusCode = StatusCode(201);
    pub const NO_CONTENT: StatusCode = StatusCode(204);
    pub const MOVED_PERMANENTLY: StatusCode = StatusCode(301);
    pub const FOUND: StatusCode = StatusCode(302);
    pub const BAD_REQUEST: StatusCode = StatusCode(400);
    pub const FORBIDDEN: StatusCode = StatusCode(403);
    pub const NOT_FOUND: StatusCode = StatusCode(404);
    pub const METHOD_NOT_ALLOWED: StatusCode = StatusCode(405);
    pub const REQUEST_TIMEOUT: StatusCode = StatusCode(408);
    pub const PAYLOAD_TOO_LARGE: StatusCode = StatusCode(413);
    pub const INTERNAL_SERVER_ERROR: StatusCode = StatusCode(500);
    pub const BAD_GATEWAY: StatusCode = StatusCode(502);
    pub const GATEWAY_TIMEOUT: StatusCode = StatusCode(504);

    pub fn as_u16(&self) -> u16 {
        self.0
    }

    pub fn reason_phrase(&self) -> &'static str {
        match self.0 {
            200 => "OK",
            201 => "Created",
            204 => "No Content",
            301 => "Moved Permanently",
            302 => "Found",
            307 => "Temporary Redirect",
            308 => "Permanent Redirect",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            408 => "Request Timeout",
            413 => "Payload Too Large",
            500 => "Internal Server Error",
            502 => "Bad Gateway",
            504 => "Gateway Timeout",
            _ => "Unknown",
        }
    }
}

/// Parsed HTTP Request representation
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: Method,
    pub uri: String,
    pub path: String,
    pub query: Option<String>,
    pub version: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn new(method: Method, uri: &str, version: &str) -> Self {
        let (path, query) = parse_uri(uri);
        Self {
            method,
            uri: uri.to_string(),
            path,
            query,
            version: version.to_string(),
            headers: HashMap::new(),
            body: Vec::new(),
        }
    }

    pub fn get_header(&self, key: &str) -> Option<&str> {
        self.headers.get(&key.to_ascii_lowercase()).map(|s| s.as_str())
    }

    pub fn content_length(&self) -> Option<usize> {
        self.get_header("content-length")
            .and_then(|v| v.trim().parse::<usize>().ok())
    }

    pub fn is_chunked(&self) -> bool {
        self.get_header("transfer-encoding")
            .map(|v| v.to_ascii_lowercase().contains("chunked"))
            .unwrap_or(false)
    }

    pub fn is_keep_alive(&self) -> bool {
        if let Some(conn) = self.get_header("connection") {
            if conn.eq_ignore_ascii_case("close") {
                return false;
            }
            if conn.eq_ignore_ascii_case("keep-alive") {
                return true;
            }
        }
        // HTTP/1.1 defaults to keep-alive; HTTP/1.0 defaults to close
        self.version == "HTTP/1.1"
    }
}

/// Separate path from query string and decode basic percent encoding
pub fn parse_uri(raw_uri: &str) -> (String, Option<String>) {
    if let Some(pos) = raw_uri.find('?') {
        let path = &raw_uri[..pos];
        let query = &raw_uri[pos + 1..];
        (percent_decode(path), Some(query.to_string()))
    } else {
        (percent_decode(raw_uri), None)
    }
}

/// Simple percent-decoding for URI paths
pub fn percent_decode(input: &str) -> String {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte_val) = u8::from_str_radix(&input[i + 1..i + 3], 16) {
                out.push(byte_val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Incremental HTTP Request Parser
#[derive(Debug, Clone)]
pub enum ParserState {
    Headers,
    BodyContentLength(usize),
    BodyChunked,
    Done,
    Error(StatusCode, String),
}

#[derive(Debug, Clone)]
pub struct RequestParser {
    pub buffer: Vec<u8>,
    pub request: Option<HttpRequest>,
    pub state: ParserState,
    pub max_body_size: usize,
}

impl RequestParser {
    pub fn new(max_body_size: usize) -> Self {
        Self {
            buffer: Vec::new(),
            request: None,
            state: ParserState::Headers,
            max_body_size,
        }
    }

    /// Feed incoming bytes from socket into buffer
    pub fn feed(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// Attempt to parse the request headers from buffer
    pub fn try_parse_headers(&mut self) -> Result<bool, (StatusCode, String)> {
        if !matches!(self.state, ParserState::Headers) {
            return Ok(true);
        }

        // Search for "\r\n\r\n" or "\n\n"
        let header_end = if let Some(pos) = find_subsequence(&self.buffer, b"\r\n\r\n") {
            (pos, 4)
        } else if let Some(pos) = find_subsequence(&self.buffer, b"\n\n") {
            (pos, 2)
        } else {
            // Check if buffer exceeded max header size (e.g. 64KB)
            if self.buffer.len() > 65536 {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Request headers too large".to_string(),
                ));
            }
            return Ok(false);
        };

        let headers_raw = match std::str::from_utf8(&self.buffer[..header_end.0]) {
            Ok(s) => s,
            Err(_) => {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Invalid UTF-8 in request headers".to_string(),
                ))
            }
        };

        let mut lines = headers_raw.lines();
        let request_line = lines
            .next()
            .ok_or((StatusCode::BAD_REQUEST, "Empty request line".to_string()))?;

        let mut parts = request_line.split_whitespace();
        let method_str = parts
            .next()
            .ok_or((StatusCode::BAD_REQUEST, "Missing method".to_string()))?;
        let uri = parts
            .next()
            .ok_or((StatusCode::BAD_REQUEST, "Missing URI".to_string()))?;
        let version = parts
            .next()
            .ok_or((StatusCode::BAD_REQUEST, "Missing HTTP version".to_string()))?;

        if parts.next().is_some() {
            return Err((
                StatusCode::BAD_REQUEST,
                "Extra tokens in request line".to_string(),
            ));
        }

        let method = Method::from_str(method_str)
            .ok_or((StatusCode::BAD_REQUEST, format!("Unknown method {}", method_str)))?;

        if version != "HTTP/1.1" && version != "HTTP/1.0" {
            return Err((
                StatusCode::BAD_REQUEST,
                format!("Unsupported HTTP version {}", version),
            ));
        }

        let mut req = HttpRequest::new(method, uri, version);

        for line in lines {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(colon_pos) = line.find(':') {
                let name = line[..colon_pos].trim().to_ascii_lowercase();
                let value = line[colon_pos + 1..].trim().to_string();
                req.headers.insert(name, value);
            } else {
                return Err((
                    StatusCode::BAD_REQUEST,
                    format!("Malformed header line: {}", line),
                ));
            }
        }

        // Consume header bytes from buffer
        let body_start = header_end.0 + header_end.1;
        self.buffer.drain(..body_start);

        // Determine body parsing mode
        if req.is_chunked() {
            self.state = ParserState::BodyChunked;
        } else if let Some(len) = req.content_length() {
            if len > self.max_body_size {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    format!("Body length {} exceeds maximum {}", len, self.max_body_size),
                ));
            }
            self.state = ParserState::BodyContentLength(len);
        } else {
            self.state = ParserState::Done;
        }

        self.request = Some(req);
        Ok(true)
    }

    /// Attempt to parse chunked transfer-encoding body
    pub fn try_parse_chunked(&mut self) -> Result<bool, (StatusCode, String)> {
        let req = match &mut self.request {
            Some(r) => r,
            None => return Err((StatusCode::INTERNAL_SERVER_ERROR, "No request".to_string())),
        };

        loop {
            // Find CRLF of chunk header
            let crlf_pos = match find_subsequence(&self.buffer, b"\r\n") {
                Some(pos) => pos,
                None => return Ok(false), // Need more data for chunk header
            };

            let size_line = match std::str::from_utf8(&self.buffer[..crlf_pos]) {
                Ok(s) => s.trim(),
                Err(_) => {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        "Invalid chunk size string".to_string(),
                    ))
                }
            };

            // Remove any chunk extensions (e.g. "1a;ext=val")
            let size_str = size_line.split(';').next().unwrap_or("").trim();
            let chunk_size = match usize::from_str_radix(size_str, 16) {
                Ok(s) => s,
                Err(_) => {
                    return Err((
                        StatusCode::BAD_REQUEST,
                        format!("Invalid hex chunk size: {}", size_str),
                    ))
                }
            };

            if chunk_size == 0 {
                // Last chunk! Check for terminating empty line
                let remaining = &self.buffer[crlf_pos + 2..];
                if let Some(trailer_crlf) = find_subsequence(remaining, b"\r\n") {
                    let total_consumed = crlf_pos + 2 + trailer_crlf + 2;
                    self.buffer.drain(..total_consumed);
                    self.state = ParserState::Done;
                    return Ok(true);
                } else if remaining.is_empty() || remaining == b"\r" {
                    return Ok(false);
                } else {
                    // Check if trailers finish with \r\n\r\n
                    if let Some(end_trailers) = find_subsequence(remaining, b"\r\n\r\n") {
                        let total_consumed = crlf_pos + 2 + end_trailers + 4;
                        self.buffer.drain(..total_consumed);
                        self.state = ParserState::Done;
                        return Ok(true);
                    }
                    return Ok(false);
                }
            }

            // Non-zero chunk: we need size_line + CRLF (crlf_pos + 2) + chunk_size + CRLF (2)
            let total_needed = crlf_pos + 2 + chunk_size + 2;
            if self.buffer.len() < total_needed {
                return Ok(false); // Wait for entire chunk to arrive
            }

            // Check if body exceeds max_body_size
            if req.body.len().saturating_add(chunk_size) > self.max_body_size {
                return Err((
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Chunked payload exceeds maximum body size".to_string(),
                ));
            }

            let data_start = crlf_pos + 2;
            let data_end = data_start + chunk_size;
            let chunk_data = &self.buffer[data_start..data_end];
            req.body.extend_from_slice(chunk_data);

            // Verify trailing CRLF after chunk data
            if &self.buffer[data_end..data_end + 2] != b"\r\n" {
                return Err((
                    StatusCode::BAD_REQUEST,
                    "Missing CRLF after chunk data".to_string(),
                ));
            }

            // Consume this chunk from buffer and continue loop
            self.buffer.drain(..total_needed);
        }
    }

    /// Attempt to parse body with known Content-Length
    pub fn try_parse_content_length(&mut self, expected_len: usize) -> Result<bool, (StatusCode, String)> {
        let req = match &mut self.request {
            Some(r) => r,
            None => return Err((StatusCode::INTERNAL_SERVER_ERROR, "No request".to_string())),
        };

        if self.buffer.len() >= expected_len {
            let body_bytes: Vec<u8> = self.buffer.drain(..expected_len).collect();
            req.body = body_bytes;
            self.state = ParserState::Done;
            Ok(true)
        } else {
            Ok(false) // Still need more bytes
        }
    }

    /// Run the parser state machine on current buffer
    pub fn parse(&mut self) -> Result<bool, (StatusCode, String)> {
        if matches!(self.state, ParserState::Headers) {
            if !self.try_parse_headers()? {
                return Ok(false);
            }
        }

        match self.state {
            ParserState::Headers => Ok(false),
            ParserState::BodyContentLength(len) => self.try_parse_content_length(len),
            ParserState::BodyChunked => self.try_parse_chunked(),
            ParserState::Done => Ok(true),
            ParserState::Error(code, ref msg) => Err((code, msg.clone())),
        }
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, ParserState::Done)
    }

    pub fn take_request(&mut self) -> Option<HttpRequest> {
        self.request.take()
    }

    pub fn reset(&mut self) {
        self.request = None;
        self.state = ParserState::Headers;
        if self.buffer.is_empty() && self.buffer.capacity() > 65536 {
            self.buffer.shrink_to_fit();
        }
    }
}

/// HTTP Response representation and builder
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: StatusCode,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn new(status: StatusCode) -> Self {
        Self {
            status,
            version: "HTTP/1.1".to_string(),
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn ok() -> Self {
        Self::new(StatusCode::OK)
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn content_type(self, mime: &str) -> Self {
        self.header("Content-Type", mime)
    }

    pub fn connection_close(self) -> Self {
        self.header("Connection", "close")
    }

    pub fn connection_keep_alive(self) -> Self {
        self.header("Connection", "keep-alive")
    }

    pub fn body(mut self, data: Vec<u8>) -> Self {
        self.body = data;
        self
    }

    pub fn html(mut self, content: &str) -> Self {
        self.body = content.as_bytes().to_vec();
        self.content_type("text/html; charset=utf-8")
    }

    pub fn text(mut self, content: &str) -> Self {
        self.body = content.as_bytes().to_vec();
        self.content_type("text/plain; charset=utf-8")
    }

    pub fn redirect(status: StatusCode, location: &str) -> Self {
        Self::new(status)
            .header("Location", location)
            .html(&format!(
                "<html><body>Redirecting to <a href=\"{}\">{}</a></body></html>",
                location, location
            ))
    }

    /// Generate an error response, using custom file if provided, otherwise default HTML
    pub fn error_page(status: StatusCode, custom_file_path: Option<&str>) -> Self {
        if let Some(path) = custom_file_path {
            if let Ok(content) = std::fs::read(path) {
                return Self::new(status)
                    .content_type("text/html; charset=utf-8")
                    .body(content);
            }
        }
        let html = default_error_html(status, None);
        Self::new(status).html(&html)
    }

    /// Generate an error response with custom message
    pub fn error_with_message(status: StatusCode, message: &str) -> Self {
        let html = default_error_html(status, Some(message));
        Self::new(status).html(&html)
    }

    /// Serialize entire response to HTTP/1.1 wire bytes
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        // Status line: HTTP/1.1 200 OK\r\n
        let status_line = format!(
            "{} {} {}\r\n",
            self.version,
            self.status.as_u16(),
            self.status.reason_phrase()
        );
        out.extend_from_slice(status_line.as_bytes());

        // Always provide Server header
        out.extend_from_slice(b"Server: localhost/1.0\r\n");

        // Check if Content-Length already set
        let has_content_length = self
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("content-length"));
        if !has_content_length {
            let cl_header = format!("Content-Length: {}\r\n", self.body.len());
            out.extend_from_slice(cl_header.as_bytes());
        }

        // Custom headers
        for (k, v) in &self.headers {
            let h = format!("{}: {}\r\n", k, v);
            out.extend_from_slice(h.as_bytes());
        }

        // Delimiter between headers and body
        out.extend_from_slice(b"\r\n");

        // Body
        out.extend_from_slice(&self.body);
        out
    }
}

/// Generates clean, styled default HTML error page
pub fn default_error_html(status: StatusCode, custom_message: Option<&str>) -> String {
    let code = status.as_u16();
    let phrase = status.reason_phrase();
    let desc = match custom_message {
        Some(msg) => msg,
        None => match code {
            400 => "The request could not be understood by the server due to malformed syntax.",
            403 => "You do not have permission to access the requested resource.",
            404 => "The requested URL was not found on this server.",
            405 => "The method specified in the request line is not allowed for the resource.",
            408 => "The server timed out waiting for the request from the client.",
            413 => "The requested payload size exceeds the server's configured limits.",
            500 => "The server encountered an unexpected condition that prevented it from fulfilling the request.",
            502 => "The server, while acting as a gateway, received an invalid response from an inbound server.",
            504 => "The server, while acting as a gateway, did not receive a timely response.",
            _ => "An error occurred while processing your request.",
        },
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>{code} {phrase}</title>
    <style>
        body {{
            font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif;
            background-color: #0d1117;
            color: #c9d1d9;
            display: flex;
            align-items: center;
            justify-content: center;
            height: 100vh;
            margin: 0;
        }}
        .card {{
            background-color: #161b22;
            border: 1px solid #30363d;
            border-radius: 8px;
            padding: 40px 48px;
            max-width: 520px;
            box-shadow: 0 8px 24px rgba(0,0,0,0.5);
            text-align: center;
        }}
        h1 {{
            font-size: 64px;
            margin: 0 0 16px 0;
            color: #f85149;
        }}
        h2 {{
            font-size: 24px;
            margin: 0 0 16px 0;
            color: #f0f6fc;
        }}
        p {{
            font-size: 15px;
            line-height: 1.6;
            color: #8b949e;
            margin: 0 0 24px 0;
        }}
        hr {{
            border: none;
            border-top: 1px solid #30363d;
            margin: 20px 0;
        }}
        .footer {{
            font-size: 12px;
            color: #484f58;
        }}
    </style>
</head>
<body>
    <div class="card">
        <h1>{code}</h1>
        <h2>{phrase}</h2>
        <p>{desc}</p>
        <hr>
        <div class="footer">Localhost HTTP/1.1 Server</div>
    </div>
</body>
</html>"#
    )
}

/// Find position of needle inside haystack
fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_simple_get() {
        let mut parser = RequestParser::new(1024 * 1024);
        let raw = b"GET /index.html?user=alice&lang=en HTTP/1.1\r\nHost: localhost\r\nUser-Agent: test\r\n\r\n";
        parser.feed(raw);
        assert!(parser.parse().unwrap());
        assert!(parser.is_done());

        let req = parser.take_request().unwrap();
        assert_eq!(req.method, Method::Get);
        assert_eq!(req.path, "/index.html");
        assert_eq!(req.query, Some("user=alice&lang=en".to_string()));
        assert_eq!(req.version, "HTTP/1.1");
        assert_eq!(req.get_header("host"), Some("localhost"));
        assert_eq!(req.get_header("user-agent"), Some("test"));
        assert!(req.body.is_empty());
    }

    #[test]
    fn test_parse_post_with_content_length() {
        let mut parser = RequestParser::new(1024);
        let raw_head = b"POST /api/submit HTTP/1.1\r\nHost: localhost\r\nContent-Length: 11\r\n\r\n";
        parser.feed(raw_head);
        assert!(!parser.parse().unwrap()); // Waiting for body

        let raw_body = b"hello world";
        parser.feed(raw_body);
        assert!(parser.parse().unwrap());
        assert!(parser.is_done());

        let req = parser.take_request().unwrap();
        assert_eq!(req.method, Method::Post);
        assert_eq!(req.body, b"hello world");
    }

    #[test]
    fn test_parse_chunked_body() {
        let mut parser = RequestParser::new(1024);
        let raw = b"POST /chunked HTTP/1.1\r\nHost: localhost\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nHello\r\n6\r\n World\r\n0\r\n\r\n";
        parser.feed(raw);
        assert!(parser.parse().unwrap());
        assert!(parser.is_done());

        let req = parser.take_request().unwrap();
        assert_eq!(req.body, b"Hello World");
    }

    #[test]
    fn test_parse_chunked_body_fragmented() {
        let mut parser = RequestParser::new(1024);
        parser.feed(b"POST /chunked HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n");
        assert!(!parser.parse().unwrap());

        parser.feed(b"4\r\nWiki");
        assert!(!parser.parse().unwrap());

        parser.feed(b"\r\n5\r\npedia");
        assert!(!parser.parse().unwrap());

        parser.feed(b"\r\n0\r\n\r\n");
        assert!(parser.parse().unwrap());
        assert!(parser.is_done());

        let req = parser.take_request().unwrap();
        assert_eq!(req.body, b"Wikipedia");
    }

    #[test]
    fn test_body_size_exceeded_error() {
        let mut parser = RequestParser::new(10); // max 10 bytes
        let raw = b"POST /upload HTTP/1.1\r\nHost: localhost\r\nContent-Length: 20\r\n\r\n";
        parser.feed(raw);
        let err = parser.parse().unwrap_err();
        assert_eq!(err.0, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[test]
    fn test_malformed_request_line_error() {
        let mut parser = RequestParser::new(1024);
        let raw = b"INVALID REQUEST\r\n\r\n";
        parser.feed(raw);
        let err = parser.parse().unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
    }

    #[test]
    fn test_response_serialization() {
        let resp = HttpResponse::ok()
            .content_type("text/plain")
            .text("Hello Localhost");

        let bytes = resp.to_bytes();
        let s = String::from_utf8(bytes).unwrap();
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(s.contains("Server: localhost/1.0\r\n"));
        assert!(s.contains("Content-Type: text/plain; charset=utf-8\r\n"));
        assert!(s.contains("Content-Length: 15\r\n"));
        assert!(s.ends_with("\r\n\r\nHello Localhost"));
    }

    #[test]
    fn test_redirect_response() {
        let resp = HttpResponse::redirect(StatusCode::MOVED_PERMANENTLY, "/new-url");
        assert_eq!(resp.status, StatusCode::MOVED_PERMANENTLY);
        let bytes = resp.to_bytes();
        let s = String::from_utf8(bytes).unwrap();
        assert!(s.starts_with("HTTP/1.1 301 Moved Permanently\r\n"));
        assert!(s.contains("Location: /new-url\r\n"));
    }

    #[test]
    fn test_error_pages_generation() {
        for code in [400, 403, 404, 405, 408, 413, 500, 502] {
            let status = StatusCode(code);
            let resp = HttpResponse::error_page(status, None);
            assert_eq!(resp.status, status);
            let html = String::from_utf8(resp.body).unwrap();
            assert!(html.contains(&format!("<h1>{}</h1>", code)));
            assert!(html.contains(status.reason_phrase()));
        }
    }
}
