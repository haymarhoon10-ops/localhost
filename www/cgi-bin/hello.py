#!/usr/bin/env python3
import sys
import os

print("Content-Type: text/html; charset=utf-8\r\n\r\n", end="")

method = os.environ.get("REQUEST_METHOD", "GET")
query = os.environ.get("QUERY_STRING", "")
path_info = os.environ.get("PATH_INFO", "")
cookie = os.environ.get("HTTP_COOKIE", "None")

body = ""
if method == "POST":
    content_length = int(os.environ.get("CONTENT_LENGTH", 0))
    if content_length > 0:
        body = sys.stdin.read(content_length)

html = f"""<!DOCTYPE html>
<html>
<head>
    <title>CGI Python Script Execution</title>
    <style>
        body {{ font-family: monospace; background: #0d1117; color: #58a6ff; padding: 2rem; }}
        h1 {{ color: #7ee787; }}
        table {{ border-collapse: collapse; margin-top: 1rem; width: 100%; }}
        td, th {{ border: 1px solid #30363d; padding: 8px; text-align: left; }}
        th {{ background: #161b22; color: #f0f6fc; }}
        pre {{ background: #161b22; padding: 1rem; border: 1px solid #30363d; color: #c9d1d9; }}
    </style>
</head>
<body>
    <h1>✅ CGI Python Script Executed Successfully!</h1>
    <table>
        <tr><th>Variable</th><th>Value</th></tr>
        <tr><td>REQUEST_METHOD</td><td>{method}</td></tr>
        <tr><td>PATH_INFO</td><td>{path_info}</td></tr>
        <tr><td>QUERY_STRING</td><td>{query}</td></tr>
        <tr><td>HTTP_COOKIE</td><td>{cookie}</td></tr>
    </table>
    <h2>Request Body:</h2>
    <pre>{body if body else "(empty body)"}</pre>
    <p><a href="/" style="color: #58a6ff;">&larr; Back to Dashboard</a></p>
</body>
</html>"""

print(html)
