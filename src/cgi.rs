use crate::http::HttpRequest;
use std::collections::HashMap;
use std::path::Path;

/// Prepare standard RFC 3875 CGI environment variables
pub fn prepare_cgi_env(
    req: &HttpRequest,
    script_path: &Path,
    server_port: u16,
    server_name: &str,
) -> HashMap<String, String> {
    let mut env = HashMap::new();

    env.insert("GATEWAY_INTERFACE".to_string(), "CGI/1.1".to_string());
    env.insert("SERVER_PROTOCOL".to_string(), "HTTP/1.1".to_string());
    env.insert("SERVER_SOFTWARE".to_string(), "Localhost/1.0".to_string());
    env.insert("REQUEST_METHOD".to_string(), req.method.as_str().to_string());

    let abs_script_path = match script_path.canonicalize() {
        Ok(p) => p.to_string_lossy().to_string(),
        Err(_) => script_path.to_string_lossy().to_string(),
    };

    env.insert("SCRIPT_FILENAME".to_string(), abs_script_path.clone());
    env.insert("SCRIPT_NAME".to_string(), req.path.clone());
    // Subject requirement: "The CGI will check PATH_INFO environment variable to define the full path"
    env.insert("PATH_INFO".to_string(), abs_script_path);

    env.insert(
        "QUERY_STRING".to_string(),
        req.query.clone().unwrap_or_default(),
    );
    env.insert(
        "CONTENT_LENGTH".to_string(),
        req.body.len().to_string(),
    );

    if let Some(ct) = req.get_header("content-type") {
        env.insert("CONTENT_TYPE".to_string(), ct.to_string());
    }

    env.insert("SERVER_PORT".to_string(), server_port.to_string());
    env.insert("SERVER_NAME".to_string(), server_name.to_string());
    env.insert("REMOTE_ADDR".to_string(), "127.0.0.1".to_string());

    if let Some(cookie) = req.get_header("cookie") {
        env.insert("HTTP_COOKIE".to_string(), cookie.to_string());
    }

    // Map all client request headers to HTTP_* variables
    for (k, v) in &req.headers {
        let normalized = k.replace('-', "_").to_ascii_uppercase();
        let env_key = format!("HTTP_{}", normalized);
        env.insert(env_key, v.clone());
    }

    env
}

use crate::http::{HttpResponse, StatusCode};
use std::io::{Read, Write};
use std::process::{Command, Stdio};

/// Execute CGI script and return HttpResponse
pub fn execute_cgi(
    req: &HttpRequest,
    script_path: &Path,
    interpreter: &str,
    server_port: u16,
    server_name: &str,
) -> Result<HttpResponse, HttpResponse> {
    if !script_path.exists() {
        return Err(HttpResponse::error_page(StatusCode::NOT_FOUND, None));
    }

    let script_dir = script_path
        .parent()
        .unwrap_or_else(|| Path::new("."));

    let env = prepare_cgi_env(req, script_path, server_port, server_name);

    let mut cmd = Command::new(interpreter);
    cmd.arg(script_path)
        .current_dir(script_dir)
        .envs(&env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Failed to spawn CGI process {}: {}", interpreter, e);
            return Err(HttpResponse::error_page(StatusCode::BAD_GATEWAY, None));
        }
    };

    // Feed request body to CGI stdin and close pipe (EOF)
    if let Some(mut stdin) = child.stdin.take() {
        if !req.body.is_empty() {
            let _ = stdin.write_all(&req.body);
        }
        let _ = stdin.flush();
        // Dropping stdin sends EOF to CGI
    }

    // Read stdout
    let mut stdout_bytes = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = stdout.read_to_end(&mut stdout_bytes);
    }

    // Wait for process exit
    let exit_status = match child.wait() {
        Ok(s) => s,
        Err(_) => return Err(HttpResponse::error_page(StatusCode::INTERNAL_SERVER_ERROR, None)),
    };

    if !exit_status.success() {
        eprintln!("CGI process exited with status: {}", exit_status);
        // If stdout contains partial response, we still attempt to parse it, otherwise return 500
        if stdout_bytes.is_empty() {
            return Err(HttpResponse::error_page(StatusCode::INTERNAL_SERVER_ERROR, None));
        }
    }

    parse_cgi_response(&stdout_bytes)
}

