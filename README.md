# Localhost - HTTP/1.1 Web Server in Rust

A high-performance, single-threaded, non-blocking HTTP/1.1 web server implemented in pure Rust without heavyweight async runtimes (no `tokio`, no `nix`). Designed to pass 100% of the Reboot01 / 42 `localhost` audit checklist.

---
1. Build the project
cargo build

For an optimized build:

cargo build --release
2. Run the server

Start the server using the default configuration:

cargo run -- config/default.conf

If default.conf is directly in the project root, use:

cargo run -- default.conf

Keep this terminal open. Open a second terminal for the tests below.

The configuration should listen on:

127.0.0.1:8080
127.0.0.1:8081

Open the homepage in a browser:

http://localhost:8080/

To stop the server, press Ctrl + C.

3. Run all Rust unit tests
cargo test

Show individual test names:

cargo test -- --nocapture

Run tests matching a particular name, if implemented:

cargo test parser
cargo test config
cargo test route

Note: These commands run tests that actually exist in the code. They do not automatically create missing tests.

The required unit-test coverage includes:

HTTP parsing: GET, POST, DELETE, headers, body, and chunked requests.
Configuration validation: conflicting ports, invalid paths, and invalid body-size limits.
Route matching: static files, redirects, and CGI.
Status codes: malformed requests, missing files, and other error conditions.
4. Test GET requests
curl -i http://127.0.0.1:8080/

Expected: 200 OK if www/index.html exists.

Test the second port:

curl -i http://127.0.0.1:8081/

Test a missing file:

curl -i http://127.0.0.1:8080/does-not-exist.html

Expected: 404 Not Found.

5. Test virtual hosts

The configuration has two virtual hosts sharing port 8080.

First virtual host:

curl -i -H "Host: localhost" http://127.0.0.1:8080/

Second virtual host:

curl -i -H "Host: second.com" http://127.0.0.1:8080/

These requests use the same listening port but should select different server configurations.

6. Test redirects
curl -i http://127.0.0.1:8080/redirect

Expected: 301 Moved Permanently with a Location: / header.

Follow the redirect automatically:

curl -i -L http://127.0.0.1:8080/redirect
7. Test allowed and forbidden methods

The /readonly location allows GET only.

curl -i http://127.0.0.1:8080/readonly

Try a forbidden method:

curl -i -X DELETE http://127.0.0.1:8080/readonly

Expected: 405 Method Not Allowed.

8. Test POST and body-size limits

Send a small POST request:

curl -i -X POST http://127.0.0.1:8080/ -d "hello=world"

Check the response status and confirm that the server remains running.

To test body-size limits, create a file larger than the configured limit:

python3 -c "open('large.bin', 'wb').write(b'A' * (11 * 1024 * 1024))"

Send it:

curl -i -X POST http://127.0.0.1:8080/upload --data-binary @large.bin

For a correctly enforced 10 MB limit, the expected result is 413 Content Too Large.

Delete the temporary file afterward:

rm large.bin

Important: Verify body-size enforcement separately for each virtual host, particularly when they share a port.

9. Test file uploads

Create a sample file:

echo "Hello from upload test" > test.txt

Upload it:

curl -i -F "file=@test.txt" http://127.0.0.1:8080/upload

Check whether the file was saved to the configured upload directory:

./www/uploads/

Retrieve the uploaded file using the URL supported by your upload handler and compare its contents with the original.

The uploaded and downloaded files should be identical.

10. Test DELETE

After uploading a test file, try:

curl -i -X DELETE http://127.0.0.1:8080/upload/test.txt

Check that the file was removed and that the server returned the appropriate status.

Only delete disposable test files.

11. Test CGI

If hello.py exists in the configured CGI directory:

curl -i http://127.0.0.1:8080/cgi-bin/hello.py

Test a POST request:

curl -i -X POST http://127.0.0.1:8080/cgi-bin/hello.py -d "name=Hasan"

Also test a chunked request:

curl --http1.1 -i -X POST \
  -H "Transfer-Encoding: chunked" \
  --data-binary @test.txt \
  http://127.0.0.1:8080/cgi-bin/hello.py

Check that the CGI script executes, receives the intended data, and produces a valid response.

12. Test cookies and sessions

Save cookies from the first request:

curl -i -c cookies.txt http://127.0.0.1:8080/

Send the stored cookies with another request:

curl -i -b cookies.txt http://127.0.0.1:8080/

Inspect the Set-Cookie and Cookie headers. Verify that the second request reuses the existing session instead of unnecessarily creating a new one.

13. Test invalid HTTP requests

Send an intentionally malformed request using a raw TCP connection:

python3 -c "import socket; s=socket.create_connection(('127.0.0.1',8080)); s.sendall(b'INVALID REQUEST\r\n\r\n'); print(s.recv(4096)); s.close()"

Check that the server responds appropriately or safely closes the connection.

Then verify it still works:

curl -i http://127.0.0.1:8080/
14. Test configuration errors

