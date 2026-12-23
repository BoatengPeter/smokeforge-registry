"""Checks the log baseline of one generated app from the outside: its stdout,
its exit status, and its HTTP responses. It prints a summary that must be
identical for every stack.

Usage: logs.py [OPTIONS] PORT REQUEST_PATH -- COMMAND...

COMMAND starts the app. It must read its listen port from HTTP_PORT or PORT,
which are both set to PORT. REQUEST_PATH is a cheap route that answers 200 and
is not a probe.

Options:
  --banner                   allow stdout lines that are not JSON objects;
                             Next.js prints its own startup banner.
  --route METHOD PATH PATTERN
                             a parameterised route that answers 4xx without
                             credentials; PATH holds "{id}", and the request
                             line must log PATTERN as http.route.
  --probe PATH               a health or readiness probe that answers 200; its
                             successful requests must not be logged.
  --failing-probe PATH       a probe that answers 5xx (after --break-probe).
  --break-probe CMD          shell command that makes --failing-probe fail.
  --restore-probe CMD        shell command that undoes --break-probe.
  --panic PATH               a route that panics or throws.
  --error-contract NAME      "problem" (RFC 9457) or "envelope" ({"error":
                             {"code"}}): the body a panic must answer with.

Values of environment variables whose names look secret (SECRET, PASSWORD,
TOKEN, KEY, DATABASE_URL) and are at least 12 characters long must never
appear in stdout, nor may a secret this script plants in request headers, the
query string, and a nested, mixed-case body key.
"""

import argparse
import http.client
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
import uuid

FIELDS = ["env", "level", "msg", "service", "time", "version"]
LEVELS = {"debug", "info", "warn", "error"}
TIME = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?Z$")
UUID_V7 = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
SECRET_NAME = re.compile(r"SECRET|PASSWORD|TOKEN|KEY|DATABASE_URL")
# Time after a response during which the app may still write lines for it.
GRACE = 0.4

REQUEST_LINE = "http request"
PEER = "127.0.0.1"
FORWARDED = "203.0.113.7"
FORGED = "198.51.100.9"
PLANTED = f"planted-{uuid.uuid4().hex}-credential"

split = sys.argv.index("--")
parser = argparse.ArgumentParser()
parser.add_argument("--banner", action="store_true")
parser.add_argument("--route", nargs=3, metavar=("METHOD", "PATH", "PATTERN"), required=True)
parser.add_argument("--probe", action="append", default=[], required=True)
parser.add_argument("--failing-probe", required=True)
parser.add_argument("--break-probe")
parser.add_argument("--restore-probe")
parser.add_argument("--panic", required=True)
parser.add_argument("--error-contract", choices=["problem", "envelope"], required=True)
parser.add_argument("port", type=int)
parser.add_argument("path")
options = parser.parse_args(sys.argv[1:split])
BANNER = options.banner
PORT = options.port
PATH = options.path
COMMAND = sys.argv[split + 1 :]
problems = []
apps = []


class App:
    """A running app whose stdout is collected as (arrival time, line)."""

    def __init__(self, **env):
        settings = {**os.environ, "HTTP_PORT": str(PORT), "PORT": str(PORT), **env}
        self.process = subprocess.Popen(
            COMMAND,
            env=settings,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        apps.append(self)
        self.lines = []
        self.stderr = []
        self.reader = threading.Thread(target=self._read, args=(self.process.stdout, self.lines))
        self.errors = threading.Thread(target=self._read, args=(self.process.stderr, self.stderr))
        self.reader.start()
        self.errors.start()

    @staticmethod
    def _read(stream, into):
        for line in stream:
            into.append((time.monotonic(), line.rstrip("\n")))

    def ready(self):
        for _ in range(150):
            if self.process.poll() is not None:
                return False
            try:
                if request({})[0] == 200:
                    return True
            except OSError:
                pass
            time.sleep(0.2)
        return False

    def stop(self):
        if self.process.poll() is None:
            self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            os.killpg(self.process.pid, signal.SIGKILL)
            self.process.wait()
        self.reader.join(timeout=5)
        self.errors.join(timeout=5)

    def records(self, since=0.0, until=float("inf")):
        """Parsed JSON lines that arrived in the window; banner lines are skipped."""
        found = []
        for arrived, line in self.lines:
            if not since <= arrived <= until or not line.strip():
                continue
            try:
                record = json.loads(line)
            except ValueError:
                record = None
            if isinstance(record, dict):
                found.append(record)
            elif not (BANNER and not line.lstrip().startswith("{")):
                problems.append(f"stdout line is not a JSON object: {line[:200]!r}")
        return found


def request(headers):
    status, request_id, _ = call("GET", PATH, headers)
    return status, request_id


def call(method, path, headers=None, body=None):
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=15)
    connection.request(method, path, body=body, headers=headers or {})
    response = connection.getresponse()
    raw = response.read()
    try:
        payload = json.loads(raw)
    except ValueError:
        payload = None
    return response.status, response.getheader("X-Request-ID"), (response, payload)