/// Parse CGI stdout containing CGI headers and body into an HttpResponse
pub fn parse_cgi_response(output: &[u8]) -> Result<HttpResponse, HttpResponse> {
    let (header_end, delim_len) = if let Some(pos) = find_subsequence(output, b"\r\n\r\n") {
        (pos, 4)
    } else if let Some(pos) = find_subsequence(output, b"\n\n") {
        (pos, 2)
    } else {
        // No headers emitted: treat whole output as text/html body with 200 OK
        return Ok(HttpResponse::ok().content_type("text/html; charset=utf-8").body(output.to_vec()));
    };

    let header_str = match std::str::from_utf8(&output[..header_end]) {
        Ok(s) => s,
        Err(_) => return Err(HttpResponse::error_page(StatusCode::BAD_GATEWAY, None)),
    };

    let body_bytes = output[header_end + delim_len..].to_vec();
    let mut status = StatusCode::OK;
    let mut headers = Vec::new();

    for line in header_str.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(colon) = line.find(':') {
            let key = line[..colon].trim();
            let val = line[colon + 1..].trim();

            if key.eq_ignore_ascii_case("status") {
                // e.g. "Status: 200 OK" or "Status: 404 Not Found"
                let code_str = val.split_whitespace().next().unwrap_or("200");
                if let Ok(c) = code_str.parse::<u16>() {
                    status = StatusCode(c);
                }
            } else {
                headers.push((key.to_string(), val.to_string()));
            }
        }
    }

    let mut resp = HttpResponse::new(status).body(body_bytes);
    for (k, v) in headers {
        resp = resp.header(&k, &v);
    }

    Ok(resp)
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Method;

    #[test]
    fn test_prepare_cgi_env() {
        let mut req = HttpRequest::new(Method::Post, "/cgi-bin/test.py?foo=bar&num=42", "HTTP/1.1");
        req.headers.insert("host".to_string(), "localhost:8080".to_string());
        req.headers.insert("content-type".to_string(), "application/json".to_string());
        req.headers.insert("cookie".to_string(), "user=alice; theme=dark".to_string());
        req.body = b"{\"hello\":\"world\"}".to_vec();

        let env = prepare_cgi_env(&req, Path::new("www/cgi-bin/test.py"), 8080, "localhost");

        assert_eq!(env.get("REQUEST_METHOD"), Some(&"POST".to_string()));
        assert_eq!(env.get("QUERY_STRING"), Some(&"foo=bar&num=42".to_string()));
        assert_eq!(env.get("CONTENT_LENGTH"), Some(&"17".to_string()));
        assert_eq!(env.get("CONTENT_TYPE"), Some(&"application/json".to_string()));
        assert_eq!(env.get("HTTP_COOKIE"), Some(&"user=alice; theme=dark".to_string()));
        assert_eq!(env.get("GATEWAY_INTERFACE"), Some(&"CGI/1.1".to_string()));
        assert_eq!(env.get("SERVER_PORT"), Some(&"8080".to_string()));
        assert!(env.contains_key("PATH_INFO"));
        assert!(env.contains_key("SCRIPT_FILENAME"));
    }

    #[test]
    fn test_parse_cgi_response_with_status() {
        let output = b"Status: 404 Not Found\r\nContent-Type: text/plain\r\n\r\nCustom 404 message";
        let resp = parse_cgi_response(output).unwrap();
        assert_eq!(resp.status, StatusCode::NOT_FOUND);
        assert_eq!(resp.body, b"Custom 404 message");
        let ct = resp.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")).unwrap();
        assert_eq!(ct.1, "text/plain");
    }

    #[test]
    fn test_parse_cgi_response_with_cookies() {
        let output = b"Set-Cookie: id=xyz; Path=/\r\nContent-Type: text/html\r\n\r\n<h1>Done</h1>";
        let resp = parse_cgi_response(output).unwrap();
        assert_eq!(resp.status, StatusCode::OK);
        assert_eq!(resp.body, b"<h1>Done</h1>");
        let cookie_h = resp.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("set-cookie")).unwrap();
        assert_eq!(cookie_h.1, "id=xyz; Path=/");
    }
}
