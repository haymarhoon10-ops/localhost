use std::collections::HashMap;

/// HTTP Methods supported by Localhost
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Delete,
    Put,
    Head,
    Options,
}

impl Method {
    pub fn from_str(s: &str) -> Option<Self> {
        match s.to_uppercase().as_str() {
            "GET" => Some(Method::Get),
            "POST" => Some(Method::Post),
            "DELETE" => Some(Method::Delete),
            "PUT" => Some(Method::Put),
            "HEAD" => Some(Method::Head),
            "OPTIONS" => Some(Method::Options),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Delete => "DELETE",
            Method::Put => "PUT",
            Method::Head => "HEAD",
            Method::Options => "OPTIONS",
        }
    }
}

/// Route configuration for a specific URL prefix
#[derive(Debug, Clone, PartialEq)]
pub struct RouteConfig {
    pub path: String,
    pub root: Option<String>,
    pub methods: Vec<Method>,
    pub index: Option<String>,
    pub autoindex: bool,
    pub redirect: Option<(u16, String)>,
    pub cgi: Option<(String, String)>, // (extension e.g. ".py", interpreter e.g. "/usr/bin/python3")
    pub upload_dir: Option<String>,
    pub client_max_body_size: Option<usize>,
}

impl Default for RouteConfig {
    fn default() -> Self {
        Self {
            path: "/".to_string(),
            root: None,
            methods: vec![Method::Get, Method::Post, Method::Delete],
            index: Some("index.html".to_string()),
            autoindex: false,
            redirect: None,
            cgi: None,
            upload_dir: None,
            client_max_body_size: None,
        }
    }
}

/// Server block configuration
#[derive(Debug, Clone, PartialEq)]
pub struct ServerConfig {
    pub host: String,
    pub ports: Vec<u16>,
    pub server_names: Vec<String>,
    pub error_pages: HashMap<u16, String>,
    pub client_max_body_size: usize,
    pub routes: Vec<RouteConfig>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            ports: vec![8080],
            server_names: Vec::new(),
            error_pages: HashMap::new(),
            client_max_body_size: 10 * 1024 * 1024, // 10 MB default
            routes: Vec::new(),
        }
    }
}

/// Root configuration containing all server blocks
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Config {
    pub servers: Vec<ServerConfig>,
}

impl Config {
    pub fn from_file<P: AsRef<std::path::Path>>(path: P) -> Result<Self, String> {
        let content = std::fs::read_to_string(path.as_ref())
            .map_err(|e| format!("Failed to read config file: {}", e))?;
        Self::from_str(&content)
    }

    pub fn from_str(content: &str) -> Result<Self, String> {
        let tokens = tokenize(content);
        let mut parser = ConfigParser::new(tokens);
        let config = parser.parse()?;
        config.validate()?;
        Ok(config)
    }

