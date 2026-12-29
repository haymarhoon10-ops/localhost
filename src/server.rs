use crate::cgi::execute_cgi;
use crate::config::{Config, Method, ServerConfig};
use crate::http::{HttpRequest, HttpResponse, RequestParser, StatusCode};
use crate::poller::{Interest, Poller, SocketHandle};
use crate::router::{
    check_method_allowed, generate_autoindex, handle_delete, handle_redirect, handle_upload,
    match_route, match_server, resolve_fs_path, serve_file,
};
use crate::session::{make_set_cookie, parse_cookies, SessionStore};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::io::AsRawFd;

#[cfg(windows)]
use std::os::windows::io::AsRawSocket;

fn get_handle_listener(l: &TcpListener) -> SocketHandle {
    #[cfg(unix)]
    {
        l.as_raw_fd()
    }
    #[cfg(windows)]
    {
        l.as_raw_socket()
    }
}

fn get_handle_stream(s: &TcpStream) -> SocketHandle {
    #[cfg(unix)]
    {
        s.as_raw_fd()
    }
    #[cfg(windows)]
    {
        s.as_raw_socket()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ClientState {
    ReadingRequest,
    WritingResponse,
}

struct Client {
    stream: TcpStream,
    handle: SocketHandle,
    server_port: u16,
    parser: RequestParser,
    write_buffer: Vec<u8>,
    write_offset: usize,
    state: ClientState,
    last_activity: Instant,
    keep_alive: bool,
}

impl Client {
    fn new(stream: TcpStream, handle: SocketHandle, server_port: u16, max_body_size: usize) -> Self {
        Self {
            stream,
            handle,
            server_port,
            parser: RequestParser::new(max_body_size),
            write_buffer: Vec::new(),
            write_offset: 0,
            state: ClientState::ReadingRequest,
            last_activity: Instant::now(),
            keep_alive: true,
        }
    }
}

pub struct Server {
    config: Config,
    poller: Poller,
    listeners: HashMap<SocketHandle, (TcpListener, u16)>,
    clients: HashMap<SocketHandle, Client>,
    session_store: SessionStore,
    client_timeout: Duration,
}

impl Server {
    pub fn new(config: Config) -> io::Result<Self> {
        let poller = Poller::new()?;
        Ok(Self {
            config,
            poller,
            listeners: HashMap::new(),
            clients: HashMap::new(),
            session_store: SessionStore::new(),
            client_timeout: Duration::from_secs(10),
        })
    }

    /// Bind all unique ports and register listeners
    fn setup_listeners(&mut self) -> io::Result<()> {
        let mut bound_ports = HashSet::new();

        for server in &self.config.servers {
            for &port in &server.ports {
                if bound_ports.insert(port) {
                    let addr = format!("{}:{}", server.host, port);
                    let listener = match TcpListener::bind(&addr) {
                        Ok(l) => l,
                        Err(e) => {
                            eprintln!("Failed to bind to {}: {}", addr, e);
                            continue;
                        }
                    };

                    #[cfg(unix)]
                    unsafe {
                        let fd = listener.as_raw_fd();
                        let optval: libc::c_int = 1;
                        libc::setsockopt(
                            fd,
                            libc::SOL_SOCKET,
                            libc::SO_REUSEADDR,
                            &optval as *const _ as *const libc::c_void,
                            std::mem::size_of_val(&optval) as libc::socklen_t,
                        );
                    }

                    listener.set_nonblocking(true)?;
                    let handle = get_handle_listener(&listener);
                    self.poller.register(handle, Interest::Read)?;
                    println!("Server listening on http://{}", addr);
                    self.listeners.insert(handle, (listener, port));
                }
            }
        }

        if self.listeners.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::AddrNotAvailable,
                "Could not bind to any configured host:port",
            ));
        }

        Ok(())
    }

    /// Main non-blocking single-process, single-thread event loop
    pub fn run(&mut self) -> io::Result<()> {
        self.setup_listeners()?;
        println!("Localhost server running. Waiting for connections...");

        let mut read_buf = [0u8; 8192];

        loop {
            // Epoll / WSAPoll called exactly once per loop cycle
            let events = match self.poller.poll(100) {
                Ok(evs) => evs,
                Err(e) => {
                    eprintln!("Poller error: {}", e);
                    continue;
                }
            };

            for event in events {
                // Check if event is on a listening socket
                if let Some((listener, port)) = self.listeners.get(&event.socket) {
                    let port = *port;
                    if event.readable {
                        // Accept non-blocking connection
                        loop {
                            match listener.accept() {
                                Ok((stream, _addr)) => {
                                    if let Ok(()) = stream.set_nonblocking(true) {
                                        let handle = get_handle_stream(&stream);
                                        let max_body = self.get_max_body_for_port(port);
                                        if self.poller.register(handle, Interest::Read).is_ok() {
                                            let client = Client::new(stream, handle, port, max_body);
                                            self.clients.insert(handle, client);
                                        }
                                    }
                                }
                                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => break,
                                Err(e) => {
                                    eprintln!("Accept error: {}", e);
                                    break;
                                }
                            }
                        }
                    }
                    continue;
                }

                if event.readable {
                    let mut should_remove = false;
                    let mut req_to_process = None;

                    if let Some(client) = self.clients.get_mut(&event.socket) {
                        if client.state == ClientState::ReadingRequest {
                            // EXACTLY ONE read per client per select/poll cycle
                            match client.stream.read(&mut read_buf) {
                                Ok(0) => {
                                    // Client closed connection
                                    should_remove = true;
                                }
                                Ok(n) => {
                                    client.last_activity = Instant::now();
                                    client.parser.feed(&read_buf[..n]);
                                    match client.parser.parse() {
                                        Ok(true) => {
                                            // Request ready!
                                            req_to_process = client.parser.take_request();
                                        }
                                        Ok(false) => {
                                            // Waiting for more data
                                        }
                                        Err((code, msg)) => {
                                            // HTTP parsing error (e.g. 400 or 413)
                                            let resp = HttpResponse::error_with_message(code, &msg);
                                            client.write_buffer = resp.to_bytes();
                                            client.write_offset = 0;
                                            client.state = ClientState::WritingResponse;
                                            client.keep_alive = false;
                                            let _ = self.poller.modify(client.handle, Interest::Write);
                                        }
                                    }
                                }
                                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                                Err(_) => {
                                    should_remove = true;
                                }
                            }
                        }
                    }

                    if should_remove {
                        self.remove_client(event.socket);
                        continue;
                    }

                    if let Some(req) = req_to_process {
                        self.process_client_request(event.socket, req);
                    }
                }

                // Event is on an existing client socket and has an error
                if event.error {
                    self.remove_client(event.socket);
                    continue;
                }

                if event.writable {
                    let mut should_remove = false;
                    let mut transition_to_read = false;

                    if let Some(client) = self.clients.get_mut(&event.socket) {
                        if client.state == ClientState::WritingResponse {
                            // EXACTLY ONE write per client per select/poll cycle
                            let slice = &client.write_buffer[client.write_offset..];
                            match client.stream.write(slice) {
                                Ok(n) => {
                                    client.last_activity = Instant::now();
                                    client.write_offset += n;
                                    if client.write_offset >= client.write_buffer.len() {
                                        // Finished writing full response!
                                        if client.keep_alive {
                                            transition_to_read = true;
                                        } else {
                                            should_remove = true;
                                        }
                                    }
                                }
                                Err(ref e) if e.kind() == io::ErrorKind::WouldBlock => {}
                                Err(_) => {
                                    should_remove = true;
                                }
                            }
                        }
                    }

                    if should_remove {
                        self.remove_client(event.socket);
                    } else if transition_to_read {
                        let mut pipelined_req = None;
                        if let Some(client) = self.clients.get_mut(&event.socket) {
                            client.write_buffer.clear();
                            if client.write_buffer.capacity() > 65536 {
                                client.write_buffer.shrink_to_fit();
                            }
                            client.write_offset = 0;
                            client.parser.reset();
                            client.state = ClientState::ReadingRequest;
                            let _ = self.poller.modify(client.handle, Interest::Read);

                            // Check if parser buffer already has the next pipelined request
                            if !client.parser.buffer.is_empty() {
                                match client.parser.parse() {
                                    Ok(true) => {
                                        pipelined_req = client.parser.take_request();
                                    }
                                    Ok(false) => {}
                                    Err((code, msg)) => {
                                        let resp = HttpResponse::error_with_message(code, &msg);
                                        client.write_buffer = resp.to_bytes();
                                        client.write_offset = 0;
                                        client.state = ClientState::WritingResponse;
                                        client.keep_alive = false;
                                        let _ = self.poller.modify(client.handle, Interest::Write);
                                    }
                                }
                            }
                        }

                        if let Some(req) = pipelined_req {
                            self.process_client_request(event.socket, req);
                        }
                    }
                }
            }

            // Periodic sweep for inactive client timeouts
            self.sweep_timeouts();
        }
    }

    fn get_max_body_for_port(&self, port: u16) -> usize {
        self.config
            .servers
            .iter()
            .find(|s| s.ports.contains(&port))
            .map(|s| s.client_max_body_size)
            .unwrap_or(10 * 1024 * 1024)
    }

    fn process_client_request(&mut self, handle: SocketHandle, req: HttpRequest) {
        let (server_port, keep_alive) = match self.clients.get(&handle) {
            Some(c) => (c.server_port, req.is_keep_alive()),
            None => return,
        };

        let host_header = req.get_header("host");
        let server_cfg = match match_server(&self.config, server_port, host_header) {
            Some(s) => s,
            None => {
                let resp = HttpResponse::error_page(StatusCode::NOT_FOUND, None);
                self.send_response(handle, resp, false);
                return;
            }
        };

        let server_name = server_cfg.server_names.first().map(|s| s.as_str()).unwrap_or("localhost");

        // Handle Session and Cookies
        let cookie_header = req.get_header("cookie").unwrap_or("");
        let cookies = parse_cookies(cookie_header);
        let maybe_sid = cookies.get("session_id").map(|s| s.as_str());
        let (session_id, is_new_session, _) = self.session_store.get_or_create(maybe_sid);

        let mut resp = self.dispatch_request(server_cfg, server_name, server_port, &req);

        // If new session or cookie requested, set session cookie
        if is_new_session {
            let set_cookie_val = make_set_cookie("session_id", &session_id, "/", true, Some(86400));
            resp = resp.header("Set-Cookie", &set_cookie_val);
        }

        // Apply custom error page if error status code and no body
        if resp.status.as_u16() >= 400 {
            if let Some(custom_err_path) = server_cfg.error_pages.get(&resp.status.as_u16()) {
                if let Ok(custom_data) = std::fs::read(custom_err_path) {
                    resp.body = custom_data;
                    resp = resp.content_type("text/html; charset=utf-8");
                }
            }
        }

        self.send_response(handle, resp, keep_alive);
    }

    fn dispatch_request(
        &self,
        server: &ServerConfig,
        server_name: &str,
        server_port: u16,
        req: &HttpRequest,
    ) -> HttpResponse {
        let route = match match_route(server, &req.path) {
            Some(r) => r,
            None => return HttpResponse::error_page(StatusCode::NOT_FOUND, None),
        };

        // 1. Validate Method allowed
        if let Err(resp) = check_method_allowed(route, &req.method) {
            return resp;
        }

        // 2. HTTP Redirections
        if let Some(resp) = handle_redirect(route) {
            return resp;
        }

        // 3. CGI execution (by route or by .py extension)
        if req.path.ends_with(".py") || route.cgi.is_some() {
            let (ext, interp) = if let Some((ref e, ref i)) = route.cgi {
                (e.as_str(), i.as_str())
            } else {
                (".py", "python")
            };

            if req.path.ends_with(ext) {
                if let Some(script_path) = resolve_fs_path(route, &req.path) {
                    return match execute_cgi(req, &script_path, interp, server_port, server_name) {
                        Ok(r) => r,
                        Err(r) => r,
                    };
                }
            }
        }

        // 4. File uploads (POST)
        if req.method == Method::Post {
            return match handle_upload(route, req) {
                Ok(r) => r,
                Err(r) => r,
            };
        }

        // 5. File deletions (DELETE)
        if req.method == Method::Delete {
            return match handle_delete(route, req) {
                Ok(r) => r,
                Err(r) => r,
            };
        }

        // 6. Static file / directory serving (GET/HEAD)
        let target_path = match resolve_fs_path(route, &req.path) {
            Some(p) => p,
            None => return HttpResponse::error_page(StatusCode::FORBIDDEN, None),
        };

        if target_path.is_dir() {
            // Check default index file
            if let Some(index_name) = &route.index {
                let index_path = target_path.join(index_name);
                if index_path.is_file() {
                    return match serve_file(&index_path) {
                        Ok(r) => r,
                        Err(r) => r,
                    };
                }
            }
            // If autoindex on
            if route.autoindex {
                return match generate_autoindex(&target_path, &req.path) {
                    Ok(r) => r,
                    Err(r) => r,
                };
            }
            return HttpResponse::error_page(StatusCode::FORBIDDEN, None);
        }

        match serve_file(&target_path) {
            Ok(r) => r,
            Err(r) => r,
        }
    }

    fn send_response(&mut self, handle: SocketHandle, mut resp: HttpResponse, keep_alive: bool) {
        if keep_alive {
            resp = resp.connection_keep_alive();
        } else {
            resp = resp.connection_close();
        }

        if let Some(client) = self.clients.get_mut(&handle) {
            client.write_buffer = resp.to_bytes();
            client.write_offset = 0;
            client.keep_alive = keep_alive;
            client.state = ClientState::WritingResponse;
            let _ = self.poller.modify(handle, Interest::Write);
        }
    }

    fn sweep_timeouts(&mut self) {
        let now = Instant::now();
        let timeout = self.client_timeout;
        let mut timed_out_clients = Vec::new();

        // Prune session store periodically to prevent memory leaks during stress tests
        self.session_store.prune(Duration::from_secs(60), 500);

        for (&h, client) in &self.clients {
            if now.duration_since(client.last_activity) > timeout {
                timed_out_clients.push((h, !client.parser.buffer.is_empty()));
            }
        }

        for (h, has_partial_data) in timed_out_clients {
            if has_partial_data {
                // Client sent partial data then hung: send 408 Request Timeout
                let resp = HttpResponse::error_page(StatusCode::REQUEST_TIMEOUT, None)
                    .connection_close();
                let bytes = resp.to_bytes();
                if let Some(client) = self.clients.get_mut(&h) {
                    let _ = client.stream.write(&bytes);
                }
            }
            self.remove_client(h);
        }
    }

    fn remove_client(&mut self, handle: SocketHandle) {
        let _ = self.poller.deregister(handle);
        if let Some(client) = self.clients.remove(&handle) {
            let _ = client.stream.shutdown(std::net::Shutdown::Both);
        }
    }
}