def observed(app, method, path, headers=None, body=None):
    """Sends one request and returns its status, echoed ID, response, and the
    lines the app wrote while handling it."""
    time.sleep(GRACE)
    since = time.monotonic()
    status, request_id, response = call(method, path, headers, body)
    time.sleep(GRACE)
    return status, request_id, response, app.records(since, time.monotonic())


def request_lines(lines):
    return [line for line in lines if line.get("msg") == REQUEST_LINE]


def one_request_line(name, lines):
    found = request_lines(lines)
    if len(found) != 1:
        problems.append(f"{name}: want one {REQUEST_LINE!r} line, got {len(found)}: {found}")
        return {}
    return found[0]


def invalid_level():
    """An unknown LOG_LEVEL must stop the app before it serves anything."""
    app = App(APP_ENV="staging", LOG_LEVEL="loud")
    try:
        status = app.process.wait(timeout=60)
    except subprocess.TimeoutExpired:
        status = None
    app.stop()
    output = "\n".join(line for _, line in app.lines + app.stderr)
    if status in (None, 0):
        problems.append(f"LOG_LEVEL=loud: app kept running or exited 0 ({status})")
        return "starts anyway"
    if "LOG_LEVEL" not in output:
        problems.append(f"LOG_LEVEL=loud: error does not name LOG_LEVEL: {output[-400:]!r}")
        return "fails without naming LOG_LEVEL"
    return "fails and names LOG_LEVEL"


def development_console():
    """APP_ENV=development switches stdout to a human-readable console format."""
    app = App(APP_ENV="development", LOG_LEVEL="info")
    started = app.ready()
    app.stop()
    lines = [line for _, line in app.lines if line.strip()]
    json_lines = 0
    for line in lines:
        try:
            json_lines += isinstance(json.loads(line), dict)
        except ValueError:
            pass
    if not started or json_lines or not any("server started" in line for line in lines):
        problems.append(f"development: started={started}, JSON lines={json_lines}, lines={lines[-5:]!r}")
        return "not console"
    return "console"


def request_ids(app):
    cases = {
        "valid kept": ("client-id_1.2-ABC", True),
        "128 characters kept": ("a" * 128, True),
        "129 characters replaced": ("a" * 129, False),
        "malformed replaced": ("bad id;<script>", False),
        "missing generated": (None, False),
    }
    seen = {}
    for name, (sent, kept) in cases.items():
        time.sleep(GRACE)
        since = time.monotonic()
        status, echoed = request({"X-Request-ID": sent} if sent is not None else {})
        time.sleep(GRACE)
        lines = app.records(since, time.monotonic())

        if kept:
            echo = "kept" if echoed == sent else f"changed to {echoed!r}"
        else:
            echo = "uuidv7" if echoed and UUID_V7.match(echoed) else f"not a UUIDv7: {echoed!r}"
        carrying = [line.get("request_id") for line in lines]
        if not lines:
            logged = "no log lines"
        elif all(value == echoed for value in carrying):
            logged = "every line"
        else:
            logged = f"lines carry {sorted(set(map(str, carrying)))}"
        seen[name] = {"status": status, "echo": echo, "log lines": logged}
        if status != 200 or echo not in ("kept", "uuidv7") or logged != "every line":
            problems.append(f"request id {name}: {seen[name]}")
    return seen


def expected_level(status):
    if status >= 500:
        return "error"
    if status >= 400:
        return "warn"
    return "info"


def request_line(app):
    """One line per request with the shared fields, at a level that follows
    the status."""
    status, request_id, _, lines = observed(app, "GET", PATH, {"X-Forwarded-For": FORWARDED})
    line = one_request_line("request line", lines)
    wanted = {
        "http.request.method": "GET",
        "http.route": PATH,
        "http.response.status_code": status,
        "request_id": request_id,
        # The forwarding header comes from an untrusted peer and is ignored.
        "client.address": PEER,
    }
    seen = {name: line.get(name) == value for name, value in wanted.items()}
    duration = line.get("duration_ms")
    seen["duration_ms"] = isinstance(duration, (int, float)) and not isinstance(duration, bool) and duration >= 0
    for name, ok in seen.items():
        if not ok:
            problems.append(f"request line: {name} is wrong in {line}")
    return {"fields": seen, "level": line.get("level"), "status": status}