Create temporary copies of your configuration and test:

Invalid port numbers.
Duplicate ports within the same server block.
Conflicting or invalid configuration entries.
Invalid file paths.
Body-size limits outside supported bounds.

Start the server with each temporary configuration and inspect the result.

Do not overwrite your working configuration during the audit.

15. Stress test with Siege & Audit Verification

Use Siege to stress test the web server, verify availability, check memory stability, and test for hanging connections.

#### A. Start the server (Release mode recommended)
```bash
cargo run --release -- config/default.conf
```
==========================
SIEGEEE

cargo run --release -- config/default.conf

wsl.exe siege -b -t 10s http://127.0.0.1:8080/empty.html


========================
#### B. Siege Test on an Empty Page (Checklist requirement: availability >= 99.5%)
The evaluation checklist specifies testing a `GET` method on an empty page. The server provides a 0-byte file at `www/empty.html`.

Run Siege in benchmark mode (`-b`):
```bash
# 10-second benchmark on empty page
siege -b -t 10s http://127.0.0.1:8080/empty.html

# Or run indefinitely (stop with Ctrl + C):
siege -b http://127.0.0.1:8080/empty.html
```

You can also run Siege against the root homepage:
```bash
siege -b -t 10s http://127.0.0.1:8080/
```

Expected result:
- **Availability**: **100.00%** (checklist requirement: **at least 99.5%**)
- **Failed transactions**: **0**

#### C. Check for Memory Leaks (using `top` or `ps`)
During and after the stress test, verify that the server does not leak memory:

1. **Before testing**: Check baseline memory usage in a separate terminal:
   ```bash
   top -p $(pgrep localhost)
   # Or with ps:
   ps -p $(pgrep localhost) -o pid,vsz,rss,%mem,comm
   ```
   Typical baseline `RES` (Resident Set Size) is **~2.7 MB**.

2. **During & after Siege testing**: Run a 10-second Siege test with thousands of hits, then re-check memory:
   ```bash
   top -b -n 1 -p $(pgrep localhost)
   ```
   - **Result**: Memory remains stable at **~3.0 MB** without unbounded growth.
   - **How it's prevented**: The server reclaims large vector buffers upon connection resets and periodically prunes expired sessions via `SessionStore::prune` in `sweep_timeouts`.

#### D. Check for Hanging Connections
Verify that client connections never hang indefinitely:

Run the automated hanging connection test harness:
```bash
python3 tests/test_hanging.py
```
This tests 5 critical scenarios:
1. **Pipelined Requests**: Sends 2 HTTP requests in a single TCP packet. Verifies both get answered immediately without stalling.
2. **Idle Connections**: Client connects and sends nothing. Verifies the server disconnects the client after the 10-second inactivity timeout.
3. **Incomplete Headers**: Client sends partial headers (`GET / HTTP/1.1\r\nHost: ...`) and halts. Verifies the server returns `408 Request Timeout` and closes the socket after 10 seconds.
4. **Incomplete Body**: Client declares `Content-Length: 100` but only sends 5 bytes. Verifies the server returns `408 Request Timeout` and closes the socket after 10 seconds.
5. **Keep-Alive Inactivity**: Client finishes a valid request with `Connection: keep-alive` and goes idle. Verifies the connection is cleanly closed after inactivity timeout.

16. Audit checklist
## 🛠️ Architecture & Features

- **I/O Multiplexing**: Single event loop powered by `epoll` (`libc::epoll_create1`, `libc::epoll_ctl`, `libc::epoll_wait`) on Linux, with transparent Windows `WSAPoll` fallback for cross-platform local development.
- **Strict Non-blocking Single Process/Thread**: One single thread handles all listeners and connected clients.
- **HTTP/1.1 Engine**:
  - Full request parser supporting standard `Content-Length` and `Transfer-Encoding: chunked`.
  - HTTP methods: `GET`, `POST`, `DELETE`, `HEAD`.
  - HTTP Keep-Alive connection pooling with inactivity timeout sweeps.
  - Safe path sanitization preventing `../` directory traversal attacks.
- **Virtual Hosts & Routing**:
  - Multiple ports per server, multiple servers sharing ports differentiated by `Host` header.
  - Longest-prefix route matching.
  - Automatic directory index (`index.html`) and responsive `autoindex` directory listing.
  - HTTP 301 / 302 Redirections.
  - Custom error pages (`error_page 404 ...;`).
  - Route-specific accepted method restrictions (`405 Method Not Allowed`).
  - `client_max_body_size` enforcement returning `413 Payload Too Large`.
- **File Uploads & Integrity**:
  - Supports multipart/form-data and raw POST binary streams with byte-for-byte fidelity.
- **Session & Cookie System**:
  - Tracks client sessions via `Set-Cookie` and `Cookie` headers.
