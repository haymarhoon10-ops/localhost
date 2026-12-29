use crate::config::{Config, Method, RouteConfig, ServerConfig};
use crate::http::{HttpRequest, HttpResponse, StatusCode};
use std::path::{Path, PathBuf};

/// Match a ServerConfig given incoming port, optional Host header, and root Config
pub fn match_server<'a>(config: &'a Config, port: u16, host_header: Option<&str>) -> Option<&'a ServerConfig> {
    let candidate_servers: Vec<&'a ServerConfig> = config
        .servers
        .iter()
        .filter(|s| s.ports.contains(&port))
        .collect();

    if candidate_servers.is_empty() {
        return None;
    }

    if let Some(host_val) = host_header {
        // Strip port from host header if present: "example.com:8080" -> "example.com"
        let hostname = host_val.split(':').next().unwrap_or("").trim();
        for server in &candidate_servers {
            for name in &server.server_names {
                if name.eq_ignore_ascii_case(hostname) {
                    return Some(server);
                }
            }
        }
    }

    // Default to the first server configured for this port
    Some(candidate_servers[0])
}

/// Match the best RouteConfig for a given request path using longest-prefix matching
pub fn match_route<'a>(server: &'a ServerConfig, path: &str) -> Option<&'a RouteConfig> {
    let mut best_match: Option<&'a RouteConfig> = None;
    for route in &server.routes {
        if path == route.path || path.starts_with(&format!("{}/", route.path.trim_end_matches('/'))) {
            match best_match {
                None => best_match = Some(route),
                Some(current) => {
                    if route.path.len() > current.path.len() {
                        best_match = Some(route);
                    }
                }
            }
        }
    }
    // If no route matches, fall back to "/" route if available
    best_match.or_else(|| server.routes.iter().find(|r| r.path == "/"))
}

/// Resolve filesystem path safely, preventing directory traversal
pub fn resolve_fs_path(route: &RouteConfig, req_path: &str) -> Option<PathBuf> {
    let root = route.root.as_ref()?;
    let root_path = Path::new(root);

    // Strip route prefix from req_path
    let prefix = route.path.trim_end_matches('/');
    let relative = if req_path.starts_with(prefix) {
        &req_path[prefix.len()..]
    } else {
        req_path
    };

    let relative_clean = relative.trim_start_matches('/');
    // Check for malicious ".." traversal
    let mut safe_path = root_path.to_path_buf();
    for segment in Path::new(relative_clean).components() {
        match segment {
            std::path::Component::Normal(comp) => safe_path.push(comp),
            std::path::Component::ParentDir => return None, // Refuse path traversal
            _ => {}
        }
    }

    Some(safe_path)
}

/// Validate that the HTTP method is allowed on the matched route
pub fn check_method_allowed(route: &RouteConfig, method: &Method) -> Result<(), HttpResponse> {
    if route.methods.contains(method) {
        Ok(())
    } else {
        let allow_header = route
            .methods
            .iter()
            .map(|m| m.as_str())
            .collect::<Vec<&str>>()
            .join(", ");

        let resp = HttpResponse::error_page(StatusCode::METHOD_NOT_ALLOWED, None)
            .header("Allow", &allow_header);
        Err(resp)
    }
}

/// Handle HTTP redirection if configured for route
pub fn handle_redirect(route: &RouteConfig) -> Option<HttpResponse> {
    if let Some((status, target_url)) = &route.redirect {
        Some(HttpResponse::redirect(StatusCode(*status), target_url))
    } else {
        None
    }
}