    /// Validate overall configuration integrity
    pub fn validate(&self) -> Result<(), String> {
        if self.servers.is_empty() {
            return Err("No server blocks defined".to_string());
        }

        // Check for conflicting host:port with overlapping server_names
        for (i, s1) in self.servers.iter().enumerate() {
            s1.validate()?;

            for s2 in self.servers.iter().skip(i + 1) {
                if s1.host == s2.host || s1.host == "0.0.0.0" || s2.host == "0.0.0.0" {
                    // Check for common ports
                    for p1 in &s1.ports {
                        if s2.ports.contains(p1) {
                            // If both have empty server_names, they conflict directly
                            if s1.server_names.is_empty() && s2.server_names.is_empty() {
                                return Err(format!(
                                    "Conflicting default servers on port {} without server_name disambiguation",
                                    p1
                                ));
                            }
                            // If they share any server_name, they conflict
                            for n1 in &s1.server_names {
                                if s2.server_names.contains(n1) {
                                    return Err(format!(
                                        "Conflicting server_name '{}' on port {}",
                                        n1, p1
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl ServerConfig {
    /// Validate individual server block configuration
    pub fn validate(&self) -> Result<(), String> {
        if self.ports.is_empty() {
            return Err("Server must have at least one port configured".to_string());
        }

        // Check duplicate ports within the same server
        let mut seen_ports = std::collections::HashSet::new();
        for &port in &self.ports {
            if port == 0 {
                return Err("Port 0 is invalid".to_string());
            }
            if !seen_ports.insert(port) {
                return Err(format!("Duplicate port {} configured in the same server block", port));
            }
        }

        // Limit body size: between 1 byte and 1 GB
        const MAX_ALLOWED_BODY_SIZE: usize = 1024 * 1024 * 1024; // 1 GB
        if self.client_max_body_size == 0 || self.client_max_body_size > MAX_ALLOWED_BODY_SIZE {
            return Err(format!(
                "client_max_body_size {} is out of bounds (1..1GB)",
                self.client_max_body_size
            ));
        }

        // Validate routes
        for route in &self.routes {
            route.validate()?;
        }

        Ok(())
    }
}

impl RouteConfig {
    /// Validate individual route configuration
    pub fn validate(&self) -> Result<(), String> {
        if !self.path.starts_with('/') {
            return Err(format!("Route path '{}' must start with '/'", self.path));
        }

        if let Some((status, url)) = &self.redirect {
            if !matches!(status, 301 | 302 | 303 | 307 | 308) {
                return Err(format!("Invalid HTTP redirect status code: {}", status));
            }
            if url.is_empty() {
                return Err("Redirect URL cannot be empty".to_string());
            }
        }

        if let Some(size) = self.client_max_body_size {
            const MAX_ALLOWED_BODY_SIZE: usize = 1024 * 1024 * 1024;
            if size == 0 || size > MAX_ALLOWED_BODY_SIZE {
                return Err(format!("Route client_max_body_size {} is out of bounds", size));
            }
        }

        Ok(())
    }
}

/// Tokenize configuration string, stripping comments and whitespace
fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();

    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
        } else if ch == '#' {
            // Skip until end of line
            chars.next();
            while let Some(&c) = chars.peek() {
                chars.next();
                if c == '\n' {
                    break;
                }
            }
        } else if ch == '{' || ch == '}' || ch == ';' {
            tokens.push(ch.to_string());
            chars.next();
        } else {
            let mut word = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() || c == '{' || c == '}' || c == ';' || c == '#' {
                    break;
                }
                word.push(c);
                chars.next();
            }
            if !word.is_empty() {
                tokens.push(word);
            }
        }
    }
    tokens
}

/// Parse body size with optional units (k, K, m, M, g, G)
pub fn parse_body_size(s: &str) -> Result<usize, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("Empty body size".to_string());
    }
    let last = s.chars().last().unwrap();
    if last.is_alphabetic() {
        let num_part = &s[..s.len() - 1];
        let val: usize = num_part
            .parse()
            .map_err(|_| format!("Invalid body size number: {}", num_part))?;
        match last.to_ascii_uppercase() {
            'K' => Ok(val.saturating_mul(1024)),
            'M' => Ok(val.saturating_mul(1024 * 1024)),
            'G' => Ok(val.saturating_mul(1024 * 1024 * 1024)),
            _ => Err(format!("Unknown size unit: {}", last)),
        }
    } else {
        s.parse::<usize>()
            .map_err(|_| format!("Invalid body size: {}", s))
    }
}

struct ConfigParser {
    tokens: Vec<String>,
    pos: usize,
}

impl ConfigParser {
    fn new(tokens: Vec<String>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.pos).map(|s| s.as_str())
    }

    fn next(&mut self) -> Option<String> {
        if self.pos < self.tokens.len() {
            let t = self.tokens[self.pos].clone();
            self.pos += 1;
            Some(t)
        } else {
            None
        }
    }

    fn expect(&mut self, expected: &str) -> Result<(), String> {
        match self.next() {
            Some(tok) if tok == expected => Ok(()),
            Some(tok) => Err(format!("Expected '{}', found '{}'", expected, tok)),
            None => Err(format!("Expected '{}', found EOF", expected)),
        }
    }

    fn parse(&mut self) -> Result<Config, String> {
        let mut servers = Vec::new();
        while self.peek().is_some() {
            let tok = self.next().unwrap();
            if tok == "server" {
                servers.push(self.parse_server()?);
            } else {
                return Err(format!("Unexpected top-level directive: '{}'", tok));
            }
        }
        if servers.is_empty() {
            return Err("Configuration file contains no server blocks".to_string());
        }
        Ok(Config { servers })
    }

    fn parse_server(&mut self) -> Result<ServerConfig, String> {
        self.expect("{")?;
        let mut server = ServerConfig::default();
        server.ports.clear(); // Will populate from config

        while let Some(tok) = self.peek() {
            if tok == "}" {
                self.next();
                break;
            }

            match tok {
                "host" | "server_address" => {
                    self.next();
                    let host = self.next().ok_or("Expected host address")?;
                    self.expect(";")?;
                    server.host = host;
                }
                "port" | "listen" => {
                    self.next();
                    while let Some(p) = self.peek() {
                        if p == ";" {
                            self.next();
                            break;
                        }
                        let port: u16 = p
                            .parse()
                            .map_err(|_| format!("Invalid port number: {}", p))?;
                        server.ports.push(port);
                        self.next();
                    }
                }
                "server_name" => {
                    self.next();
                    while let Some(name) = self.peek() {
                        if name == ";" {
                            self.next();
                            break;
                        }
                        server.server_names.push(name.to_string());
                        self.next();
                    }
                }
                "client_max_body_size" => {
                    self.next();
                    let size_str = self.next().ok_or("Expected client_max_body_size value")?;
                    self.expect(";")?;
                    server.client_max_body_size = parse_body_size(&size_str)?;
                }
                "error_page" => {
                    self.next();
                    let mut codes = Vec::new();
                    while let Some(val) = self.peek() {
                        if val == ";" {
                            self.next();
                            break;
                        }
                        if let Ok(code) = val.parse::<u16>() {
                            codes.push(code);
                            self.next();
                        } else {
                            // Last token is the path
                            let path = self.next().unwrap();
                            self.expect(";")?;
                            for c in codes {
                                server.error_pages.insert(c, path.clone());
                            }
                            break;
                        }
                    }
                }
                "location" => {
                    self.next();
                    let route = self.parse_location()?;
                    server.routes.push(route);
                }
                other => {
                    return Err(format!("Unknown server directive: '{}'", other));
                }
            }
        }

        if server.ports.is_empty() {
            server.ports.push(8080);
        }

        // Sort routes by path length descending (longest prefix matching)
        server.routes.sort_by(|a, b| b.path.len().cmp(&a.path.len()));

        Ok(server)
    }

    fn parse_location(&mut self) -> Result<RouteConfig, String> {
        let path = self.next().ok_or("Expected location path")?;
        self.expect("{")?;
        let mut route = RouteConfig {
            path,
            ..Default::default()
        };
        let mut methods_set = false;

        while let Some(tok) = self.peek() {
            if tok == "}" {
                self.next();
                break;
            }

            match tok {
                "root" => {
                    self.next();
                    let root = self.next().ok_or("Expected root path")?;
                    self.expect(";")?;
                    route.root = Some(root);
                }
                "methods" | "allow_methods" | "accepted_methods" => {
                    self.next();
                    if !methods_set {
                        route.methods.clear();
                        methods_set = true;
                    }
                    while let Some(m) = self.peek() {
                        if m == ";" {
                            self.next();
                            break;
                        }
                        if let Some(method) = Method::from_str(m) {
                            if !route.methods.contains(&method) {
                                route.methods.push(method);
                            }
                        } else {
                            return Err(format!("Invalid HTTP method: '{}'", m));
                        }
                        self.next();
                    }
                }
                "index" | "default_file" => {
                    self.next();
                    let index = self.next().ok_or("Expected default index file")?;
                    self.expect(";")?;
                    route.index = Some(index);
                }
                "autoindex" | "directory_listing" => {
                    self.next();
                    let val = self.next().ok_or("Expected autoindex on/off")?;
                    self.expect(";")?;
                    match val.to_lowercase().as_str() {
                        "on" | "true" | "1" => route.autoindex = true,
                        "off" | "false" | "0" => route.autoindex = false,
                        _ => return Err(format!("Invalid autoindex value: '{}'", val)),
                    }
                }
                "return" | "redirect" => {
                    self.next();
                    let status_tok = self.next().ok_or("Expected redirect status code")?;
                    let (status, url) = if let Ok(code) = status_tok.parse::<u16>() {
                        let url = self.next().ok_or("Expected redirect target URL")?;
                        (code, url)
                    } else {
                        // Default to 302 if status code not specified
                        (302, status_tok)
                    };
                    self.expect(";")?;
                    route.redirect = Some((status, url));
                }
                "cgi" => {
                    self.next();
                    let ext = self.next().ok_or("Expected CGI file extension")?;
                    let bin = self.next().ok_or("Expected CGI interpreter path")?;
                    self.expect(";")?;
                    route.cgi = Some((ext, bin));
                }
                "upload_dir" | "upload_path" => {
                    self.next();
                    let dir = self.next().ok_or("Expected upload directory")?;
                    self.expect(";")?;
                    route.upload_dir = Some(dir);
                }
                "client_max_body_size" => {
                    self.next();
                    let size_str = self.next().ok_or("Expected client_max_body_size value")?;
                    self.expect(";")?;
                    route.client_max_body_size = Some(parse_body_size(&size_str)?);
                }
                other => {
                    return Err(format!("Unknown location directive: '{}'", other));
                }
            }
        }

        Ok(route)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_body_size() {
        assert_eq!(parse_body_size("1024").unwrap(), 1024);
        assert_eq!(parse_body_size("10k").unwrap(), 10 * 1024);
        assert_eq!(parse_body_size("5M").unwrap(), 5 * 1024 * 1024);
        assert_eq!(parse_body_size("1G").unwrap(), 1024 * 1024 * 1024);
        assert!(parse_body_size("invalid").is_err());
        assert!(parse_body_size("10X").is_err());
    }

    #[test]
    fn test_parse_basic_server() {
        let conf = r#"
        # Sample configuration
        server {
            host 127.0.0.1;
            port 8080 8081;
            server_name example.com www.example.com;
            client_max_body_size 5M;
            error_page 404 /errors/404.html;
            error_page 500 502 /errors/50x.html;

            location / {
                root /var/www/html;
                methods GET POST;
                index index.html;
                autoindex on;
            }

            location /redirect {
                return 301 /new-location;
            }

            location /upload {
                root /var/www/uploads;
                methods POST DELETE;
                upload_dir /var/www/uploads;
            }

            location /cgi-bin {
                root /var/www/cgi-bin;
                cgi .py /usr/bin/python3;
                methods GET POST;
            }
        }
        "#;

        let config = Config::from_str(conf).unwrap();
        assert_eq!(config.servers.len(), 1);

        let s = &config.servers[0];
        assert_eq!(s.host, "127.0.0.1");
        assert_eq!(s.ports, vec![8080, 8081]);
        assert_eq!(s.server_names, vec!["example.com", "www.example.com"]);
        assert_eq!(s.client_max_body_size, 5 * 1024 * 1024);
        assert_eq!(s.error_pages.get(&404).unwrap(), "/errors/404.html");
        assert_eq!(s.error_pages.get(&500).unwrap(), "/errors/50x.html");
        assert_eq!(s.error_pages.get(&502).unwrap(), "/errors/50x.html");
        assert_eq!(s.routes.len(), 4);

        // Longest prefix route order
        assert_eq!(s.routes[0].path, "/redirect");
        assert_eq!(s.routes[0].redirect, Some((301, "/new-location".to_string())));

        let root_route = s.routes.iter().find(|r| r.path == "/").unwrap();
        assert_eq!(root_route.root, Some("/var/www/html".to_string()));
        assert_eq!(root_route.methods, vec![Method::Get, Method::Post]);
        assert_eq!(root_route.index, Some("index.html".to_string()));
        assert!(root_route.autoindex);

        let cgi_route = s.routes.iter().find(|r| r.path == "/cgi-bin").unwrap();
        assert_eq!(
            cgi_route.cgi,
            Some((".py".to_string(), "/usr/bin/python3".to_string()))
        );
    }

    #[test]
    fn test_parse_multiple_servers() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080;
            server_name site1.com;
        }

        server {
            host 0.0.0.0;
            port 9090;
            server_name site2.com;
        }
        "#;

        let config = Config::from_str(conf).unwrap();
        assert_eq!(config.servers.len(), 2);
        assert_eq!(config.servers[0].ports, vec![8080]);
        assert_eq!(config.servers[1].ports, vec![9090]);
    }

    #[test]
    fn test_duplicate_port_in_same_server_fails() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080 8080;
        }
        "#;
        assert!(Config::from_str(conf).is_err());
    }

    #[test]
    fn test_conflicting_default_servers_fails() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080;
        }
        server {
            host 127.0.0.1;
            port 8080;
        }
        "#;
        assert!(Config::from_str(conf).is_err());
    }

    #[test]
    fn test_same_port_different_server_names_succeeds() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080;
            server_name site1.com;
        }
        server {
            host 127.0.0.1;
            port 8080;
            server_name site2.com;
        }
        "#;
        assert!(Config::from_str(conf).is_ok());
    }

    #[test]
    fn test_invalid_route_path_fails() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080;
            location bad_path {
                root /tmp;
            }
        }
        "#;
        assert!(Config::from_str(conf).is_err());
    }

    #[test]
    fn test_zero_body_size_fails() {
        let conf = r#"
        server {
            host 127.0.0.1;
            port 8080;
            client_max_body_size 0;
        }
        "#;
        assert!(Config::from_str(conf).is_err());
    }
}
