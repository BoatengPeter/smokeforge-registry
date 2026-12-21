"""Checks the log baseline of one generated app from the outside: its stdout,
its exit status, and its X-Request-ID response header. It prints a summary
that must be identical for every stack.

Usage: logs.py [--banner] PORT REQUEST_PATH -- COMMAND...

COMMAND starts the app. It must read its listen port from HTTP_PORT or PORT,
which are both set to PORT. REQUEST_PATH is a cheap route that answers 200.
--banner allows lines that are not JSON objects; Next.js prints its own
startup banner before any application code runs.

Values of environment variables whose names look secret (SECRET, PASSWORD,
TOKEN, KEY, DATABASE_URL) and are at least 12 characters long must never
appear in stdout.
"""

import http.client
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time

FIELDS = ["env", "level", "msg", "service", "time", "version"]
LEVELS = {"debug", "info", "warn", "error"}
TIME = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,9})?Z$")
UUID_V7 = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$")
SECRET_NAME = re.compile(r"SECRET|PASSWORD|TOKEN|KEY|DATABASE_URL")
# Time after a response during which the app may still write lines for it.
GRACE = 0.4

args = sys.argv[1:]
BANNER = args[0] == "--banner"
if BANNER:
    args = args[1:]
PORT = int(args[0])
PATH = args[1]
COMMAND = args[args.index("--") + 1 :]
problems = []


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
    connection = http.client.HTTPConnection("127.0.0.1", PORT, timeout=10)
    connection.request("GET", PATH, headers=headers)
    response = connection.getresponse()
    response.read()
    return response.status, response.getheader("X-Request-ID")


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


def secrets_in(app):
    output = "\n".join(line for _, line in app.lines)
    leaked = [
        name
        for name, value in os.environ.items()
        if SECRET_NAME.search(name) and len(value) >= 12 and value in output
    ]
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
    results["secret values in stdout"] = secrets_in(app)

    print(json.dumps(results, indent=2, sort_keys=True))
    for line in problems:
        print(line, file=sys.stderr)
    return 1 if problems else 0


sys.exit(main())