def forged_peer(app):
    """Next.js hands the connection's address to the app in these headers. A client
    that sends them itself must not choose its address, in any stack."""
    headers = {"X-Peer-Address": FORGED, "X-Peer-Protocol": FORGED}
    _, _, _, lines = observed(app, "GET", PATH, headers)
    line = one_request_line("forged peer address", lines)
    result = {"client.address is the peer": line.get("client.address") == PEER, "forged value logged": FORGED in json.dumps(lines)}
    if not result["client.address is the peer"] or result["forged value logged"]:
        problems.append(f"forged peer address: {lines}")
    return result


def route_pattern(app):
    """http.route holds the route pattern, never the raw path."""
    method, path, pattern = options.route
    value = uuid.uuid4().hex
    status, _, _, lines = observed(app, method, path.replace("{id}", value), {"Content-Type": "application/json"}, b"{}")
    line = one_request_line("route pattern", lines)
    raw_path_logged = any(value in json.dumps(record) for record in lines)
    result = {
        "http.route is the pattern": line.get("http.route") == pattern,
        "raw path logged": raw_path_logged,
        "status class": f"{status // 100}xx",
        "level": line.get("level"),
    }
    if not result["http.route is the pattern"] or raw_path_logged or status // 100 != 4:
        problems.append(f"route pattern: status {status}, want http.route {pattern!r} in {lines}")
    return result


def probes(app):
    """Successful probes are not logged; a failing one is, at error level."""
    logged = 0
    for path in options.probe:
        status, _, _, lines = observed(app, "GET", path)
        if status != 200:
            problems.append(f"probe {path}: status {status}, want 200")
        logged += len(request_lines(lines))
    if logged:
        problems.append(f"successful probes wrote {logged} request lines")

    if options.break_probe:
        subprocess.run(options.break_probe, shell=True, check=True, stdout=subprocess.DEVNULL)
    try:
        status, _, _, lines = observed(app, "GET", options.failing_probe)
    finally:
        if options.restore_probe:
            subprocess.run(options.restore_probe, shell=True, check=True, stdout=subprocess.DEVNULL)
    found = request_lines(lines)
    failing = {
        "status class": f"{status // 100}xx",
        "request lines": len(found),
        "level": found[0].get("level") if found else None,
    }
    if status < 500 or len(found) != 1 or failing["level"] != "error":
        problems.append(f"failing probe {options.failing_probe}: status {status}, lines {lines}")
    return {"successful probe request lines": logged, "failing probe": failing}


def matches_error_contract(response, payload):
    if not isinstance(payload, dict):
        return False
    if options.error_contract == "problem":
        content_type = response.getheader("Content-Type") or ""
        return (
            content_type.startswith("application/problem+json")
            and payload.get("status") == 500
            and payload.get("code") == "internal_error"
        )
    error = payload.get("error")
    return isinstance(error, dict) and error.get("code") == "internal_error"


def panics(app):
    """A panic is logged at error level with its stack and request ID; the
    client receives the standard error contract and nothing more."""
    status, request_id, (response, payload), lines = observed(app, "GET", options.panic)
    stacks = [
        line
        for line in lines
        if line.get("level") == "error"
        and line.get("request_id") == request_id
        and isinstance(line.get("stack"), str)
        and line["stack"].strip()
    ]
    request = one_request_line("panic", lines)
    result = {
        "status": status,
        "error contract": matches_error_contract(response, payload),
        "stack logged with request id": len(stacks) == 1,
        "request line level": request.get("level"),
    }
    if status != 500 or not result["error contract"] or len(stacks) != 1 or request.get("level") != "error":
        problems.append(f"panic: status {status}, body {payload}, lines {lines}")
    if payload is not None and "stack" in json.dumps(payload).lower():
        problems.append(f"panic: the response body exposes a stack: {payload}")
    return result


def planted_secret(app):
    """A secret in credential headers, the query string, and a nested,
    mixed-case body key must never reach stdout."""
    headers = {
        "Authorization": f"Bearer {PLANTED}",
        "Cookie": f"session={PLANTED}",
        "Set-Cookie": f"session={PLANTED}",
        "X-Api-Key": PLANTED,
        "Proxy-Authorization": f"Basic {PLANTED}",
        "Content-Type": "application/json",
    }
    body = json.dumps(
        {
            "Profile": {"PassWord": PLANTED, "Nested": [{"Refresh_Token": PLANTED, "API_KEY": PLANTED}]},
            "OTP": PLANTED,
        }
    ).encode()
    query = f"?token={PLANTED}&access_token={PLANTED}"
    method, path, _ = options.route
    observed(app, method, path.replace("{id}", uuid.uuid4().hex) + query, headers, body)
    observed(app, "GET", PATH + query, headers)
    observed(app, "GET", options.panic + query, headers)
    return "sent"


