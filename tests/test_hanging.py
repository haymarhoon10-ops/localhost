import socket
import time
import sys

def test_idle_connection():
    print("\n--- Test 1: Connect and send NOTHING (idle connection) ---")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.connect(("127.0.0.1", 8080))
    s.settimeout(15)
    t0 = time.time()
    try:
        data = s.recv(1024)
        elapsed = time.time() - t0
        print(f"Result: Connection closed after {elapsed:.2f}s (recv returned {len(data)} bytes)")
        assert len(data) == 0, "Expected connection closed with 0 bytes"
        print("PASS: Idle connection closed cleanly by server timeout.")
    except socket.timeout:
        print("FAIL: Connection hung for > 15s without being closed!")
    finally:
        s.close()

def test_partial_headers():
    print("\n--- Test 2: Incomplete headers (hanging client) ---")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.connect(("127.0.0.1", 8080))
    s.settimeout(15)
    s.sendall(b"GET / HTTP/1.1\r\nHost: 127.0.0.1:8080\r\n")
    t0 = time.time()
    try:
        data = b""
        while True:
            chunk = s.recv(1024)
            if not chunk:
                break
            data += chunk
        elapsed = time.time() - t0
        print(f"Result: Received after {elapsed:.2f}s ({len(data)} bytes):\n{data.decode('utf-8', errors='replace')[:200]}")
        assert b"408" in data, "Expected 408 Request Timeout"
        print("PASS: Incomplete headers returned 408 and closed connection.")
    except socket.timeout:
        print("FAIL: Connection hung for > 15s without 408 timeout!")
    finally:
        s.close()

def test_partial_body():
    print("\n--- Test 3: Incomplete body (Content-Length 100, only sent 5) ---")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.connect(("127.0.0.1", 8080))
    s.settimeout(15)
    req = b"POST / HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nContent-Length: 100\r\n\r\n12345"
    s.sendall(req)
    t0 = time.time()
    try:
        data = b""
        while True:
            chunk = s.recv(1024)
            if not chunk:
                break
            data += chunk
        elapsed = time.time() - t0
        print(f"Result: Received after {elapsed:.2f}s ({len(data)} bytes):\n{data.decode('utf-8', errors='replace')[:200]}")
        assert b"408" in data, "Expected 408 Request Timeout"
        print("PASS: Partial body timed out with 408 and connection closed.")
    except socket.timeout:
        print("FAIL: Connection hung waiting for missing body bytes!")
    finally:
        s.close()

def test_keepalive_then_idle():
    print("\n--- Test 4: Valid request with Keep-Alive, then client idle ---")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.connect(("127.0.0.1", 8080))
    s.settimeout(15)
    s.sendall(b"GET /empty.html HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: keep-alive\r\n\r\n")
    data = s.recv(1024)
    assert b"200 OK" in data
    print("Received first response (200 OK). Now remaining idle...")
    t0 = time.time()
    try:
        data2 = s.recv(1024)
        elapsed = time.time() - t0
        print(f"Result: Connection closed after idle {elapsed:.2f}s (recv returned {len(data2)} bytes)")
        assert len(data2) == 0
        print("PASS: Keep-alive idle connection closed after inactivity timeout.")
    except socket.timeout:
        print("FAIL: Keep-alive idle connection hung indefinitely!")
    finally:
        s.close()

def test_pipelined_requests():
    print("\n--- Test 5: Pipelined requests (2 requests sent in 1 packet) ---")
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.connect(("127.0.0.1", 8080))
    s.settimeout(5)
    reqs = (
        b"GET /empty.html HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: keep-alive\r\n\r\n"
        b"GET /empty.html HTTP/1.1\r\nHost: 127.0.0.1:8080\r\nConnection: close\r\n\r\n"
    )
    s.sendall(reqs)
    t0 = time.time()
    buf = b""
    try:
        while True:
            chunk = s.recv(1024)
            if not chunk:
                break
            buf += chunk
        elapsed = time.time() - t0
        count_200 = buf.count(b"200 OK")
        print(f"Result: Received {count_200} responses in {elapsed:.2f}s")
        if count_200 == 2:
            print("PASS: Both pipelined requests answered promptly!")
        else:
            print(f"FAIL: Expected 2 responses, got {count_200} (connection may have hung or dropped request)")
    except socket.timeout:
        print("FAIL: Timeout waiting for pipelined responses (connection hung!)")
    finally:
        s.close()

if __name__ == "__main__":
    test_pipelined_requests()
    test_idle_connection()
    test_partial_headers()
    test_partial_body()
    test_keepalive_then_idle()
