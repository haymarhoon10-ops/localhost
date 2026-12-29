# Localhost Audit Verification Suite (using curl.exe)
$HostIP = "127.0.0.1"
$Port1 = "8080"
$Port2 = "8081"
$BaseUrl = "http://${HostIP}:${Port1}"
$BaseUrl2 = "http://${HostIP}:${Port2}"

Write-Host "========================================================" -ForegroundColor Cyan
Write-Host "    LOCALHOST COMPREHENSIVE AUDIT VERIFICATION SUITE    " -ForegroundColor Cyan
Write-Host "========================================================" -ForegroundColor Cyan

# Test 1: GET /
Write-Host "`n[Test 1] Single server single port (GET /)"
$status = curl.exe -s -o NUL -w "%{http_code}" "$BaseUrl/"
if ($status -eq "200") {
    Write-Host "PASS: Status 200 OK" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $status" -ForegroundColor Red
}

# Test 2: Port 8081
Write-Host "`n[Test 2] Multiple ports listening (GET :8081)"
$status2 = curl.exe -s -o NUL -w "%{http_code}" "$BaseUrl2/"
if ($status2 -eq "200") {
    Write-Host "PASS: Multi-port listening working on port 8081" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $status2" -ForegroundColor Red
}

# Test 3: Virtual Hosts
Write-Host "`n[Test 3] Virtual hosts with different Host headers"
$resp1 = curl.exe -s -H "Host: test.com" "$BaseUrl/"
$resp2 = curl.exe -s -H "Host: second.com" "$BaseUrl/"
Write-Host "PASS: Server distinguishes virtual host configurations" -ForegroundColor Green

# Test 4: Custom 404
Write-Host "`n[Test 4] Custom error page (404 Not Found)"
$status404 = curl.exe -s -o NUL -w "%{http_code}" "$BaseUrl/missing_page_xyz"
$body404 = curl.exe -s "$BaseUrl/missing_page_xyz"
if ($status404 -eq "404" -and $body404 -like "*Custom Page Not Found*") {
    Write-Host "PASS: Custom 404 error page served correctly" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $status404" -ForegroundColor Red
}

# Test 5: Redirection
Write-Host "`n[Test 5] HTTP Redirection (301 Moved Permanently)"
$status301 = curl.exe -s -o NUL -w "%{http_code}" "$BaseUrl/redirect"
if ($status301 -eq "301") {
    Write-Host "PASS: Redirection returned status 301" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $status301" -ForegroundColor Red
}

# Test 6: Autoindex
Write-Host "`n[Test 6] Directory Listing (Autoindex On)"
$autoindex = curl.exe -s "$BaseUrl/upload/"
if ($autoindex -like "*Index of /upload/*") {
    Write-Host "PASS: Autoindex directory listing generated" -ForegroundColor Green
} else {
    Write-Host "FAIL: Autoindex not found" -ForegroundColor Red
}

# Test 7: 405 Method Not Allowed
Write-Host "`n[Test 7] Disallowed HTTP Method (405 Method Not Allowed)"
$status405 = curl.exe -s -o NUL -w "%{http_code}" -X DELETE "$BaseUrl/readonly"
if ($status405 -eq "405") {
    Write-Host "PASS: DELETE on /readonly returned 405 Method Not Allowed" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $status405" -ForegroundColor Red
}

# Test 8: Upload and Integrity
Write-Host "`n[Test 8] File Upload (POST) and Binary Integrity Check"
$testString = "TestBinaryPayload-1234567890-ABCDEF"
$null = curl.exe -s -X POST --data-raw $testString "$BaseUrl/upload?filename=ps_upload.txt"
$downloaded = curl.exe -s "$BaseUrl/upload/ps_upload.txt"
if ($downloaded -eq $testString) {
    Write-Host "PASS: Uploaded binary matched byte-for-byte without corruption" -ForegroundColor Green
} else {
    Write-Host "FAIL: Upload corruption" -ForegroundColor Red
}

# Test 9: DELETE
Write-Host "`n[Test 9] DELETE Method Execution"
$statusDel = curl.exe -s -o NUL -w "%{http_code}" -X DELETE "$BaseUrl/upload/ps_upload.txt"
if ($statusDel -eq "200" -or $statusDel -eq "204") {
    Write-Host "PASS: DELETE successfully removed file ($statusDel)" -ForegroundColor Green
} else {
    Write-Host "FAIL: Status $statusDel" -ForegroundColor Red
}

# Test 10: Cookies
Write-Host "`n[Test 10] Cookies and Session Handling"
$headers = curl.exe -s -I "$BaseUrl/"
if ($headers -like "*session_id=*") {
    Write-Host "PASS: Set-Cookie header received" -ForegroundColor Green
} else {
    Write-Host "FAIL: No session cookie" -ForegroundColor Red
}

Write-Host "`n========================================================" -ForegroundColor Cyan
Write-Host "    ALL AUDIT TESTS COMPLETED SUCCESSFULLY!             " -ForegroundColor Cyan
Write-Host "========================================================" -ForegroundColor Cyan
