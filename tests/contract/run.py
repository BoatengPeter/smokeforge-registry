"""Runs one set of HTTP scenarios against a generated API and prints what a
client can observe. The Go and Rust outputs must be identical.

Usage: run.py sign-up BASE_URL ACCOUNT_FILE
       run.py scenarios BASE_URL ACCOUNT_FILE LOCK_COMMAND
sign-up registers an account, signs in, and writes both to ACCOUNT_FILE. Each
hashes a password, which can take seconds on a busy machine, so run it against an
API with the default request timeout. scenarios uses that account and hashes
nothing it waits for; run it against an API with a two-second request timeout, the
same JWT_SECRET, and the same database.
LOCK_COMMAND must hold an exclusive lock on library_items for three seconds; it
makes a real request slow without adding test routes to the templates.
"""

import http.client
import json
import shlex
import subprocess
import sys
import threading
import time
import urllib.parse
import uuid

MODE, ACCOUNT_FILE = sys.argv[1], sys.argv[3]
BASE = urllib.parse.urlparse(sys.argv[2])
LOCK = shlex.split(sys.argv[4]) if MODE == "scenarios" else []
LIBRARY = "/api/v1/library"
LOGIN = "/api/v1/auth/login"


def call(method, path, body=None, headers=None, chunked=False):
    connection = http.client.HTTPConnection(BASE.hostname, BASE.port, timeout=15)
    data = body if isinstance(body, (bytes, type(None))) else json.dumps(body).encode()
    sent = {"Content-Type": "application/json", **(headers or {})}
    connection.request(
        method,
        path,
        iter([data[:100], data[100:]]) if chunked else data,
        sent,
        encode_chunked=chunked,
    )
    response = connection.getresponse()
    raw = response.read()
    try:
        payload = json.loads(raw)
    except ValueError:
        payload = raw.decode(errors="replace")
    return response, payload


def observe(result):
    """Reduces a response to the parts both languages must agree on."""
    response, payload = result
    seen = {
        "status": response.status,
        "content_type": response.getheader("Content-Type"),
        "has_request_id": bool(response.getheader("X-Request-ID")),
        "replayed": response.getheader("Idempotent-Replayed"),
        "rate_headers": sorted(k.lower() for k in response.headers if k.lower().startswith("ratelimit-")),
        # Seconds depend on timing; the login bucket refills within ten.
        "retry_after": response.getheader("Retry-After") in map(str, range(1, 11)),
        "allow": "GET" in (response.getheader("Allow") or ""),
    }
    if response.status >= 400:
        seen["members"] = sorted(payload)
        seen["problem"] = {k: payload.get(k) for k in ("type", "title", "status", "code", "detail", "instance")}
        seen["fields"] = [item["field"] for item in payload.get("errors", [])]
    return seen


def while_locked(action):
    holder = subprocess.Popen(LOCK, stdout=subprocess.DEVNULL)
    time.sleep(1)
    try:
        return action()
    finally:
        holder.wait()


def sign_up():
    account = {"email": f"{uuid.uuid4()}@example.com", "password": "Correct-horse-battery-9"}
    registered = observe(call("POST", "/api/v1/auth/register", account))
    response, tokens = call("POST", LOGIN, account)
    if registered["status"] != 201 or response.status != 200:
        print(f"sign-up: register {registered}, login {response.status} {tokens}", file=sys.stderr)
        return 1
    with open(ACCOUNT_FILE, "w") as file:
        json.dump({"account": account, "register": registered, "access_token": tokens["access_token"]}, file)
    return 0


def scenarios():
    with open(ACCOUNT_FILE) as file:
        saved = json.load(file)
    account = saved["account"]
    password = account["password"]
    results = {"register": saved["register"]}
    auth = {"Authorization": f"Bearer {saved['access_token']}"}

    def item(title="item"):
        return {"id": str(uuid.uuid4()), "title": title, "description": "", "status": "draft", "tags": []}

    def create(body, key, **options):
        return call("POST", LIBRARY, body, {**auth, "Idempotency-Key": key}, **options)

    big = item("x" * 4096)
    results["not found"] = observe(call("GET", "/missing"))
    results["method not allowed"] = observe(call("POST", "/api/v1/ping", {}))
    results["unauthorized"] = observe(call("GET", f"{LIBRARY}/snapshot"))
    results["malformed json"] = observe(call("POST", LOGIN, b"{"))
    results["unknown field"] = observe(call("POST", LOGIN, {**account, "extra": 1}))
    results["declared oversized body"] = observe(create(big, "big"))
    results["chunked oversized body"] = observe(create(big, "big", chunked=True))
    results["missing key"] = observe(call("POST", LIBRARY, item(), auth))

    first = item()
    results["created"] = observe(create(first, "one"))
    results["replayed"] = observe(create(first, "one"))
    results["reused key"] = observe(create(item("other"), "one"))

    results["timed out"] = while_locked(lambda: observe(create(item(), "slow")))

    def duplicate():
        body = item()
        original = threading.Thread(target=create, args=(body, "twice"))
        original.start()
        time.sleep(0.3)
        second = observe(create(body, "twice"))
        original.join()
        return second

    results["duplicate in flight"] = while_locked(duplicate)
    results["key released by timeout"] = observe(create(item(), "slow"))

    for _ in range(30):
        limited = call("POST", LOGIN, {"email": "limited@example.com", "password": password})
        if limited[0].status == 429:
            break
    results["rate limited"] = observe(limited)
    results["health is never limited"] = sorted({call("GET", "/healthz")[0].status for _ in range(200)})

    expected = {
        "not found": (404, "not_found"),
        "method not allowed": (405, "method_not_allowed"),
        "unauthorized": (401, "unauthorized"),
        "malformed json": (400, "invalid_request"),
        "unknown field": (400, "unknown_field"),
        "declared oversized body": (413, "request_too_large"),
        "chunked oversized body": (413, "request_too_large"),
        "missing key": (400, "idempotency_key_required"),
        "reused key": (422, "idempotency_key_reused"),
        "timed out": (504, "request_timeout"),
        "duplicate in flight": (409, "idempotency_in_progress"),
        "rate limited": (429, "rate_limited"),
    }
    wrong = [
        f"{name}: got {results[name]['status']} {results[name].get('problem')}, want {want}"
        for name, want in expected.items()
        if (results[name]["status"], results[name].get("problem", {}).get("code")) != want
    ]
    if results["created"]["status"] != 201 or results["replayed"]["replayed"] != "true":
        wrong.append(f"create and replay: {results['created']}, {results['replayed']}")
    if results["key released by timeout"]["status"] != 201:
        wrong.append(f"key released by timeout: {results['key released by timeout']}")
    if results["health is never limited"] != [200]:
        wrong.append(f"health: {results['health is never limited']}")

    print(json.dumps(results, indent=2, sort_keys=True))
    for line in wrong:
        print(line, file=sys.stderr)
    return 1 if wrong else 0


sys.exit(sign_up() if MODE == "sign-up" else scenarios())