def disabled_request_log():
    """LOG_REQUESTS=false turns the request line off and nothing else."""
    app = App(APP_ENV="staging", LOG_LEVEL="info", LOG_REQUESTS="false")
    if not app.ready():
        app.stop()
        problems.append("LOG_REQUESTS=false: app did not become ready")
        return "not ready"
    observed(app, "GET", PATH)
    observed(app, "GET", options.panic)
    app.stop()
    records = app.records()
    count = len(request_lines(records))
    if count or not lifecycle(records, "server started"):
        problems.append(f"LOG_REQUESTS=false: {count} request lines")
    return count


def trusted_proxy():
    """X-Forwarded-For counts only when the peer is in TRUSTED_PROXIES."""
    app = App(APP_ENV="staging", LOG_LEVEL="info", TRUSTED_PROXIES=PEER)
    if not app.ready():
        app.stop()
        problems.append("TRUSTED_PROXIES: app did not become ready")
        return "not ready"
    _, _, _, lines = observed(app, "GET", PATH, {"X-Forwarded-For": FORWARDED})
    app.stop()
    address = one_request_line("trusted proxy", lines).get("client.address")
    if address != FORWARDED:
        problems.append(f"TRUSTED_PROXIES={PEER}: client.address is {address!r}, want {FORWARDED!r}")
        return f"{address}"
    return "forwarded address"


def secrets_in():
    output = "\n".join(line for app in apps for _, line in app.lines)
    leaked = [
        name
        for name, value in os.environ.items()
        if SECRET_NAME.search(name) and len(value) >= 12 and value in output
    ]
    if PLANTED in output:
        leaked.append("the planted request secret")
    if leaked:
        problems.append(f"stdout contains the values of {sorted(leaked)}")
    return "none" if not leaked else "leaked"


def fields(records):
    if not records:
        problems.append("stdout has no JSON lines")
        return {name: False for name in FIELDS}
    missing = {}
    for record in records:
        wrong = [name for name in FIELDS if not isinstance(record.get(name), str) or not record[name]]
        if record.get("level") not in LEVELS:
            wrong.append("level")
        if not TIME.match(str(record.get("time"))):
            wrong.append("time")
        if record.get("env") != "staging":
            wrong.append("env")
        for name in wrong:
            missing.setdefault(name, record)
    for name, record in sorted(missing.items()):
        problems.append(f"field {name} is missing or wrong in {json.dumps(record)[:300]}")
    return {name: name not in missing for name in FIELDS}


def lifecycle(records, msg):
    lines = [record for record in records if record.get("msg") == msg]
    if len(lines) != 1:
        problems.append(f"want exactly one {msg!r} line, got {len(lines)}")
    return lines


def main():
    results = {"invalid LOG_LEVEL": invalid_level(), "APP_ENV=development": development_console()}

    app = App(APP_ENV="staging", LOG_LEVEL="debug")
    if not app.ready():
        app.stop()
        tail = [line for _, line in (app.lines + app.stderr)[-10:]]
        print(f"app did not become ready: {tail}", file=sys.stderr)
        return 1
    results["request id"] = request_ids(app)
    results["request line"] = request_line(app)
    results["forged peer address"] = forged_peer(app)
    results["route pattern"] = route_pattern(app)
    results["probes"] = probes(app)
    results["panic"] = panics(app)
    results["planted secret"] = planted_secret(app)
    app.stop()

    records = app.records()
    results["fields on every line"] = fields(records)
    started = lifecycle(records, "server started")
    results["startup lines"] = len(started)
    results["startup fields"] = sorted(
        name for name in ("address", "features") if started and isinstance(started[0].get(name), str)
    )
    if started and results["startup fields"] != ["address", "features"]:
        problems.append(f"startup line lacks address or features: {started[0]}")
    results["shutdown lines"] = len(lifecycle(records, "server stopped"))
    results["LOG_REQUESTS=false request lines"] = disabled_request_log()
    results["X-Forwarded-For from a trusted proxy"] = trusted_proxy()
    results["secret values in stdout"] = secrets_in()

    print(json.dumps(results, indent=2, sort_keys=True))
    for line in problems:
        print(line, file=sys.stderr)
    return 1 if problems else 0


sys.exit(main())