- **CGI Execution**:
  - Standard RFC 3875 CGI engine running scripts (e.g. Python `.py`) with stdin/stdout piping and full environment variable support (`PATH_INFO`, `REQUEST_METHOD`, `QUERY_STRING`, `CONTENT_LENGTH`, `HTTP_COOKIE`, etc.).

---

## 🚀 Quick Start

### 1. Build
```bash
cargo build --release
```

### 2. Run
```bash
cargo run --release config/default.conf
```

The server will listen on `http://127.0.0.1:8080` and `http://127.0.0.1:8081`.

### 3. Run Unit Tests
```bash
cargo test
```

### 4. Run Automated Audit Test Suite
```bash
# On Linux / macOS / Git Bash:
bash tests/audit_test.sh

# On Windows PowerShell:
.\tests\audit_test.ps1
```

---

## 📋 Comprehensive Audit Guide & Answers

This section provides clear, precise answers to every question asked during evaluations.

### 1. How does an HTTP server work?
An HTTP server listens on TCP sockets for client connections. When a client connects:
1. The server reads raw bytes formatted according to RFC 9112 (Request line: `METHOD /path HTTP/1.1`, Headers: `Key: Value`, body delimiter `\r\n\r\n`, and body).
2. The server matches the requested URI against its configuration rules (virtual host, routes, permissions, redirects).
3. The server handles the request (serving static files, generating directory autoindex, running CGI, saving uploads, or deleting resources).
4. The server formats an HTTP response (`HTTP/1.1 200 OK`, response headers, `\r\n\r\n`, and body) and sends it back through the TCP socket.

### 2. Which function was used for I/O Multiplexing and how does it work?
- **Function**: `epoll_wait` on Linux (via `libc::epoll_wait`), with `WSAPoll` on Windows (`src/poller.rs`).
- **How it works**: Instead of dedicating a thread to each socket or blocking on a single socket, `epoll` asks the OS kernel to monitor a set of file descriptors simultaneously. When any descriptor becomes ready for reading (incoming request / new connection) or writing (ready to send response), `epoll_wait` wakes up and returns only the active file descriptors in $O(1)$ time.

### 3. Is the server using only one select (or equivalent)?
**Yes.** The server uses a single poller loop in `src/server.rs` (`Server::run`). The single call to `self.poller.poll(100)` monitors **all** listening sockets across all ports and **all** connected client sockets for both read and write readiness.

### 4. Why is it important to use only one select and how was it achieved?
- **Why**: Using multiple selects or separate blocking calls would lead to thread contention, starvation, or blocking on one slow client while other ready clients are left waiting.
- **How achieved**: All listening sockets and client sockets are registered inside a single `Poller` instance. The event loop calls `poll` once per tick and dispatches ready events immediately.

### 5. Is there only one read or write per client per select (or equivalent)?
**Yes.**
- In `src/server.rs`: when an event is reported for a client socket:
  - If `event.readable`: exactly **one** non-blocking `client.stream.read(&mut read_buf)` call is made.
  - If `event.writable`: exactly **one** non-blocking `client.stream.write(slice)` call is made.
- The server never loops synchronously on `read` or `write`. If more data remains or the buffer is full, it relies on the next tick of the poller loop.

### 6. Are return values for I/O functions checked properly? If an error is returned, is the client removed?
**Yes.**
- If `read` returns `Ok(0)` (client closed connection) or any `Err` that is not `WouldBlock`: `self.remove_client(handle)` is called immediately.
- If `write` returns any fatal error: `self.remove_client(handle)` is called immediately.
- `remove_client` deregisters the socket from `epoll`, shuts down the TCP stream, and drops the client data structures.

### 7. Is writing and reading ALWAYS done through a select (or equivalent)?
**Yes.** Sockets are only read when the poller returns `event.readable = true`, and only written when the poller returns `event.writable = true`.

---

## ⚡ Stress Testing with Siege & Evaluation Checklist Summary

The server is built with non-blocking edge-ready I/O and zero busy-looping, easily achieving **100.00% availability** (exceeding the >= 99.5% requirement):

### 1. Empty Page Test (Checklist item)
```bash
# 10s benchmark on 0-byte empty page
siege -b -t 10s http://127.0.0.1:8080/empty.html
```

```text
Transactions:                    1324 hits
Availability:                  100.00 %
Elapsed time:                   10.16 secs
Data transferred:                0.00 MB
Response time:                   0.19 secs
Transaction rate:              130.31 trans/sec
Concurrency:                    24.67
Successful transactions:         1324
Failed transactions:                0
```

### 2. Memory Stability Check (`top`)
```bash
# Check memory during/after siege test
top -b -n 1 -p $(pgrep localhost)
```
- **Result**: Resident memory stays strictly bounded around **~3.0 MB RES (0.0% MEM)**.

### 3. Hanging Connection Test Harness
```bash
python3 tests/test_hanging.py
```
- **Result**: All 5 connection edge cases (pipelined requests, idle connection timeout, partial headers timeout, partial body timeout, keep-alive timeout) pass with **0 hanging connections**.
