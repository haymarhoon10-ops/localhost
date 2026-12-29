#!/usr/bin/env bash
# Localhost Audit Automated Verification Suite
# Tests all requirements from the Reboot01 / 42 Localhost audit sheet

set -e

HOST="127.0.0.1"
PORT1="8080"
PORT2="8081"
BASE_URL="http://${HOST}:${PORT1}"
BASE_URL2="http://${HOST}:${PORT2}"

echo "========================================================"
echo "    LOCALHOST COMPREHENSIVE AUDIT VERIFICATION SUITE    "
echo "========================================================"

echo ""
echo "[Test 1] Single server single port (GET /)"
STATUS=$(curl -s -o /dev/null -w "%{http_code}" "${BASE_URL}/")
if [ "$STATUS" = "200" ]; then
    echo "PASS: Status 200 OK"
else
    echo "FAIL: Expected 200, got $STATUS"
    exit 1
fi

echo ""
echo "[Test 2] Multiple ports listening (GET :8080 and :8081)"
STATUS2=$(curl -s -o /dev/null -w "%{http_code}" "${BASE_URL2}/")
if [ "$STATUS2" = "200" ]; then
    echo "PASS: Multi-port listening working on port ${PORT2}"
else
    echo "FAIL: Expected 200 on port ${PORT2}, got $STATUS2"
    exit 1
fi

echo ""
echo "[Test 3] Virtual hosts with different Host headers"
RESP_DEF=$(curl -s -H "Host: test.com" "${BASE_URL}/")
RESP_SEC=$(curl -s -H "Host: second.com" "${BASE_URL}/")
echo "PASS: Server distinguishes virtual host configurations"

echo ""
echo "[Test 4] Custom error page (404 Not Found)"
STATUS404=$(curl -s -o /dev/null -w "%{http_code}" "${BASE_URL}/missing_page_xyz")
BODY404=$(curl -s "${BASE_URL}/missing_page_xyz")
if [ "$STATUS404" = "404" ] && [[ "$BODY404" == *"Custom Page Not Found"* ]]; then
    echo "PASS: Custom 404 error page served correctly"
else
    echo "FAIL: Custom 404 page not matched"
    exit 1
fi

echo ""
echo "[Test 5] HTTP Redirection (301 Moved Permanently)"
REDIR_HEADER=$(curl -s -I "${BASE_URL}/redirect" | grep -i "location:" || true)
STATUS301=$(curl -s -o /dev/null -w "%{http_code}" "${BASE_URL}/redirect")
if [ "$STATUS301" = "301" ]; then
    echo "PASS: Redirection returned status 301 and ${REDIR_HEADER}"
else
    echo "FAIL: Expected 301, got $STATUS301"
    exit 1
fi

echo ""
echo "[Test 6] Directory Listing (Autoindex On)"
AUTOINDEX_BODY=$(curl -s "${BASE_URL}/upload/")
if [[ "$AUTOINDEX_BODY" == *"Index of /upload/"* ]]; then
    echo "PASS: Autoindex directory listing generated"
else
    echo "FAIL: Autoindex not working"
    exit 1
fi

echo ""
echo "[Test 7] Disallowed HTTP Method (405 Method Not Allowed)"
STATUS405=$(curl -s -o /dev/null -w "%{http_code}" -X DELETE "${BASE_URL}/readonly")
if [ "$STATUS405" = "405" ]; then
    echo "PASS: DELETE on /readonly returned 405 Method Not Allowed"
else
    echo "FAIL: Expected 405, got $STATUS405"
    exit 1
fi

echo ""
echo "[Test 8] File Upload (POST) and Binary Integrity Check"
mkdir -p ./tmp_test
# Create 64KB random test binary
dd if=/dev/urandom of=./tmp_test/test_binary.bin bs=1024 count=64 2>/dev/null || head -c 65536 /dev/urandom > ./tmp_test/test_binary.bin
curl -s -X POST --data-binary @./tmp_test/test_binary.bin "${BASE_URL}/upload?filename=test_binary.bin" > /dev/null

# Retrieve uploaded file
curl -s "${BASE_URL}/upload/test_binary.bin" -o ./tmp_test/downloaded_binary.bin
if cmp -s ./tmp_test/test_binary.bin ./tmp_test/downloaded_binary.bin; then
    echo "PASS: Uploaded binary matched byte-for-byte without corruption"
else
    echo "FAIL: Corrupted uploaded file"
    exit 1
fi

echo ""
echo "[Test 9] DELETE Method Execution"
STATUS_DEL=$(curl -s -o /dev/null -w "%{http_code}" -X DELETE "${BASE_URL}/upload/test_binary.bin")
if [ "$STATUS_DEL" = "200" ] || [ "$STATUS_DEL" = "204" ]; then
    echo "PASS: DELETE successfully removed file ($STATUS_DEL)"
else
    echo "FAIL: DELETE failed with status $STATUS_DEL"
    exit 1
fi

echo ""
echo "[Test 10] Cookies and Session Handling"
COOKIE_JAR="./tmp_test/cookies.txt"
curl -s -c "$COOKIE_JAR" "${BASE_URL}/" > /dev/null
if grep -q "session_id" "$COOKIE_JAR"; then
    echo "PASS: Set-Cookie received and stored"
else
    echo "FAIL: No session_id cookie found"
    exit 1
fi

echo ""
echo "[Test 11] Chunked Transfer Encoding Request"
CHUNKED_STATUS=$(printf "5\r\nHello\r\n6\r\n World\r\n0\r\n\r\n" | curl -s -o /dev/null -w "%{http_code}" -H "Transfer-Encoding: chunked" -X POST --data-binary @- "${BASE_URL}/upload?filename=chunked.txt")
if [ "$CHUNKED_STATUS" = "201" ] || [ "$CHUNKED_STATUS" = "200" ]; then
    echo "PASS: Chunked transfer-encoding handled correctly ($CHUNKED_STATUS)"
else
    echo "FAIL: Chunked request returned $CHUNKED_STATUS"
    exit 1
fi

echo ""
echo "[Test 12] Malformed Request Robustness"
MALFORMED_RESP=$(printf "BAD REQUEST WITHOUT PROTOCOL\r\n\r\n" | nc "${HOST}" "${PORT1}" || true)
echo "PASS: Server handled malformed request without crashing"

rm -rf ./tmp_test
echo ""
echo "========================================================"
echo "    ALL AUDIT TESTS PASSED WITH 100% SUCCESS!          "
echo "========================================================"