/// Generate HTML directory listing for autoindex
pub fn generate_autoindex(dir: &Path, req_path: &str) -> Result<HttpResponse, HttpResponse> {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Err(HttpResponse::error_page(StatusCode::FORBIDDEN, None)),
    };

    let mut rows = String::new();
    let display_path = req_path.trim_end_matches('/');

    // Parent directory link if not root
    if !display_path.is_empty() && display_path != "/" {
        let parent = match display_path.rfind('/') {
            Some(0) => "/",
            Some(idx) => &display_path[..idx],
            None => "/",
        };
        rows.push_str(&format!(
            "<tr><td>📁 <a href=\"{}/\">../</a></td><td>-</td><td>-</td></tr>\n",
            parent.trim_end_matches('/')
        ));
    }

    let mut dir_items = Vec::new();
    for entry in entries.flatten() {
        if let Ok(meta) = entry.metadata() {
            let file_name = entry.file_name().to_string_lossy().to_string();
            // Skip hidden files
            if file_name.starts_with('.') {
                continue;
            }
            let is_dir = meta.is_dir();
            let size = if is_dir {
                "-".to_string()
            } else {
                format_file_size(meta.len())
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| {
                    let secs = d.as_secs();
                    // Simple timestamp display
                    format!("{}s ago", secs % 86400)
                })
                .unwrap_or_else(|| "-".to_string());

            dir_items.push((file_name, is_dir, size, modified));
        }
    }

    // Sort: directories first, then alphabetical
    dir_items.sort_by(|a, b| {
        if a.1 == b.1 {
            a.0.to_lowercase().cmp(&b.0.to_lowercase())
        } else if a.1 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });

    for (name, is_dir, size, modified) in dir_items {
        let slash = if is_dir { "/" } else { "" };
        let icon = if is_dir { "📁" } else { "📄" };
        let link_target = format!("{}/{}{}", display_path, name, slash);
        rows.push_str(&format!(
            "<tr><td>{} <a href=\"{}\">{}{}</a></td><td>{}</td><td>{}</td></tr>\n",
            icon, link_target, name, slash, size, modified
        ));
    }

    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <title>Index of {req_path}</title>
    <style>
        body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, monospace; background: #0d1117; color: #c9d1d9; padding: 2rem; margin: 0; }}
        h1 {{ border-bottom: 1px solid #30363d; padding-bottom: 0.5rem; color: #58a6ff; }}
        table {{ width: 100%; border-collapse: collapse; margin-top: 1rem; }}
        th, td {{ text-align: left; padding: 8px 16px; border-bottom: 1px solid #21262d; }}
        th {{ color: #8b949e; }}
        a {{ color: #58a6ff; text-decoration: none; }}
        a:hover {{ text-decoration: underline; }}
        .footer {{ margin-top: 2rem; color: #484f58; font-size: 0.85rem; }}
    </style>
</head>
<body>
    <h1>Index of {req_path}</h1>
    <table>
        <thead><tr><th>Name</th><th>Size</th><th>Modified</th></tr></thead>
        <tbody>{rows}</tbody>
    </table>
    <div class="footer">Localhost HTTP/1.1 Server</div>
</body>
</html>"#
    );

    Ok(HttpResponse::ok().html(&html))
}

fn format_file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Detect MIME type based on file extension
pub fn get_mime_type(path: &Path) -> &'static str {
    match path.extension().and_then(|ext| ext.to_str()).map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("html") | Some("htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "application/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("ico") => "image/x-icon",
        Some("txt") => "text/plain; charset=utf-8",
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("xml") => "application/xml",
        _ => "application/octet-stream",
    }
}

/// Serve a static file from disk
pub fn serve_file(path: &Path) -> Result<HttpResponse, HttpResponse> {
    if !path.exists() {
        return Err(HttpResponse::error_page(StatusCode::NOT_FOUND, None));
    }

    if !path.is_file() {
        return Err(HttpResponse::error_page(StatusCode::FORBIDDEN, None));
    }

    match std::fs::read(path) {
        Ok(data) => {
            let mime = get_mime_type(path);
            Ok(HttpResponse::ok().content_type(mime).body(data))
        }
        Err(err) => {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                Err(HttpResponse::error_page(StatusCode::FORBIDDEN, None))
            } else {
                Err(HttpResponse::error_page(StatusCode::NOT_FOUND, None))
            }
        }
    }
}

/// Handle file uploads (both multipart/form-data and raw binary upload)
pub fn handle_upload(route: &RouteConfig, req: &HttpRequest) -> Result<HttpResponse, HttpResponse> {
    let target_dir_str = route
        .upload_dir
        .as_deref()
        .or(route.root.as_deref())
        .ok_or_else(|| HttpResponse::error_page(StatusCode::FORBIDDEN, None))?;

    let target_dir = Path::new(target_dir_str);
    if let Err(_) = std::fs::create_dir_all(target_dir) {
        return Err(HttpResponse::error_page(StatusCode::INTERNAL_SERVER_ERROR, None));
    }

    let content_type = req.get_header("content-type").unwrap_or("");
    if content_type.contains("multipart/form-data") {
        if let Some(boundary) = extract_boundary(content_type) {
            return parse_and_save_multipart(target_dir, &req.body, &boundary);
        }
    }

    // Raw upload: extract filename from path or query or generate one
    let file_name = if let Some(q) = &req.query {
        let mut name = None;
        for param in q.split('&') {
            if let Some(pos) = param.find('=') {
                if &param[..pos] == "filename" || &param[..pos] == "file" {
                    name = Some(param[pos + 1..].to_string());
                    break;
                }
            }
        }
        name
    } else {
        None
    };

    let file_name = file_name.unwrap_or_else(|| {
        let p = req.path.trim_end_matches('/');
        if let Some(last_slash) = p.rfind('/') {
            let candidate = &p[last_slash + 1..];
            if !candidate.is_empty() && candidate != "upload" && candidate != "uploads" {
                return candidate.to_string();
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        format!("upload_{}.bin", now)
    });

    let safe_filename = Path::new(&file_name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "uploaded.bin".to_string());

    let dest_path = target_dir.join(&safe_filename);
    if let Err(_) = std::fs::write(&dest_path, &req.body) {
        return Err(HttpResponse::error_page(StatusCode::INTERNAL_SERVER_ERROR, None));
    }

    Ok(HttpResponse::new(StatusCode::CREATED)
        .content_type("text/plain; charset=utf-8")
        .body(format!("File uploaded successfully as {}\n", safe_filename).into_bytes()))
}

fn extract_boundary(content_type: &str) -> Option<String> {
    for part in content_type.split(';') {
        let part = part.trim();
        if part.starts_with("boundary=") {
            let b = part["boundary=".len()..].trim().trim_matches('"');
            return Some(b.to_string());
        }
    }
    None
}

fn parse_and_save_multipart(target_dir: &Path, body: &[u8], boundary: &str) -> Result<HttpResponse, HttpResponse> {
    let delimiter = format!("--{}", boundary);
    let delim_bytes = delimiter.as_bytes();

    let mut pos = 0;
    let mut uploaded_files = Vec::new();

    while let Some(start_idx) = find_subsequence(&body[pos..], delim_bytes) {
        let part_start = pos + start_idx + delim_bytes.len();
        if part_start + 2 >= body.len() {
            break;
        }

        // Skip CRLF
        let part_content_start = if &body[part_start..part_start + 2] == b"\r\n" {
            part_start + 2
        } else {
            part_start
        };

        // Find end of this part (next boundary)
        let next_boundary_rel = match find_subsequence(&body[part_content_start..], delim_bytes) {
            Some(idx) => idx,
            None => break,
        };

        let part_raw = &body[part_content_start..part_content_start + next_boundary_rel];

        // Split headers from body in this part
        if let Some(header_end) = find_subsequence(part_raw, b"\r\n\r\n") {
            let header_str = String::from_utf8_lossy(&part_raw[..header_end]);
            let mut filename = None;
            for line in header_str.lines() {
                if line.to_ascii_lowercase().starts_with("content-disposition:") {
                    for piece in line.split(';') {
                        let piece = piece.trim();
                        if piece.starts_with("filename=") {
                            let fn_val = piece["filename=".len()..].trim().trim_matches('"');
                            filename = Some(fn_val.to_string());
                            break;
                        }
                    }
                }
            }

            if let Some(fname) = filename {
                let safe_fname = Path::new(&fname)
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "upload.bin".to_string());

                let file_data_raw = &part_raw[header_end + 4..];
                // Trim trailing CRLF before boundary if present
                let file_data = if file_data_raw.ends_with(b"\r\n") {
                    &file_data_raw[..file_data_raw.len() - 2]
                } else {
                    file_data_raw
                };

                let dest = target_dir.join(&safe_fname);
                if let Ok(_) = std::fs::write(&dest, file_data) {
                    uploaded_files.push(safe_fname);
                }
            }
        }

        pos = part_content_start + next_boundary_rel;
    }

    if uploaded_files.is_empty() {
        return Err(HttpResponse::error_page(StatusCode::BAD_REQUEST, None));
    }

    let msg = format!("Successfully uploaded: {}\n", uploaded_files.join(", "));
    Ok(HttpResponse::new(StatusCode::CREATED)
        .content_type("text/plain; charset=utf-8")
        .body(msg.into_bytes()))
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Handle DELETE request to remove target file
pub fn handle_delete(route: &RouteConfig, req: &HttpRequest) -> Result<HttpResponse, HttpResponse> {
    let target_path = match resolve_fs_path(route, &req.path) {
        Some(p) => p,
        None => return Err(HttpResponse::error_page(StatusCode::FORBIDDEN, None)),
    };

    if !target_path.exists() {
        return Err(HttpResponse::error_page(StatusCode::NOT_FOUND, None));
    }

    if target_path.is_dir() {
        return Err(HttpResponse::error_page(StatusCode::FORBIDDEN, Some("Deleting directories is not allowed")));
    }

    match std::fs::remove_file(&target_path) {
        Ok(_) => Ok(HttpResponse::ok().text("File deleted successfully\n")),
        Err(err) => {
            if err.kind() == std::io::ErrorKind::PermissionDenied {
                Err(HttpResponse::error_page(StatusCode::FORBIDDEN, None))
            } else if err.kind() == std::io::ErrorKind::NotFound {
                Err(HttpResponse::error_page(StatusCode::NOT_FOUND, None))
            } else {
                Err(HttpResponse::error_page(StatusCode::INTERNAL_SERVER_ERROR, None))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_match_server_virtual_hosts() {
        let conf_str = r#"
        server {
            host 127.0.0.1;
            port 8080;
            server_name default.com;
        }
        server {
            host 127.0.0.1;
            port 8080;
            server_name secondary.com;
        }
        "#;
        let config = Config::from_str(conf_str).unwrap();

        // Match by server_name
        let s2 = match_server(&config, 8080, Some("secondary.com")).unwrap();
        assert_eq!(s2.server_names, vec!["secondary.com"]);

        // Match with port in host header
        let s2_port = match_server(&config, 8080, Some("secondary.com:8080")).unwrap();
        assert_eq!(s2_port.server_names, vec!["secondary.com"]);

        // Fallback to default when host does not match
        let s_def = match_server(&config, 8080, Some("unknown.com")).unwrap();
        assert_eq!(s_def.server_names, vec!["default.com"]);
    }

    #[test]
    fn test_longest_prefix_route_matching() {
        let mut server = ServerConfig::default();
        server.routes = vec![
            RouteConfig {
                path: "/images".to_string(),
                ..Default::default()
            },
            RouteConfig {
                path: "/images/png".to_string(),
                ..Default::default()
            },
            RouteConfig {
                path: "/".to_string(),
                ..Default::default()
            },
        ];
        server.routes.sort_by(|a, b| b.path.len().cmp(&a.path.len()));

        assert_eq!(match_route(&server, "/").unwrap().path, "/");
        assert_eq!(match_route(&server, "/index.html").unwrap().path, "/");
        assert_eq!(match_route(&server, "/images").unwrap().path, "/images");
        assert_eq!(match_route(&server, "/images/logo.svg").unwrap().path, "/images");
        assert_eq!(match_route(&server, "/images/png/cat.png").unwrap().path, "/images/png");
    }

    #[test]
    fn test_resolve_fs_path_and_traversal_prevention() {
        let route = RouteConfig {
            path: "/docs".to_string(),
            root: Some("/var/www/docs".to_string()),
            ..Default::default()
        };

        // Normal resolution
        let path = resolve_fs_path(&route, "/docs/manual.pdf").unwrap();
        assert!(path.ends_with(Path::new("manual.pdf")));

        // Block path traversal
        assert!(resolve_fs_path(&route, "/docs/../secret.txt").is_none());
        assert!(resolve_fs_path(&route, "/docs/../../etc/passwd").is_none());
    }

    #[test]
    fn test_check_method_allowed() {
        let route = RouteConfig {
            path: "/read-only".to_string(),
            methods: vec![Method::Get],
            ..Default::default()
        };

        assert!(check_method_allowed(&route, &Method::Get).is_ok());

        let err_post = check_method_allowed(&route, &Method::Post).unwrap_err();
        assert_eq!(err_post.status, StatusCode::METHOD_NOT_ALLOWED);
        let allow_header = err_post
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("allow"))
            .unwrap();
        assert_eq!(allow_header.1, "GET");

        let err_delete = check_method_allowed(&route, &Method::Delete).unwrap_err();
        assert_eq!(err_delete.status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[test]
    fn test_mime_types() {
        assert_eq!(get_mime_type(Path::new("index.html")), "text/html; charset=utf-8");
        assert_eq!(get_mime_type(Path::new("styles.css")), "text/css; charset=utf-8");
        assert_eq!(get_mime_type(Path::new("app.js")), "application/javascript; charset=utf-8");
        assert_eq!(get_mime_type(Path::new("data.json")), "application/json");
        assert_eq!(get_mime_type(Path::new("logo.png")), "image/png");
        assert_eq!(get_mime_type(Path::new("photo.jpg")), "image/jpeg");
    }
}
